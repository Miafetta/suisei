//! Read-only planning and validated staging for session ownership changes.

use crate::{FileEdit, Paths, Plan, RowEdit, Target};
use anyhow::{anyhow, bail, ensure, Context, Result};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;
use zstd::stream::{read::Decoder, write::Encoder};

const IO_CHUNK: usize = 1024 * 1024;
const REPAIR_ID: &[u8] = b"\"rs_gw_0\"";
const REPAIR_NULL: &[u8] = b"null     ";
const SCAN_BUFFER: usize = 64 * 1024;
const SCAN_CANCEL_BATCH: usize = 256;

static WIRE_ID: std::sync::LazyLock<regex::bytes::Regex> = std::sync::LazyLock::new(|| {
    regex::bytes::Regex::new(r#"("id"\s*:\s*)"rs_gw_0""#).expect("constant ID pattern")
});

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RepairScan {
    pub hits: BTreeMap<String, usize>,
    pub checked: usize,
    pub busy: usize,
    pub failed: usize,
}

struct IndexRow {
    archived: bool,
    values: [Option<String>; 3],
}

// Both the index and each segment can carry an owner. A conflicting header must
// not be hidden by an already-updated index (or vice versa).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Transfer {
    pub thread: String,
    pub from: [String; 2],
    pub to: [String; 2],
}

fn record_transfer(
    changes: &mut BTreeSet<Transfer>,
    thread: &str,
    user: Option<&str>,
    workspace: Option<&str>,
    fields: &[String; 3],
) {
    let from = [user.unwrap_or_default(), workspace.unwrap_or_default()];
    if from == ["", ""] || from == [fields[1].as_str(), fields[2].as_str()] {
        return;
    }
    changes.insert(Transfer {
        thread: thread.to_owned(),
        from: from.map(str::to_owned),
        to: [fields[1].clone(), fields[2].clone()],
    });
}

struct Segment {
    path: PathBuf,
    relative: PathBuf,
    thread: String,
    original: Vec<u8>,
    header: Value,
    parent: Option<String>,
    size: u64,
    modified_ns: u128,
}

use crate::redirected;

fn lock_conflict(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(33) | Some(35)) || error.kind() == io::ErrorKind::WouldBlock
}

/// Probe real advisory locks without creating or retaining a lock file.
pub fn busy(paths: &Paths) -> Result<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    let dir = paths.home.join("thread-writer-locks");
    let meta = fs::symlink_metadata(&dir).context("无法读取会话写锁目录")?;
    ensure!(meta.is_dir() && !redirected(&meta), "会话写锁目录无效");
    let entries = fs::read_dir(&dir).context("无法读取会话写锁目录")?;
    for entry in entries {
        let entry = entry.context("无法读取会话写锁目录")?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name.strip_suffix(".lock").filter(|id| !id.is_empty()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => bail!("无法检查会话写锁"),
        };
        ensure!(!redirected(&meta), "会话写锁目录含重定向路径");
        if !meta.is_file() {
            continue;
        }
        let file = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) if lock_conflict(&error) => {
                result.insert(id.to_owned());
                continue;
            }
            Err(_) => bail!("无法检查会话写锁"),
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                result.insert(id.to_owned());
            }
            Err(fs::TryLockError::Error(error)) if lock_conflict(&error) => {
                result.insert(id.to_owned());
            }
            Err(_) => bail!("无法检查会话写锁"),
        }
    }
    Ok(result)
}

fn read_index(db: &Connection) -> Result<BTreeMap<String, IndexRow>> {
    let mut rows = BTreeMap::new();
    let mut statement = db
        .prepare(
            "SELECT id, archived, model_provider, creator_user_id, creator_account_id FROM threads",
        )
        .context("无法读取会话索引")?;
    let mut found = statement.query([]).context("无法读取会话索引")?;
    while let Some(row) = found.next().context("无法读取会话索引")? {
        let id: String = row.get(0).context("会话索引格式错误")?;
        let archived: i64 = row.get(1).context("会话索引格式错误")?;
        ensure!(matches!(archived, 0 | 1), "会话索引格式错误");
        let values: [Option<String>; 3] = [
            row.get(2).context("会话索引格式错误")?,
            row.get(3).context("会话索引格式错误")?,
            row.get(4).context("会话索引格式错误")?,
        ];
        ensure!(
            rows.insert(
                id,
                IndexRow {
                    archived: archived == 1,
                    values
                }
            )
            .is_none(),
            "会话索引存在重复记录"
        );
    }
    Ok(rows)
}

fn is_rollout(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
    })
}

fn is_zstd(path: &Path) -> bool {
    path.extension().and_then(OsStr::to_str) == Some("zst")
}

fn open_reader(path: &Path) -> Result<Box<dyn Read>> {
    let file = File::open(path).map_err(|_| anyhow!("无法读取会话文件"))?;
    if is_zstd(path) {
        Ok(Box::new(
            Decoder::new(file).context("无法读取会话压缩数据")?,
        ))
    } else {
        Ok(Box::new(file))
    }
}

fn read_header<R: BufRead>(reader: &mut R) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(4096);
    reader
        .read_until(b'\n', &mut bytes)
        .context("无法读取会话头")?;
    ensure!(bytes.last() == Some(&b'\n'), "会话头缺少换行");
    Ok(bytes)
}

fn meta_time(meta: &fs::Metadata) -> Result<u128> {
    let modified = meta
        .modified()
        .map_err(|_| anyhow!("无法读取会话文件时间"))?;
    let age = modified
        .duration_since(UNIX_EPOCH)
        .map_err(|_| anyhow!("会话文件时间无效"))?;
    Ok(age.as_nanos())
}

fn header_parent(meta: &Map<String, Value>) -> Result<Option<String>> {
    match meta.get("history_base") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(parent)) if parent.is_empty() => Ok(None),
        Some(Value::Object(parent)) => {
            let id = parent
                .get("thread_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| anyhow!("历史分支头无效"))?;
            if let Some(offset) = parent.get("end_byte_offset") {
                ensure!(
                    offset.is_null() || offset.as_i64().is_some_and(|n| n >= 0),
                    "历史分支偏移无效"
                );
            }
            Ok(Some(id.to_owned()))
        }
        _ => bail!("历史分支头无效"),
    }
}

fn collector(
    paths: &Paths,
    rows: &BTreeMap<String, IndexRow>,
    cancelled: &dyn Fn() -> bool,
    progress: Option<&dyn Fn(usize, usize)>,
) -> Result<Option<BTreeMap<String, Segment>>> {
    let (mut segments, mut seen) = (BTreeMap::new(), BTreeSet::new());
    for (archived, folder) in [(false, "sessions"), (true, "archived_sessions")] {
        let root = paths.home.join(folder);
        match fs::symlink_metadata(&root) {
            Ok(meta) => ensure!(
                meta.is_dir() && !redirected(&meta),
                "会话目录含重定向路径，已停止"
            ),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => bail!("无法读取会话目录"),
        }
        for entry in WalkDir::new(&root).follow_links(false) {
            if cancelled() {
                return Ok(None);
            }
            let entry = entry.map_err(|_| anyhow!("无法读取会话目录"))?;
            let path = entry.path();
            let file_meta = fs::symlink_metadata(path).map_err(|_| anyhow!("无法读取会话文件"))?;
            ensure!(!redirected(&file_meta), "会话目录含重定向路径，已停止");
            if entry.depth() == 0 || !file_meta.is_file() || !is_rollout(entry.file_name()) {
                continue;
            }
            let mut reader = BufReader::new(open_reader(path)?);
            let original = read_header(&mut reader)?;
            let header: Value = serde_json::from_slice(&original).context("会话头格式错误")?;
            let object = header
                .as_object()
                .ok_or_else(|| anyhow!("会话头格式错误"))?;
            ensure!(
                object.get("type").and_then(Value::as_str) == Some("session_meta"),
                "会话头格式错误"
            );
            let meta = object
                .get("payload")
                .and_then(Value::as_object)
                .ok_or_else(|| anyhow!("会话头格式错误"))?;
            let thread = meta
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| anyhow!("会话头缺少会话标识"))?;
            let name = path
                .file_name()
                .and_then(OsStr::to_str)
                .ok_or_else(|| anyhow!("无法识别会话文件名"))?;
            ensure!(name.contains(thread), "文件名与会话头不匹配");
            let row = rows
                .get(thread)
                .ok_or_else(|| anyhow!("发现未登记的会话，暂停同步"))?;
            ensure!(
                row.archived == archived,
                "归档目录与数据库不一致，请等待归档完成"
            );
            let provider = meta.get("model_provider").and_then(Value::as_str);
            ensure!(
                matches!(provider, Some("openai") | Some("custom"))
                    && matches!(row.values[0].as_deref(), Some("openai") | Some("custom")),
                "发现其他供应商，已停止"
            );
            let stem = name
                .strip_suffix(".zst")
                .unwrap_or(name)
                .strip_suffix(".jsonl")
                .ok_or_else(|| anyhow!("无法识别会话分段"))?;
            let segment = if stem.ends_with(&format!("-{thread}")) {
                thread
            } else {
                stem.rsplit_once('_').map_or("", |(_, tail)| tail)
            };
            ensure!(
                !segment.is_empty()
                    && (stem.ends_with(&format!("-{thread}"))
                        || stem.ends_with(&format!("-{thread}_{segment}"))),
                "无法识别会话分段"
            );
            ensure!(!segments.contains_key(segment), "重复的会话分段");
            let relative = path
                .strip_prefix(&paths.home)
                .map_err(|_| anyhow!("会话路径无效"))?
                .to_path_buf();
            let parent = header_parent(meta)?;
            let is_new = seen.insert(thread.to_owned());
            segments.insert(
                segment.to_owned(),
                Segment {
                    path: path.to_path_buf(),
                    relative,
                    thread: thread.to_owned(),
                    original,
                    header,
                    parent,
                    size: file_meta.len(),
                    modified_ns: meta_time(&file_meta)?,
                },
            );
            if is_new && seen.len() < rows.len() {
                if let Some(report) = progress {
                    report(seen.len(), rows.len());
                }
            }
        }
    }
    let missing = rows.keys().filter(|id| !seen.contains(*id)).count();
    ensure!(missing == 0, "缺少 {} 条会话的文件，未修改", missing);
    Ok(Some(segments))
}

fn topological(nodes: &BTreeMap<String, Segment>) -> Result<Vec<String>> {
    let mut done = BTreeSet::new();
    let mut order = Vec::with_capacity(nodes.len());
    for start in nodes.keys() {
        let mut chain = Vec::new();
        let mut key = start;
        while !done.contains(key) {
            ensure!(chain.len() < nodes.len(), "历史分支关系存在循环，已停止");
            chain.push(key);
            let node = nodes.get(key).context("找不到历史分支的来源文件")?;
            let Some(parent) = &node.parent else { break };
            key = parent;
        }
        for k in chain.into_iter().rev() {
            done.insert(k);
            order.push(k.clone());
        }
    }
    Ok(order)
}

fn target_fields(archived: bool, target: &Target) -> [String; 3] {
    if archived && !target.follow_archived {
        [
            "openai".into(),
            target.primary.user.clone(),
            target.primary.account.clone(),
        ]
    } else {
        [
            target.provider.clone(),
            target.active.user.clone(),
            target.active.account.clone(),
        ]
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|n| n != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

/// Only rewrite the optional wire ID; all other bytes, including the line ending, stay intact.
fn repair_line(line: &[u8]) -> Result<Vec<u8>> {
    if !may_repair(line) {
        return Ok(line.to_vec());
    }
    const INVALID: &str = "中转站占位记录结构异常，未修复";
    let entry: Value = serde_json::from_slice(line).map_err(|_| anyhow!(INVALID))?;
    let object = entry.as_object().ok_or_else(|| anyhow!(INVALID))?;
    let Some(item) = object.get("payload").and_then(Value::as_object) else {
        return Ok(line.to_vec());
    };
    let summary = json!([{"type": "summary_text", "text": "Thinking..."}]);
    let placeholder = object.get("type").and_then(Value::as_str) == Some("response_item")
        && item.get("type").and_then(Value::as_str) == Some("reasoning")
        && item.get("id").and_then(Value::as_str) == Some("rs_gw_0")
        && !item.get("encrypted_content").is_some_and(truthy)
        && !item.get("content").is_some_and(truthy)
        && item.get("summary") == Some(&summary);
    if !placeholder {
        return Ok(line.to_vec());
    }
    let captures = WIRE_ID.captures(line).ok_or_else(|| anyhow!(INVALID))?;
    let start = captures
        .get(1)
        .map(|part| part.end())
        .ok_or_else(|| anyhow!(INVALID))?;
    ensure!(
        line.get(start..start + REPAIR_ID.len()) == Some(REPAIR_ID),
        INVALID
    );
    let mut patched = Vec::with_capacity(line.len());
    patched.extend_from_slice(&line[..start]);
    patched.extend_from_slice(REPAIR_NULL);
    patched.extend_from_slice(&line[start + REPAIR_ID.len()..]);
    let actual: Value = serde_json::from_slice(&patched).map_err(|_| anyhow!(INVALID))?;
    let mut expected = entry;
    expected["payload"]["id"] = Value::Null;
    ensure!(patched.len() == line.len() && actual == expected, INVALID);
    Ok(patched)
}

fn may_repair(line: &[u8]) -> bool {
    static MARKER: std::sync::LazyLock<regex::bytes::Regex> = std::sync::LazyLock::new(|| {
        regex::bytes::Regex::new(r#""rs_gw_0""#).expect("constant placeholder")
    });
    MARKER.is_match(line)
}

fn unchanged_session_file(node: &Segment) -> bool {
    match fs::symlink_metadata(&node.path) {
        Ok(meta) => {
            meta.is_file()
                && !redirected(&meta)
                && meta.len() == node.size
                && meta_time(&meta).ok() == Some(node.modified_ns)
        }
        Err(_) => false,
    }
}

fn scan_segment(
    node: &Segment,
    locked: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<usize>> {
    let mut reader = BufReader::with_capacity(SCAN_BUFFER, open_reader(&node.path)?);
    ensure!(
        read_header(&mut reader)? == node.original,
        "会话头已变化，取消本次同步"
    );
    let mut count = 0usize;
    let mut line = Vec::new();
    let mut batch = 0usize;
    loop {
        if batch.is_multiple_of(SCAN_CANCEL_BATCH) {
            if cancelled() {
                return Ok(None);
            }
            ensure!(!locked || unchanged_session_file(node), "session_changed");
        }
        line.clear();
        let n = reader
            .read_until(b'\n', &mut line)
            .context("无法读取会话数据")?;
        if n == 0 {
            return Ok(Some(count));
        }
        ensure!(!locked || line.last() == Some(&b'\n'), "session_changed");
        batch += 1;
        if !may_repair(&line) {
            continue;
        }
        if repair_line(&line)? != line {
            count = count
                .checked_add(1)
                .ok_or_else(|| anyhow!("修复记录数量无效"))?;
        }
    }
}

/// Scan every registered thread once without changing state or acquiring locks.
pub(crate) fn scan_repairs(
    paths: &Paths,
    db: &Connection,
    busy: &BTreeSet<String>,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(usize, usize),
) -> Result<Option<RepairScan>> {
    if cancelled() {
        return Ok(None);
    }
    let rows = read_index(db)?;
    let total = rows.len();
    progress(0, total);
    let Some(nodes) = collector(paths, &rows, cancelled, None)? else {
        return Ok(None);
    };
    let order = topological(&nodes)?;
    let mut segments: BTreeMap<&str, Vec<&Segment>> = BTreeMap::new();
    for key in &order {
        let node = &nodes[key];
        segments.entry(node.thread.as_str()).or_default().push(node);
    }
    let mut found = RepairScan::default();
    for (index, (thread, group)) in segments.into_iter().enumerate() {
        if cancelled() {
            return Ok(None);
        }
        let locked = busy.contains(thread);
        let mut hits = 0usize;
        let mut failed = false;
        for node in &group {
            match scan_segment(node, locked, cancelled) {
                Ok(Some(count)) => {
                    hits = hits.checked_add(count).context("修复记录数量无效")?;
                }
                Ok(None) => return Ok(None),
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        // A read-only check may clear an unchanged, clean thread. Never offer a locked hit for repair.
        if locked && (failed || hits > 0 || !group.iter().all(|node| unchanged_session_file(node)))
        {
            found.busy += 1;
        } else if failed {
            found.failed += 1;
        } else {
            found.checked += 1;
            if hits > 0 {
                found.hits.insert(thread.to_owned(), hits);
            }
        }
        progress(index + 1, total);
    }
    if cancelled() {
        return Ok(None);
    }
    Ok(Some(found))
}

fn header_bytes(header: &Value) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(header).context("会话头序列化失败")?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn signed_delta(before: usize, after: usize) -> Result<i64> {
    let before = i64::try_from(before).map_err(|_| anyhow!("会话头大小无效"))?;
    let after = i64::try_from(after).map_err(|_| anyhow!("会话头大小无效"))?;
    after
        .checked_sub(before)
        .ok_or_else(|| anyhow!("会话头大小无效"))
}

fn thread_groups(
    rows: &BTreeMap<String, IndexRow>,
    nodes: &BTreeMap<String, Segment>,
) -> HashMap<String, String> {
    let mut neighbors: HashMap<String, BTreeSet<String>> = rows
        .keys()
        .map(|id| (id.clone(), BTreeSet::new()))
        .collect();
    for node in nodes.values() {
        let Some(parent) = &node.parent else { continue };
        let parent_thread = &nodes[parent].thread;
        if parent_thread == &node.thread {
            continue;
        }
        neighbors
            .get_mut(&node.thread)
            .unwrap()
            .insert(parent_thread.clone());
        neighbors
            .get_mut(parent_thread)
            .unwrap()
            .insert(node.thread.clone());
    }
    let mut groups = HashMap::new();
    for start in rows.keys() {
        if groups.contains_key(start) {
            continue;
        }
        groups.insert(start.clone(), start.clone());
        let mut stack = vec![start.clone()];
        while let Some(id) = stack.pop() {
            if let Some(next) = neighbors.get(&id) {
                for other in next {
                    if !groups.contains_key(other) {
                        groups.insert(other.clone(), start.clone());
                        stack.push(other.clone());
                    }
                }
            }
        }
    }
    groups
}

/// Plan only. The passed connection stays in its caller-owned transaction and is never written here.
pub fn build(
    paths: &Paths,
    db: &Connection,
    target: &Target,
    busy: &BTreeSet<String>,
    repair: Option<&BTreeSet<String>>,
) -> Result<Plan> {
    build_inner(paths, db, target, busy, repair, None)
}

/// Build a manual-sync preview while reporting session-based progress.
pub(crate) fn build_with_progress(
    paths: &Paths,
    db: &Connection,
    target: &Target,
    busy: &BTreeSet<String>,
    repair: Option<&BTreeSet<String>>,
    progress: &dyn Fn(usize, usize),
) -> Result<Plan> {
    build_inner(paths, db, target, busy, repair, Some(progress))
}

fn build_inner(
    paths: &Paths,
    db: &Connection,
    target: &Target,
    busy: &BTreeSet<String>,
    repair: Option<&BTreeSet<String>>,
    progress: Option<&dyn Fn(usize, usize)>,
) -> Result<Plan> {
    ensure!(
        matches!(target.provider.as_str(), "openai" | "custom"),
        "发现其他供应商，已停止"
    );
    let rows = read_index(db)?;
    let total_sessions = rows.len();
    if let Some(report) = progress {
        report(0, total_sessions);
    }
    if let Some(ids) = repair {
        ensure!(!ids.is_empty(), "未选择待修复会话");
        for id in ids {
            ensure!(
                !id.is_empty() && rows.contains_key(id),
                "找不到待修复的目标会话"
            );
        }
    }
    let nodes = collector(paths, &rows, &|| false, progress)?.context("无法完成会话检查")?;
    let order = topological(&nodes)?;
    let (mut files, mut row_edits, mut shifts, mut affected) =
        (Vec::new(), Vec::new(), BTreeMap::new(), BTreeSet::new());
    let mut repair_hits: BTreeMap<String, usize> = BTreeMap::new();
    let mut transfers = BTreeSet::new();
    if let Some(ids) = repair {
        // Repair is byte-local and side-effect free: no ownership migration, rows, or shifts.
        for key in &order {
            let node = &nodes[key];
            if !ids.contains(node.thread.as_str()) {
                continue;
            }
            if busy.contains(&node.thread) {
                affected.insert(node.thread.clone());
                continue;
            }
            let hits = scan_segment(node, false, &|| false)?.context("无法完成会话检查")?;
            if hits == 0 {
                continue;
            }
            affected.insert(node.thread.clone());
            let total = repair_hits.entry(node.thread.clone()).or_insert(0);
            *total = total
                .checked_add(hits)
                .ok_or_else(|| anyhow!("修复记录数量无效"))?;
            files.push(FileEdit {
                relative: node.relative.clone(),
                thread: node.thread.clone(),
                before: node.original.clone(),
                after: node.original.clone(),
                size: node.size,
                modified_ns: node.modified_ns,
                repair: true,
            });
        }
    } else {
        let wanted: BTreeMap<String, [String; 3]> = rows
            .iter()
            .map(|(id, row)| (id.clone(), target_fields(row.archived, target)))
            .collect();
        for key in &order {
            let node = &nodes[key];
            let mut header = node.header.clone();
            {
                let meta = header
                    .get_mut("payload")
                    .and_then(Value::as_object_mut)
                    .ok_or_else(|| anyhow!("会话头格式错误"))?;
                let fields = &wanted[&node.thread];
                let previous = |key: &str| -> Result<Option<&str>> {
                    match meta.get(key) {
                        None | Some(Value::Null) => Ok(None),
                        Some(Value::String(s)) => Ok(Some(s)),
                        _ => bail!("identity_unconfirmed"),
                    }
                };
                record_transfer(
                    &mut transfers,
                    &node.thread,
                    previous("creator_user_id")?,
                    previous("creator_account_id")?,
                    fields,
                );
                meta.insert("model_provider".into(), Value::String(fields[0].clone()));
                meta.insert("creator_user_id".into(), Value::String(fields[1].clone()));
                meta.insert(
                    "creator_account_id".into(),
                    Value::String(fields[2].clone()),
                );
                meta.insert("account_scoped".into(), Value::Bool(true));
                if let Some(parent) = &node.parent {
                    let delta = shifts.get(parent).copied().unwrap_or(0);
                    if delta != 0 {
                        let base = meta
                            .get_mut("history_base")
                            .and_then(Value::as_object_mut)
                            .ok_or_else(|| anyhow!("历史分支头无效"))?;
                        if let Some(offset) = base
                            .get("end_byte_offset")
                            .and_then(Value::as_i64)
                            .filter(|value| *value != 0)
                        {
                            let updated = offset
                                .checked_add(delta)
                                .filter(|value| *value >= 0)
                                .ok_or_else(|| anyhow!("历史分支偏移无效"))?;
                            base.insert("end_byte_offset".into(), Value::from(updated));
                        }
                    }
                }
            }
            if header == node.header {
                continue;
            }
            let after = header_bytes(&header)?;
            let delta = signed_delta(node.original.len(), after.len())?;
            if delta != 0 {
                shifts.insert(key.clone(), delta);
            }
            affected.insert(node.thread.clone());
            files.push(FileEdit {
                relative: node.relative.clone(),
                thread: node.thread.clone(),
                before: node.original.clone(),
                after,
                size: node.size,
                modified_ns: node.modified_ns,
                repair: false,
            });
        }
        for (id, row) in &rows {
            let fields = &wanted[id];
            let after = [
                Some(fields[0].clone()),
                Some(fields[1].clone()),
                Some(fields[2].clone()),
            ];
            if row.values != after {
                record_transfer(
                    &mut transfers,
                    id,
                    row.values[1].as_deref(),
                    row.values[2].as_deref(),
                    fields,
                );
                affected.insert(id.clone());
                row_edits.push(RowEdit {
                    id: id.clone(),
                    before: row.values.clone(),
                    after,
                });
            }
        }
    }
    let groups = thread_groups(&rows, &nodes);
    let blocked: BTreeSet<String> = affected
        .iter()
        .filter(|id| busy.contains(id.as_str()))
        .map(|id| groups[id.as_str()].clone())
        .collect();
    let deferred: Vec<String> = affected
        .iter()
        .filter(|id| blocked.contains(&groups[*id]))
        .cloned()
        .collect();
    let active_count = affected.iter().filter(|id| !rows[*id].archived).count();
    let archived_count = affected.iter().filter(|id| rows[*id].archived).count();
    files.retain(|edit| !blocked.contains(&groups[&edit.thread]));
    row_edits.retain(|edit| !blocked.contains(&groups[&edit.id]));
    shifts.retain(|key, _| !blocked.contains(&groups[&nodes[key].thread]));
    repair_hits.retain(|id, _| !blocked.contains(&groups[id.as_str()]));
    transfers.retain(|change| !blocked.contains(&groups[&change.thread]));
    let repairs = repair_hits
        .values()
        .try_fold(0usize, |total, &hits| total.checked_add(hits))
        .ok_or_else(|| anyhow!("修复记录数量无效"))?;
    let plan = Plan {
        transfers,
        files,
        rows: row_edits,
        shifts,
        offsets: None,
        deferred,
        repairs,
        repair_hits,
        active_count,
        archived_count,
    };
    if let Some(report) = progress {
        if total_sessions > 0 {
            report(total_sessions, total_sessions);
        }
    }
    Ok(plan)
}

fn put<W: Write>(writer: &mut W, bytes: &[u8], hash: &mut Sha256, total: &mut u64) -> Result<()> {
    *total = total
        .checked_add(u64::try_from(bytes.len()).map_err(|_| anyhow!("会话大小无效"))?)
        .ok_or_else(|| anyhow!("会话大小无效"))?;
    hash.update(bytes);
    writer.write_all(bytes).context("无法写入暂存文件")?;
    Ok(())
}

fn stream_edit<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    header: &[u8],
    repair: bool,
    hash: &mut Sha256,
) -> Result<u64> {
    let mut total = 0u64;
    put(writer, header, hash, &mut total)?;
    if repair {
        let mut line = Vec::new();
        loop {
            line.clear();
            if reader
                .read_until(b'\n', &mut line)
                .context("无法读取或校验原始会话数据")?
                == 0
            {
                break;
            }
            let patched = repair_line(&line)?;
            put(writer, &patched, hash, &mut total)?;
        }
    } else {
        let mut buf = vec![0u8; IO_CHUNK];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => put(writer, &buf[..n], hash, &mut total)?,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => bail!("无法读取或校验原始会话数据"),
            }
        }
    }
    Ok(total)
}

fn verify_staged(path: &Path, expected: Sha256, expected_len: u64) -> Result<()> {
    let mut reader = BufReader::with_capacity(IO_CHUNK, open_reader(path)?);
    let (mut actual, mut total, mut buf) = (Sha256::new(), 0u64, vec![0u8; IO_CHUNK]);
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|_| anyhow!("暂存会话校验失败"))?;
        if n == 0 {
            break;
        }
        actual.update(&buf[..n]);
        total = total
            .checked_add(n as u64)
            .ok_or_else(|| anyhow!("暂存会话校验失败"))?;
    }
    ensure!(
        total == expected_len && actual.finalize() == expected.finalize(),
        "暂存会话校验失败"
    );
    Ok(())
}

fn copy_stats(meta: &fs::Metadata, dest: &Path) -> Result<()> {
    let accessed = meta
        .accessed()
        .map_err(|_| anyhow!("无法读取会话文件时间"))?;
    let modified = meta
        .modified()
        .map_err(|_| anyhow!("无法读取会话文件时间"))?;
    let file = OpenOptions::new()
        .write(true)
        .open(dest)
        .map_err(|_| anyhow!("无法设置暂存文件属性"))?;
    file.set_times(
        fs::FileTimes::new()
            .set_accessed(accessed)
            .set_modified(modified),
    )
    .map_err(|_| anyhow!("无法设置暂存文件时间"))?;
    drop(file);
    fs::set_permissions(dest, meta.permissions()).map_err(|_| anyhow!("无法设置暂存文件权限"))?;
    Ok(())
}

/// Stream into a new file, finish compression explicitly, then verify every decoded byte.
pub fn stage(source: &Path, dest: &Path, edit: &FileEdit) -> Result<()> {
    ensure!(
        edit.before.last() == Some(&b'\n') && edit.after.last() == Some(&b'\n'),
        "会话头无效"
    );
    ensure!(source != dest, "暂存路径不能覆盖源文件");
    if let Ok(dest_real) = fs::canonicalize(dest) {
        let source_real = fs::canonicalize(source).map_err(|_| anyhow!("无法读取会话文件"))?;
        ensure!(dest_real != source_real, "暂存路径不能覆盖源文件");
    }
    let meta = fs::symlink_metadata(source).map_err(|_| anyhow!("无法读取会话文件"))?;
    ensure!(meta.is_file() && !redirected(&meta), "会话文件路径无效");
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|_| anyhow!("无法创建暂存目录"))?;
    }
    let mut reader = BufReader::with_capacity(IO_CHUNK, open_reader(source)?);
    ensure!(
        read_header(&mut reader)? == edit.before,
        "会话头已变化，取消本次同步"
    );
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|_| anyhow!("无法创建暂存文件"))?;
    let mut expected = Sha256::new();
    let expected_len;
    if is_zstd(dest) {
        let mut encoder = Encoder::new(output, 3).context("无法创建会话压缩流")?;
        encoder.include_checksum(true).context("无法设置压缩校验")?;
        expected_len = stream_edit(
            &mut reader,
            &mut encoder,
            &edit.after,
            edit.repair,
            &mut expected,
        )?;
        let mut file = encoder.finish().context("未能完成会话压缩流")?;
        file.flush().context("无法写入暂存文件")?;
        file.sync_all().context("无法同步暂存文件")?;
    } else {
        let mut writer = BufWriter::with_capacity(IO_CHUNK, output);
        expected_len = stream_edit(
            &mut reader,
            &mut writer,
            &edit.after,
            edit.repair,
            &mut expected,
        )?;
        writer.flush().context("无法写入暂存文件")?;
        writer.get_ref().sync_all().context("无法同步暂存文件")?;
    }
    verify_staged(dest, expected, expected_len)?;
    copy_stats(&meta, dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;
    use tempfile::TempDir;

    const MAIN: (&str, &str) = ("user-main", "00000000-0000-0000-0000-000000000001");
    const OTHER: (&str, &str) = ("user-work", "00000000-0000-0000-0000-000000000002");

    fn identity(pair: (&str, &str)) -> Identity {
        Identity {
            user: pair.0.into(),
            account: pair.1.into(),
        }
    }

    fn target(follow_archived: bool) -> Target {
        Target {
            provider: "custom".into(),
            primary: identity(MAIN),
            active: identity(OTHER),
            follow_archived,
        }
    }

    fn setup() -> (TempDir, PathBuf, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        for name in ["thread-writer-locks", "sessions", "archived_sessions"] {
            fs::create_dir_all(home.join(name)).unwrap();
        }
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE threads (id TEXT PRIMARY KEY, archived INTEGER NOT NULL, model_provider TEXT,
                creator_user_id TEXT, creator_account_id TEXT);",
        )
        .unwrap();
        (dir, home, db)
    }

    fn paths(home: &Path) -> Paths {
        Paths {
            home: home.into(),
            sqlite: home.into(),
            cc: home.into(),
        }
    }

    fn add(db: &Connection, id: &str, archived: bool, provider: &str, who: Option<(&str, &str)>) {
        let (user, account) = match who {
            Some((user, account)) => (Some(user), Some(account)),
            None => (None, None),
        };
        db.execute(
            "INSERT INTO threads VALUES (?1,?2,?3,?4,?5)",
            rusqlite::params![id, archived as i64, provider, user, account],
        )
        .unwrap();
    }

    fn header(id: &str, provider: &str, fields: Value, parent: Option<(&str, u64)>) -> Vec<u8> {
        let mut payload = json!({"id": id, "model_provider": provider});
        if let Some(fields) = fields.as_object() {
            for (key, value) in fields {
                payload[key.as_str()] = value.clone();
            }
        }
        if let Some((parent, offset)) = parent {
            payload["history_base"] = json!({"thread_id": parent, "end_byte_offset": offset});
        }
        let mut bytes =
            serde_json::to_vec(&json!({"type": "session_meta", "payload": payload})).unwrap();
        bytes.push(b'\n');
        bytes
    }

    fn line(record: Value, crlf: bool) -> Vec<u8> {
        let mut bytes = serde_json::to_vec(&record).unwrap();
        bytes.extend_from_slice(if crlf { b"\r\n" } else { b"\n" });
        bytes
    }

    fn placeholder() -> Vec<u8> {
        line(
            json!({"type": "response_item", "payload": {"type": "reasoning", "id": "rs_gw_0",
            "summary": [{"type": "summary_text", "text": "Thinking..."}]}}),
            true,
        )
    }

    fn write_file(home: &Path, archived: bool, name: &str, bytes: &[u8]) -> PathBuf {
        let folder = if archived {
            "archived_sessions"
        } else {
            "sessions"
        };
        let path = home.join(folder).join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, bytes).unwrap();
        path
    }

    fn zstd_frame(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = Encoder::new(Vec::new(), 1).unwrap();
        encoder.include_checksum(true).unwrap();
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn after_payload(edit: &FileEdit) -> Value {
        serde_json::from_slice::<Value>(&edit.after).unwrap()["payload"].clone()
    }

    #[test]
    fn busy_probes_real_locks_and_distinguishes_missing_directory() {
        let (_dir, home, _db) = setup();
        let p = paths(&home);
        let locks = home.join("thread-writer-locks");
        assert!(busy(&p).unwrap().is_empty());
        fs::write(locks.join("idle.lock"), b"").unwrap();
        fs::write(locks.join(".hidden.lock"), b"").unwrap();
        assert!(busy(&p).unwrap().is_empty());
        let held = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(locks.join("aaa.lock"))
            .unwrap();
        held.try_lock().unwrap();
        assert_eq!(busy(&p).unwrap(), BTreeSet::from(["aaa".to_owned()]));
        drop(held);
        assert!(busy(&p).unwrap().is_empty());
        fs::remove_dir_all(&locks).unwrap();
        assert!(busy(&p).is_err());
    }

    #[test]
    fn plan_is_deterministic_and_counts_changed_threads_once() {
        let (_dir, home, db) = setup();
        add(&db, "aaa", false, "custom", None);
        add(&db, "bbb", true, "custom", Some(MAIN));
        let h1 = header("aaa", "custom", json!({"note": "中文"}), None);
        let h2 = header("aaa", "custom", json!({}), None);
        write_file(
            &home,
            false,
            "rollout-aaa.jsonl",
            &[h1.clone(), b"{\"x\":1}\r\n".to_vec()].concat(),
        );
        write_file(
            &home,
            false,
            "rollout-aaa_part2.jsonl",
            &[h2.clone(), b"body\r\n".to_vec()].concat(),
        );
        let hb = header(
            "bbb",
            "custom",
            json!({"creator_user_id": MAIN.0, "creator_account_id": MAIN.1, "account_scoped": true}),
            None,
        );
        write_file(
            &home,
            true,
            "rollout-bbb.jsonl",
            &[hb.clone(), b"body".to_vec()].concat(),
        );

        let p = paths(&home);
        let no_busy = BTreeSet::new();
        let plan = build(&p, &db, &target(false), &no_busy, None).unwrap();
        assert_eq!(plan.files.len(), 3);
        assert_eq!(plan.rows.len(), 2);
        assert_eq!(plan.active_count, 1);
        assert_eq!(plan.archived_count, 1);
        assert!(plan.deferred.is_empty());
        assert_eq!(plan.repairs, 0);
        assert!(plan.repair_hits.is_empty());
        let archived_payload = plan
            .files
            .iter()
            .find(|edit| edit.thread == "bbb")
            .map(after_payload)
            .unwrap();
        assert_eq!(archived_payload["model_provider"], "openai");
        assert_eq!(archived_payload["creator_user_id"], MAIN.0);
        assert_eq!(archived_payload["creator_account_id"], MAIN.1);
        assert_eq!(archived_payload["account_scoped"], true);
        let first = plan
            .files
            .iter()
            .find(|edit| edit.relative.ends_with("rollout-aaa.jsonl"))
            .unwrap();
        assert_eq!(first.before, h1);
        assert_eq!(first.size, (h1.len() + b"{\"x\":1}\r\n".len()) as u64);
        assert_eq!(
            plan.shifts.get("aaa"),
            Some(&signed_delta(first.before.len(), first.after.len()).unwrap())
        );
        assert!(plan.shifts.contains_key("part2"));
        assert_eq!(plan.rows[1].id, "bbb");
        assert_eq!(
            plan.rows[1].before,
            [
                Some("custom".to_owned()),
                Some(MAIN.0.to_owned()),
                Some(MAIN.1.to_owned())
            ]
        );
        assert_eq!(
            plan.rows[1].after,
            [
                Some("openai".to_owned()),
                Some(MAIN.0.to_owned()),
                Some(MAIN.1.to_owned())
            ]
        );
        assert_eq!(plan.rows[0].id, "aaa");
        assert_eq!(
            plan.rows[0].after,
            [
                Some("custom".to_owned()),
                Some(OTHER.0.to_owned()),
                Some(OTHER.1.to_owned())
            ]
        );
        assert_eq!(
            build(&p, &db, &target(false), &no_busy, None).unwrap(),
            plan
        );

        let followed = build(&p, &db, &target(true), &no_busy, None).unwrap();
        assert_eq!(followed.active_count, 1);
        assert_eq!(followed.archived_count, 1);
        let payload = followed
            .files
            .iter()
            .find(|edit| edit.thread == "bbb")
            .map(after_payload)
            .unwrap();
        assert_eq!(payload["model_provider"], "custom");
        assert_eq!(payload["creator_user_id"], OTHER.0);
        assert_eq!(payload["creator_account_id"], OTHER.1);
        assert_eq!(
            followed
                .rows
                .iter()
                .find(|row| row.id == "bbb")
                .unwrap()
                .after,
            [
                Some("custom".to_owned()),
                Some(OTHER.0.to_owned()),
                Some(OTHER.1.to_owned())
            ]
        );
        let stored: (String, Option<String>, Option<String>, i64) = db
            .query_row("SELECT model_provider,creator_user_id,creator_account_id,archived FROM threads WHERE id='bbb'", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap();
        assert_eq!(
            stored,
            ("custom".into(), Some(MAIN.0.into()), Some(MAIN.1.into()), 1)
        );
    }

    #[test]
    fn busy_group_defers_together_and_propagates_branch_shifts() {
        let (_dir, home, db) = setup();
        for (id, archived) in [("aaa", false), ("bbb", true), ("ccc", false)] {
            add(&db, id, archived, "custom", None);
        }
        write_file(
            &home,
            false,
            "rollout-aaa.jsonl",
            &[
                header("aaa", "custom", json!({}), Some(("bbb", 150))),
                b"child\r\n".to_vec(),
            ]
            .concat(),
        );
        write_file(
            &home,
            true,
            "rollout-bbb.jsonl",
            &[
                header("bbb", "custom", json!({}), None),
                b"parent\r\n".to_vec(),
            ]
            .concat(),
        );
        write_file(
            &home,
            false,
            "rollout-ccc.jsonl",
            &[
                header("ccc", "custom", json!({}), None),
                b"other\r\n".to_vec(),
            ]
            .concat(),
        );

        let p = paths(&home);
        let t = target(false);
        let fresh = BTreeSet::new();
        let plan = build(&p, &db, &t, &fresh, None).unwrap();
        assert!(plan.deferred.is_empty());
        assert_eq!((plan.active_count, plan.archived_count), (2, 1));
        assert_eq!(plan.files.len(), 3);
        let delta = plan.shifts["bbb"];
        assert!(delta > 0);
        let child = plan
            .files
            .iter()
            .find(|edit| edit.thread == "aaa")
            .map(after_payload)
            .unwrap();
        assert_eq!(child["history_base"]["thread_id"], "bbb");
        assert_eq!(
            child["history_base"]["end_byte_offset"],
            Value::from(150 + delta)
        );

        let held = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.join("thread-writer-locks").join("bbb.lock"))
            .unwrap();
        held.try_lock().unwrap();
        let occupied = busy(&p).unwrap();
        assert_eq!(occupied, BTreeSet::from(["bbb".to_owned()]));
        let blocked = build(&p, &db, &t, &occupied, None).unwrap();
        assert_eq!(blocked.deferred, vec!["aaa".to_owned(), "bbb".to_owned()]);
        assert_eq!(
            blocked
                .files
                .iter()
                .map(|edit| edit.thread.as_str())
                .collect::<Vec<_>>(),
            vec!["ccc"]
        );
        assert_eq!(
            blocked
                .rows
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["ccc"]
        );
        assert_eq!(
            blocked
                .shifts
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec!["ccc"]
        );
        assert_eq!((blocked.active_count, blocked.archived_count), (2, 1));
        assert_eq!(blocked, build(&p, &db, &t, &occupied, None).unwrap());
        drop(held);

        let independent = BTreeSet::from(["ccc".to_owned()]);
        let partial = build(&p, &db, &t, &independent, None).unwrap();
        assert_eq!(partial.deferred, vec!["ccc".to_owned()]);
        assert_eq!(
            partial
                .files
                .iter()
                .map(|edit| edit.thread.as_str())
                .collect::<Vec<_>>(),
            vec!["bbb", "aaa"]
        );
        assert!(partial.shifts.contains_key("bbb"));
        assert!(!partial.shifts.contains_key("ccc"));
        assert_eq!(((partial.active_count), (partial.archived_count)), (2, 1));
    }

    #[test]
    fn repair_is_limited_to_the_requested_thread() {
        let (_dir, home, db) = setup();
        add(&db, "aaa", false, "custom", Some(OTHER));
        add(&db, "bbb", true, "custom", None);
        let fields = json!({"creator_user_id": OTHER.0, "creator_account_id": OTHER.1});
        let h1 = header("aaa", "custom", fields.clone(), None);
        let h2 = header("aaa", "custom", fields, None);
        let tail = [
            line(json!({"type": "event_msg", "text": "rs_gw_0"}), true),
            b"\xff\xfe\r\n".to_vec(),
        ]
        .concat();
        write_file(
            &home,
            false,
            "rollout-aaa.jsonl",
            &[h1.clone(), placeholder(), tail.clone()].concat(),
        );
        let frame1 = [h2.clone(), placeholder()].concat();
        let compressed = [zstd_frame(&frame1), zstd_frame(&tail)].concat();
        write_file(&home, false, "rollout-aaa_part2.jsonl.zst", &compressed);
        let untouched = [header("bbb", "custom", json!({}), None), placeholder()].concat();
        let other_path = write_file(&home, true, "rollout-bbb.jsonl", &untouched);

        let p = paths(&home);
        let no_busy = BTreeSet::new();
        let selected = BTreeSet::from(["aaa".to_owned()]);
        let plan = build(&p, &db, &target(false), &no_busy, Some(&selected)).unwrap();
        assert_eq!(plan.repairs, 2);
        assert_eq!(plan.repair_hits, BTreeMap::from([("aaa".to_owned(), 2)]));
        assert_eq!((plan.active_count, plan.archived_count), (1, 0));
        assert!(plan.rows.is_empty());
        assert!(plan.deferred.is_empty());
        assert_eq!(plan.files.len(), 2);
        for edit in &plan.files {
            assert_eq!(edit.thread, "aaa");
            assert!(edit.repair);
            assert_eq!(edit.before, edit.after);
            let payload = after_payload(edit);
            assert!(payload.get("account_scoped").is_none());
            assert_eq!(payload["creator_user_id"], OTHER.0);
            assert_eq!(payload["creator_account_id"], OTHER.1);
        }
        assert!(plan.shifts.is_empty());
        assert_eq!(fs::read(&other_path).unwrap(), untouched);
        assert_eq!(
            build(&p, &db, &target(false), &no_busy, Some(&selected)).unwrap(),
            plan
        );

        let occupied = BTreeSet::from(["aaa".to_owned()]);
        let deferred = build(&p, &db, &target(false), &occupied, Some(&selected)).unwrap();
        assert!(
            deferred.files.is_empty() && deferred.rows.is_empty() && deferred.shifts.is_empty()
        );
        assert_eq!(deferred.deferred, vec!["aaa".to_owned()]);
        assert_eq!(deferred.repairs, 0);
        assert!(deferred.repair_hits.is_empty());
        assert_eq!((deferred.active_count, deferred.archived_count), (1, 0));
    }

    #[test]
    fn repair_plans_multiple_targets_once_and_defers_busy_targets() {
        let (_dir, home, db) = setup();
        for (id, archived) in [
            ("aaa", false),
            ("bbb", true),
            ("ccc", false),
            ("zero", false),
            ("busy", false),
            ("busy-bad", false),
            ("busy-zero", false),
            ("other-busy", false),
        ] {
            add(&db, id, archived, "custom", None);
        }
        let hit = placeholder();
        let a1 = [
            header("aaa", "custom", json!({}), None),
            hit.clone(),
            hit.clone(),
        ]
        .concat();
        write_file(&home, false, "rollout-aaa.jsonl", &a1);
        let a2 = [header("aaa", "custom", json!({}), None), hit.clone()].concat();
        write_file(&home, false, "rollout-aaa_part2.jsonl", &a2);
        let b = [header("bbb", "custom", json!({}), None), hit.clone()].concat();
        write_file(&home, true, "rollout-bbb.jsonl.zst", &zstd_frame(&b));
        let c = [
            header("ccc", "custom", json!({}), None),
            hit.clone(),
            hit.clone(),
        ]
        .concat();
        let c_path = write_file(&home, false, "rollout-ccc.jsonl", &c);
        write_file(
            &home,
            false,
            "rollout-zero.jsonl",
            &header("zero", "custom", json!({}), None),
        );
        let busy_file = [header("busy", "custom", json!({}), None), hit.clone()].concat();
        write_file(&home, false, "rollout-busy.jsonl", &busy_file);
        write_file(
            &home,
            false,
            "rollout-busy-zero.jsonl",
            &header("busy-zero", "custom", json!({}), None),
        );
        write_file(
            &home,
            false,
            "rollout-busy-bad.jsonl",
            &[
                header("busy-bad", "custom", json!({}), None),
                b"{\"type\":\"response_item\",\"payload\":{\"id\":\"rs_gw_0\"".to_vec(),
            ]
            .concat(),
        );
        let other_busy = [header("other-busy", "custom", json!({}), None), hit.clone()].concat();
        let other_busy_path = write_file(&home, false, "rollout-other-busy.jsonl", &other_busy);

        let p = paths(&home);
        let targets = BTreeSet::from([
            "aaa".to_owned(),
            "bbb".to_owned(),
            "busy".to_owned(),
            "busy-bad".to_owned(),
            "busy-zero".to_owned(),
        ]);
        let occupied = BTreeSet::from([
            "busy".to_owned(),
            "busy-bad".to_owned(),
            "busy-zero".to_owned(),
            "other-busy".to_owned(),
        ]);
        let plan = build(&p, &db, &target(false), &occupied, Some(&targets)).unwrap();
        assert_eq!(plan.files.len(), 3);
        assert!(plan
            .files
            .iter()
            .all(|edit| edit.repair && edit.before == edit.after));
        assert_eq!(
            plan.files
                .iter()
                .map(|edit| edit.thread.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["aaa", "bbb"])
        );
        assert_eq!(
            plan.repair_hits,
            BTreeMap::from([("aaa".to_owned(), 3), ("bbb".to_owned(), 1)])
        );
        assert_eq!(plan.repairs, 4);
        assert_eq!(
            plan.deferred,
            vec![
                "busy".to_owned(),
                "busy-bad".to_owned(),
                "busy-zero".to_owned()
            ]
        );
        assert_eq!((plan.active_count, plan.archived_count), (4, 1));
        assert!(plan.rows.is_empty() && plan.shifts.is_empty());
        assert_eq!(fs::read(&c_path).unwrap(), c);
        assert_eq!(fs::read(&other_busy_path).unwrap(), other_busy);

        let zero = BTreeSet::from(["zero".to_owned()]);
        let zero_plan = build(&p, &db, &target(false), &occupied, Some(&zero)).unwrap();
        assert_eq!(zero_plan, Plan::default());
        let empty = BTreeSet::new();
        assert!(build(&p, &db, &target(false), &empty, Some(&empty)).is_err());
        let invalid = BTreeSet::from(["aaa".to_owned(), "missing".to_owned()]);
        assert!(build(&p, &db, &target(false), &empty, Some(&invalid)).is_err());
    }

    #[test]
    fn stage_preserves_bytes_across_zstd_frames_and_rejects_bad_input() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let before = header(
            "aaa",
            "custom",
            json!({"creator_user_id": OTHER.0, "creator_account_id": OTHER.1}),
            None,
        );
        let item = placeholder();
        let changed = String::from_utf8(item.clone())
            .unwrap()
            .replacen("\"id\":\"rs_gw_0\"", "\"id\":null     ", 1)
            .into_bytes();
        assert_eq!(changed.len(), item.len());
        let event = line(json!({"type": "event_msg", "text": "rs_gw_0"}), true);
        let chinese = line(json!({"text": "中文"}), true);
        let raw = b"\xff\xfe\r\n".to_vec();
        let body = [item.clone(), event.clone(), raw.clone(), chinese.clone()].concat();
        let frame1 = [before.clone(), item.clone()].concat();
        let source_bytes = [zstd_frame(&frame1), zstd_frame(&body[item.len()..])].concat();
        let source = root.join("rollout-aaa.jsonl.zst");
        fs::write(&source, &source_bytes).unwrap();
        let mut value: Value = serde_json::from_slice(&before).unwrap();
        value["payload"]["account_scoped"] = Value::Bool(true);
        let after = header_bytes(&value).unwrap();
        let edit = FileEdit {
            relative: "sessions/rollout-aaa.jsonl.zst".into(),
            thread: "aaa".into(),
            before: before.clone(),
            after: after.clone(),
            size: source_bytes.len() as u64,
            modified_ns: 1,
            repair: true,
        };
        let stage_dir = root.join("stage");
        let dest = stage_dir.join("out.jsonl.zst");
        stage(&source, &dest, &edit).unwrap();
        let mut decoded = Vec::new();
        Decoder::new(File::open(&dest).unwrap())
            .unwrap()
            .read_to_end(&mut decoded)
            .unwrap();
        let expected = [after.clone(), changed, event, raw, chinese].concat();
        assert_eq!(decoded, expected);
        assert_eq!(fs::read(&source).unwrap(), source_bytes.clone());
        assert!(stage(&source, &dest, &edit).is_err());

        let mut stale = edit.clone();
        stale.before = b"{}\n".to_vec();
        let missing = stage_dir.join("stale.jsonl.zst");
        assert!(stage(&source, &missing, &stale).is_err());
        assert!(!missing.exists());
        let mut corrupt = source_bytes;
        let last = corrupt.last_mut().unwrap();
        *last ^= 1;
        let bad_source = root.join("corrupt.jsonl.zst");
        fs::write(&bad_source, corrupt).unwrap();
        let bad_dest = stage_dir.join("corrupt.jsonl.zst");
        assert!(stage(&bad_source, &bad_dest, &edit).is_err());
    }

    #[test]
    fn repair_line_filters_placeholders_and_keeps_layout() {
        let spaced = b"{\"type\":\"response_item\",\"payload\":{\"type\":\"reasoning\",\"id\": \"rs_gw_0\",\"summary\":[{\"type\":\"summary_text\",\"text\":\"Thinking...\"}]}}\r\n";
        let patched = repair_line(spaced).unwrap();
        assert_eq!(patched.len(), spaced.len());
        assert!(patched.ends_with(b"\r\n"));
        assert_eq!(
            serde_json::from_slice::<Value>(&patched).unwrap()["payload"]["id"],
            Value::Null
        );
        for (key, value) in [
            ("encrypted_content", json!("protected")),
            ("content", json!("text")),
            ("summary", json!([])),
        ] {
            let mut payload = json!({"type": "reasoning", "id": "rs_gw_0", "summary": [{"type": "summary_text", "text": "Thinking..."}]});
            payload[key] = value;
            let record = line(json!({"type": "response_item", "payload": payload}), true);
            assert_eq!(repair_line(&record).unwrap(), record);
        }
    }

    fn no_progress(_: usize, _: usize) {}

    #[test]
    fn scan_repairs_aggregates_segments_and_keeps_counts_disjoint() {
        let (_dir, home, db) = setup();
        for (id, archived) in [
            ("multi", false),
            ("arch", true),
            ("child", false),
            ("clean", false),
            ("review-hit", false),
            ("review-clean", false),
            ("broken", false),
            ("held", false),
        ] {
            add(&db, id, archived, "custom", None);
        }
        let placeholder_with = |fields: Value| -> Vec<u8> {
            let mut payload = json!({"type": "reasoning", "id": "rs_gw_0",
                "summary": [{"type": "summary_text", "text": "Thinking..."}]});
            for (key, value) in fields.as_object().unwrap() {
                payload[key.as_str()] = value.clone();
            }
            line(json!({"type": "response_item", "payload": payload}), true)
        };
        let hit = placeholder();
        let protected = [
            placeholder_with(json!({"encrypted_content": "protected"})),
            placeholder_with(json!({"content": [{"type": "input_text", "text": "body"}]})),
            placeholder_with(json!({"summary": [{"type": "summary_text", "text": "Actual"}]})),
            placeholder_with(json!({"id": "rs_normal"})),
            placeholder_with(json!({"type": "message"})),
            line(json!({"type": "event_msg", "text": "rs_gw_0"}), true),
        ]
        .concat();

        let multi = header("multi", "custom", json!({"creator_user_id": OTHER.0}), None);
        write_file(
            &home,
            false,
            "rollout-multi.jsonl",
            &[
                multi,
                hit.clone(),
                line(json!({"type": "event_msg", "text": "rs_gw_0"}), true),
            ]
            .concat(),
        );
        let frame1 = [
            header("multi", "custom", json!({}), None),
            b"{\"neutral\":true}\r\n".to_vec(),
        ]
        .concat();
        let frame2 = [hit.clone(), protected.clone()].concat();
        write_file(
            &home,
            false,
            "rollout-multi_part2.jsonl.zst",
            &[zstd_frame(&frame1), zstd_frame(&frame2)].concat(),
        );
        write_file(
            &home,
            true,
            "rollout-arch.jsonl.zst",
            &zstd_frame(
                &[
                    header("arch", "custom", json!({}), None),
                    hit.clone(),
                    protected.clone(),
                ]
                .concat(),
            ),
        );
        write_file(
            &home,
            false,
            "rollout-child.jsonl",
            &[
                header("child", "custom", json!({}), Some(("arch", 1))),
                hit.clone(),
            ]
            .concat(),
        );
        write_file(
            &home,
            false,
            "rollout-clean.jsonl",
            &[
                header("clean", "custom", json!({}), None),
                protected.clone(),
            ]
            .concat(),
        );
        write_file(
            &home,
            false,
            "review/rollout-review-hit.jsonl",
            &[header("review-hit", "custom", json!({}), None), hit.clone()].concat(),
        );
        write_file(
            &home,
            false,
            "review/rollout-review-clean.jsonl.zst",
            &zstd_frame(
                &[
                    header("review-clean", "custom", json!({}), None),
                    protected.clone(),
                ]
                .concat(),
            ),
        );
        write_file(
            &home,
            false,
            "rollout-broken.jsonl",
            &[header("broken", "custom", json!({}), None), hit.clone()].concat(),
        );
        let truncated = b"{\"type\":\"response_item\",\"payload\":{\"id\":\"rs_gw_0\"".to_vec();
        write_file(
            &home,
            false,
            "rollout-broken_part3.jsonl",
            &[
                header("broken", "custom", json!({}), None),
                truncated.clone(),
            ]
            .concat(),
        );
        write_file(
            &home,
            false,
            "rollout-held.jsonl",
            &[header("held", "custom", json!({}), None), truncated].concat(),
        );

        let p = paths(&home);
        let occupied = BTreeSet::from(["held".to_owned(), "not-registered".to_owned()]);
        let progress = std::cell::RefCell::new(Vec::new());
        let scan = scan_repairs(&p, &db, &occupied, &|| false, &|processed, total| {
            progress.borrow_mut().push((processed, total))
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            scan.hits,
            BTreeMap::from([
                ("arch".to_owned(), 1),
                ("child".to_owned(), 1),
                ("multi".to_owned(), 2),
                ("review-hit".to_owned(), 1),
            ])
        );
        assert_eq!((scan.checked, scan.busy, scan.failed), (6, 1, 1));
        assert_eq!(scan.checked + scan.busy + scan.failed, 8);
        assert!(!scan.hits.contains_key("clean") && !scan.hits.contains_key("review-clean"));
        assert!(!scan.hits.contains_key("broken") && !scan.hits.contains_key("held"));
        assert_eq!(
            *progress.borrow(),
            (0..=8usize).map(|n| (n, 8usize)).collect::<Vec<_>>()
        );
        assert_eq!(
            scan,
            scan_repairs(&p, &db, &occupied, &|| false, &no_progress)
                .unwrap()
                .unwrap()
        );
    }

    #[test]
    fn scan_repairs_cancels_in_batches_without_partial_results() {
        let (_dir, home, db) = setup();
        add(&db, "long", false, "custom", None);
        let mut source = header("long", "custom", json!({}), None);
        for seq in 0..(SCAN_CANCEL_BATCH * 3 + 7) {
            source.extend_from_slice(&line(json!({"type": "event_msg", "seq": seq}), false));
        }
        source.extend_from_slice(&placeholder());
        write_file(&home, false, "rollout-long.jsonl", &source);
        let p = paths(&home);
        let none = BTreeSet::new();
        let immediate = std::cell::RefCell::new(Vec::new());
        assert_eq!(
            scan_repairs(&p, &db, &none, &|| true, &|a, b| immediate
                .borrow_mut()
                .push((a, b)))
            .unwrap(),
            None
        );
        assert!(immediate.borrow().is_empty());

        let polls = std::cell::Cell::new(0usize);
        let cancel = || {
            polls.set(polls.get() + 1);
            polls.get() >= 8
        };
        let partial = std::cell::RefCell::new(Vec::new());
        assert_eq!(
            scan_repairs(&p, &db, &none, &cancel, &|a, b| partial
                .borrow_mut()
                .push((a, b)))
            .unwrap(),
            None
        );
        assert!(
            polls.get() >= 8,
            "long files must poll cancellation in batches"
        );
        assert_eq!(*partial.borrow(), vec![(0, 1)]);

        let complete = scan_repairs(&p, &db, &none, &|| false, &no_progress)
            .unwrap()
            .unwrap();
        assert_eq!(complete.hits.get("long"), Some(&1));
        assert_eq!(
            (complete.checked, complete.busy, complete.failed),
            (1, 0, 0)
        );
    }

    #[test]
    fn scan_repairs_rejects_structural_errors() {
        let (_dir, home, db) = setup();
        add(&db, "missing", false, "custom", None);
        let p = paths(&home);
        let none = BTreeSet::new();
        let progress = std::cell::RefCell::new(Vec::new());
        assert!(scan_repairs(&p, &db, &none, &|| false, &|a, b| progress
            .borrow_mut()
            .push((a, b)))
        .is_err());
        assert_eq!(*progress.borrow(), vec![(0, 1)]);
    }

    #[test]
    fn scan_repairs_reports_only_initial_progress_for_empty_index() {
        let (_dir, home, db) = setup();
        let p = paths(&home);
        let none = BTreeSet::new();
        let progress = std::cell::RefCell::new(Vec::new());
        let scan = scan_repairs(&p, &db, &none, &|| false, &|a, b| {
            progress.borrow_mut().push((a, b))
        })
        .unwrap()
        .unwrap();
        assert!(scan.hits.is_empty());
        assert_eq!((scan.checked, scan.busy, scan.failed), (0, 0, 0));
        assert_eq!(*progress.borrow(), vec![(0, 0)]);
    }

    #[test]
    fn scan_repairs_checks_locked_clean_sessions_but_keeps_hits_and_truncation_busy() {
        let (_dir, home, db) = setup();
        for id in ["clean-lock", "hit-lock", "cut-lock"] {
            add(&db, id, false, "custom", None);
        }
        write_file(
            &home,
            false,
            "rollout-clean-lock.jsonl",
            &[
                header("clean-lock", "custom", json!({}), None),
                line(json!({"type": "event_msg", "text": "clean"}), true),
            ]
            .concat(),
        );
        write_file(
            &home,
            false,
            "rollout-clean-lock_part2.jsonl.zst",
            &zstd_frame(
                &[
                    header("clean-lock", "custom", json!({}), None),
                    line(json!({"type": "event_msg", "text": "clean"}), true),
                ]
                .concat(),
            ),
        );
        write_file(
            &home,
            false,
            "rollout-hit-lock.jsonl",
            &[header("hit-lock", "custom", json!({}), None), placeholder()].concat(),
        );
        let cut = [
            header("cut-lock", "custom", json!({}), None),
            b"{\"type\":\"event_msg\",\"text\":\"partial\"}".to_vec(),
        ]
        .concat();
        let cut_path = write_file(&home, false, "rollout-cut-lock.jsonl", &cut);
        let locked = BTreeSet::from([
            "clean-lock".to_owned(),
            "hit-lock".to_owned(),
            "cut-lock".to_owned(),
        ]);
        let p = paths(&home);
        let progress = std::cell::RefCell::new(Vec::new());
        let scan = scan_repairs(&p, &db, &locked, &|| false, &|a, b| {
            progress.borrow_mut().push((a, b))
        })
        .unwrap()
        .unwrap();
        assert_eq!((scan.checked, scan.busy, scan.failed), (1, 2, 0));
        assert!(scan.hits.is_empty());
        assert_eq!(
            *progress.borrow(),
            (0..=3usize).map(|n| (n, 3usize)).collect::<Vec<_>>()
        );
        assert_eq!(fs::read(&cut_path).unwrap(), cut);
        assert_eq!(
            fs::read_dir(home.join("thread-writer-locks"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn build_with_progress_counts_sessions_once_and_keeps_old_build() {
        let (_dir, home, db) = setup();
        for (id, archived) in [("aaa", false), ("bbb", true), ("ccc", false)] {
            add(&db, id, archived, "custom", None);
        }
        for (archived, name, id) in [
            (false, "rollout-aaa.jsonl", "aaa"),
            (false, "rollout-aaa_part2.jsonl", "aaa"),
            (true, "rollout-bbb.jsonl", "bbb"),
            (false, "rollout-ccc.jsonl", "ccc"),
        ] {
            write_file(
                &home,
                archived,
                name,
                &[
                    header(id, "custom", json!({}), None),
                    line(json!({"type": "event_msg", "text": id}), true),
                ]
                .concat(),
            );
        }
        let p = paths(&home);
        let t = target(false);
        let no_busy = BTreeSet::new();
        let progress = std::cell::RefCell::new(Vec::new());
        let plan = build_with_progress(&p, &db, &t, &no_busy, None, &|processed, total| {
            progress.borrow_mut().push((processed, total))
        })
        .unwrap();
        assert_eq!(*progress.borrow(), vec![(0, 3), (1, 3), (2, 3), (3, 3)]);
        assert_eq!(plan.files.len(), 4);
        assert_eq!(plan.rows.len(), 3);
        assert_eq!(plan, build(&p, &db, &t, &no_busy, None).unwrap());
    }

    #[test]
    fn build_progress_does_not_report_total_when_plan_validation_fails() {
        let (_dir, home, db) = setup();
        add(&db, "aaa", false, "custom", None);
        add(&db, "bbb", false, "custom", None);
        write_file(
            &home,
            false,
            "rollout-aaa.jsonl",
            &header("aaa", "custom", json!({}), Some(("bbb", 1))),
        );
        write_file(
            &home,
            false,
            "rollout-bbb.jsonl",
            &header("bbb", "custom", json!({}), Some(("aaa", 1))),
        );
        let p = paths(&home);
        let no_busy = BTreeSet::new();
        let progress = std::cell::RefCell::new(Vec::new());
        let result = build_with_progress(&p, &db, &target(false), &no_busy, None, &|a, b| {
            progress.borrow_mut().push((a, b))
        });
        assert!(result.is_err());
        assert_eq!(*progress.borrow(), vec![(0, 2), (1, 2)]);
    }
}
