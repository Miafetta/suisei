use anyhow::{bail, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};
use suisei::{planner, storage, FileEdit, Identity, Paths, Plan, RowEdit, Target};
use tempfile::TempDir;
use zstd::stream::{read::Decoder, write::Encoder};

const MAIN_USER: &str = "user-main";
const MAIN_ACCOUNT: &str = "00000000-0000-0000-0000-000000000001";
const WORK_USER: &str = "user-work-long";
const WORK_ACCOUNT: &str = "00000000-0000-0000-0000-000000000002";
const ACTIVE_SUB: &str = "工作区 #% 100%";
const ARCHIVE_SUB: &str = "归档 #% 100%";
const WRITER_LOCK_ENV: &str = "SUISEI_TEST_WRITER_LOCK";
const WRITER_READY_ENV: &str = "SUISEI_TEST_WRITER_READY";
const LOCK_ENTRY: &str = "hold_session_lock";
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

fn identity(user: &str, account: &str) -> Identity {
    Identity {
        user: user.to_owned(),
        account: account.to_owned(),
    }
}

fn main_identity() -> Identity {
    identity(MAIN_USER, MAIN_ACCOUNT)
}

fn work_identity() -> Identity {
    identity(WORK_USER, WORK_ACCOUNT)
}

fn target(provider: &str, active: Identity, follow_archived: bool) -> Target {
    Target {
        accounts: (provider == "openai").then(|| suisei::Accounts {
            primary: main_identity(),
            active,
        }),
        follow_archived,
    }
}

fn default_target() -> Target {
    target("openai", work_identity(), true)
}

fn json_line(value: Value, ending: &str) -> Vec<u8> {
    let mut line = serde_json::to_vec(&value).unwrap();
    line.extend_from_slice(ending.as_bytes());
    line
}

fn header_line(
    id: &str,
    provider: &str,
    creator: Option<&Identity>,
    account_scoped: bool,
    history_base: Option<(&str, u64)>,
) -> Vec<u8> {
    let mut payload = json!({
        "id": id,
        "model_provider": provider,
        "cwd": "D:/合成项目 #%",
        "source": "cli"
    });
    if let Some(creator) = creator {
        payload["creator_user_id"] = json!(creator.user.as_str());
        payload["creator_account_id"] = json!(creator.account.as_str());
    }
    if account_scoped {
        payload["account_scoped"] = json!(true);
    }
    if let Some((thread_id, end_byte_offset)) = history_base {
        payload["history_base"] = json!({
            "thread_id": thread_id,
            "end_byte_offset": end_byte_offset
        });
    }
    json_line(json!({"type": "session_meta", "payload": payload}), "\r\n")
}

fn row_values(provider: &str, who: &Identity) -> [Option<String>; 3] {
    [
        Some(provider.to_owned()),
        Some(who.user.clone()),
        Some(who.account.clone()),
    ]
}

fn split_header(raw: &[u8]) -> (&[u8], &[u8]) {
    let end = raw
        .iter()
        .position(|&byte| byte == b'\n')
        .map(|index| index + 1)
        .expect("fixture line must end in LF");
    raw.split_at(end)
}

fn header_value(header: &[u8]) -> Value {
    let value: Value = serde_json::from_slice(header).expect("fixture header must be JSON");
    assert_eq!(value["type"], json!("session_meta"));
    value
}

fn payload_of(header: &[u8]) -> Value {
    header_value(header)["payload"].clone()
}

fn assert_header(header: &[u8], provider: &str, creator: &Identity, parent: Option<(&str, i64)>) {
    let payload = payload_of(header);
    assert_eq!(payload["model_provider"], json!(provider));
    assert_eq!(payload["creator_user_id"], json!(creator.user.as_str()));
    assert_eq!(
        payload["creator_account_id"],
        json!(creator.account.as_str())
    );
    assert_eq!(payload["account_scoped"], json!(true));
    if let Some((thread_id, end)) = parent {
        assert_eq!(payload["history_base"]["thread_id"], json!(thread_id));
        assert_eq!(
            payload["history_base"]["end_byte_offset"].as_i64(),
            Some(end)
        );
    }
}

fn zstd_frames(parts: &[&[u8]]) -> Vec<u8> {
    let mut packed: Vec<u8> = Vec::new();
    for part in parts {
        assert!(
            !part.is_empty(),
            "a Zstandard fixture frame must not be empty"
        );
        let mut encoder = Encoder::new(Vec::new(), 1).unwrap();
        encoder.write_all(part).unwrap();
        let frame: Vec<u8> = encoder.finish().unwrap();
        packed.extend_from_slice(&frame);
    }
    packed
}

fn multi_frame_file(path: &Path, plain: &[u8]) {
    let header_end = plain.iter().position(|&byte| byte == b'\n').unwrap() + 1;
    assert!(
        header_end >= 4 && plain.len() > header_end + 4,
        "fixture needs a header and a body"
    );
    // The first frame ends inside the header, so decoding only one frame cannot find a header line.
    let first = header_end / 2;
    let second = header_end + (plain.len() - header_end) / 2;
    let packed = zstd_frames(&[&plain[..first], &plain[first..second], &plain[second..]]);
    let magics = packed
        .windows(4)
        .filter(|window| *window == ZSTD_MAGIC.as_slice())
        .count();
    assert!(
        magics >= 3,
        "synthetic fixture must contain distinct Zstandard frames"
    );
    fs::write(path, packed).unwrap();
}

fn unpack_file(path: &Path) -> Vec<u8> {
    let mut raw = fs::read(path).unwrap();
    if path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with(".zst")
    {
        let mut decoded = Vec::new();
        {
            let mut decoder = Decoder::new(raw.as_slice()).unwrap();
            decoder.read_to_end(&mut decoded).unwrap();
        }
        raw = decoded;
    }
    raw
}

fn segment_key(relative: &Path) -> String {
    let name = relative.file_name().and_then(|name| name.to_str()).unwrap();
    let stem = name.strip_suffix(".zst").unwrap_or(name);
    let stem = stem
        .strip_suffix(".jsonl")
        .unwrap()
        .strip_prefix("rollout-")
        .unwrap();
    // Python 基线的物理分段键：首段为线程 ID，带 _partN 后缀的段取 partN。
    stem.rsplit_once('_')
        .map_or_else(|| stem.to_owned(), |(_, suffix)| suffix.to_owned())
}

fn shifts_from_edits(plan: &Plan) -> BTreeMap<String, i64> {
    let mut shifts = BTreeMap::new();
    for edit in &plan.files {
        let delta = edit.after.len() as i64 - edit.before.len() as i64;
        if delta != 0 {
            *shifts.entry(segment_key(&edit.relative)).or_default() += delta;
        }
    }
    shifts
}

fn edit_for<'a>(plan: &'a Plan, file_name: &str) -> &'a FileEdit {
    let mut found = plan
        .files
        .iter()
        .filter(|edit| edit.relative.file_name().and_then(|name| name.to_str()) == Some(file_name));
    let edit = found
        .next()
        .unwrap_or_else(|| panic!("missing edit for {file_name}"));
    assert!(found.next().is_none(), "multiple edits for {file_name}");
    edit
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ThreadRow {
    id: String,
    archived: bool,
    provider: String,
    user: Option<String>,
    account: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TurnRow {
    thread: String,
    start: Option<i64>,
    end: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProjectionRow {
    thread: String,
    next: Option<i64>,
    revision: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct History {
    turns: Vec<TurnRow>,
    projections: Vec<ProjectionRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    files: BTreeMap<PathBuf, Vec<u8>>,
    rows: Vec<ThreadRow>,
    history: History,
}

struct Fixture {
    // 先于临时目录声明，Windows 上先关闭 SQLite 句柄再清理目录。
    db: Connection,
    paths: Paths,
    _temp: TempDir,
}

impl Fixture {
    fn store(&self) -> storage::Store<'_> {
        storage::Store::new(&self.paths, self._temp.path())
    }
    fn new() -> Self {
        let temp = tempfile::Builder::new()
            .prefix("Suisei 合成 #%")
            .tempdir()
            .unwrap();
        let root = temp.path().join("中文 数据 #%");
        let home = root.join("Codex 根 #%");
        let sqlite_dir = root.join("SQLite 库 #%");
        let cc = root.join("CC Switch 数据 #%");
        let lock_dir = home.join("thread-writer-locks");
        for dir in [&home, &sqlite_dir, &cc, &lock_dir] {
            fs::create_dir_all(dir).unwrap();
        }
        let active_dir = home.join("sessions").join(ACTIVE_SUB);
        let archive_dir = home.join("archived_sessions").join(ARCHIVE_SUB);
        fs::create_dir_all(&active_dir).unwrap();
        fs::create_dir_all(&archive_dir).unwrap();
        let paths = Paths {
            home: home.clone(),
            sqlite: sqlite_dir.clone(),
            cc,
        };

        let db = Connection::open(sqlite_dir.join("state_5.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE threads (
                id TEXT PRIMARY KEY, archived INTEGER NOT NULL,
                model_provider TEXT NOT NULL, creator_user_id TEXT, creator_account_id TEXT
            );",
        )
        .unwrap();
        for (id, archived, provider, user, account) in [
            ("aaa", 0, "custom", WORK_USER, WORK_ACCOUNT),
            ("bbb", 1, "openai", MAIN_USER, MAIN_ACCOUNT),
            ("ccc", 0, "custom", WORK_USER, WORK_ACCOUNT),
        ] {
            db.execute(
                "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, archived, provider, user, account],
            )
            .unwrap();
        }

        let main = main_identity();
        let work = work_identity();
        let bbb_header = header_line("bbb", "openai", Some(&main), true, None);
        let parent_header_len = bbb_header.len() as u64;
        let mut parent_body = json_line(
            json!({"type": "response_item", "payload": {
                "type": "message", "role": "assistant", "content": "合成内容\r\n保留 字节 #%"
            }}),
            "\r\n",
        );
        parent_body.extend_from_slice(&json_line(
            json!({"type": "event_msg", "payload": {
                "text": "中文正文", "nested": {"padding": "    "}
            }}),
            "\n",
        ));
        parent_body
            .extend_from_slice("{\"custom\": true, \"note\": \"保留尾随空格\"} \r\n".as_bytes());
        let mut parent_plain = bbb_header.clone();
        parent_plain.extend_from_slice(&parent_body);
        multi_frame_file(&archive_dir.join("rollout-bbb.jsonl.zst"), &parent_plain);

        let mut second_plain = bbb_header.clone();
        second_plain.extend_from_slice(&json_line(
            json!({"type": "response_item", "payload": {
                "text": "后继物理分段的正文", "hash": "#%"
            }}),
            "\r\n",
        ));
        second_plain.extend_from_slice(&json_line(
            json!({"type": "event_msg", "payload": {"last": true}}),
            "\n",
        ));
        multi_frame_file(
            &archive_dir.join("rollout-bbb_part2.jsonl.zst"),
            &second_plain,
        );

        let mut aaa_plain = header_line(
            "aaa",
            "custom",
            Some(&work),
            true,
            Some(("bbb", parent_header_len)),
        );
        aaa_plain.extend_from_slice(&json_line(
            json!({"type": "response_item", "payload": {
                "type": "message", "role": "user", "content": "合成用户记录\r\n#%"
            }}),
            "\r\n",
        ));
        aaa_plain.extend_from_slice(&json_line(
            json!({"type": "event_msg", "payload": {
                "text": "分支正文", "padding": "  "
            }}),
            "\n",
        ));
        fs::write(active_dir.join("rollout-aaa.jsonl"), aaa_plain).unwrap();

        let mut ccc_plain = header_line("ccc", "custom", Some(&work), true, None);
        ccc_plain.extend_from_slice(&json_line(
            json!({"type": "response_item", "payload": {
                "type": "message", "content": "独立会话", "note": "%#"
            }}),
            "\r\n",
        ));
        fs::write(active_dir.join("rollout-ccc.jsonl"), ccc_plain).unwrap();

        let hist = Connection::open(sqlite_dir.join("thread_history_1.sqlite")).unwrap();
        hist.execute_batch(
            "CREATE TABLE thread_turns (
                thread_id TEXT, rollout_byte_offset INTEGER, rollout_end_byte_offset INTEGER
            );
            CREATE TABLE thread_history_projection_state (
                thread_id TEXT, next_rollout_byte_offset INTEGER, items_revision_byte_offset INTEGER
            );",
        )
        .unwrap();
        let base = parent_header_len as i64;
        let turns: [(&str, i64, Option<i64>); 5] = [
            ("aaa", 500, Some(800)),
            ("bbb", base + 17, Some(4096)),
            ("part2", 100, None),
            ("ccc", 50, Some(700)),
            ("other", 700, Some(1000)),
        ];
        for (thread, start, end) in turns {
            hist.execute(
                "INSERT INTO thread_turns VALUES (?1, ?2, ?3)",
                params![thread, start, end],
            )
            .unwrap();
        }
        let projections: [(&str, i64, i64); 5] = [
            ("aaa", 600, 120),
            ("bbb", base + 23, 40),
            ("part2", 7, 13),
            ("ccc", 90, 35),
            ("other", 900, 1400),
        ];
        for (thread, next, revision) in projections {
            hist.execute(
                "INSERT INTO thread_history_projection_state VALUES (?1, ?2, ?3)",
                params![thread, next, revision],
            )
            .unwrap();
        }
        drop(hist);

        Self {
            db,
            paths,
            _temp: temp,
        }
    }

    fn session_files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = ["sessions", "archived_sessions"]
            .into_iter()
            .flat_map(|folder| walkdir::WalkDir::new(self.paths.home.join(folder)).into_iter())
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_file())
            .filter_map(|entry| {
                let wanted = {
                    let name = entry.file_name().to_string_lossy();
                    name.starts_with("rollout-")
                        && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
                };
                wanted.then(|| entry.into_path())
            })
            .collect();
        files.sort();
        files
    }

    fn file(&self, name: &str) -> PathBuf {
        let mut found = self
            .session_files()
            .into_iter()
            .filter(|path| path.file_name().and_then(|entry| entry.to_str()) == Some(name));
        let path = found
            .next()
            .unwrap_or_else(|| panic!("fixture file missing: {name}"));
        assert!(found.next().is_none(), "duplicate fixture file: {name}");
        path
    }

    fn lock_file(&self, id: &str) -> PathBuf {
        self.paths
            .home
            .join("thread-writer-locks")
            .join(format!("{id}.lock"))
    }

    fn busy(&self) -> BTreeSet<String> {
        planner::busy(&self.paths).unwrap()
    }

    fn plan(&self, target: &Target) -> Plan {
        self.plan_with(target, None).unwrap()
    }

    fn plan_with(&self, target: &Target, repair: Option<&BTreeSet<String>>) -> Result<Plan> {
        let busy = planner::busy(&self.paths)?;
        planner::build(&self.paths, &self.db, target, &busy, repair)
    }

    fn apply(&self, target: &Target, plan: &Plan, repair: Option<&BTreeSet<String>>) -> Result<()> {
        let allowed = || -> Result<()> { Ok(()) };
        storage::apply(self.store(), target, plan, repair, &allowed)
    }

    fn sync(&self, target: &Target) -> Plan {
        let plan = self.plan(target);
        if !plan.files.is_empty() || !plan.rows.is_empty() {
            self.apply(target, &plan, None).unwrap();
        }
        plan
    }

    fn bodies(&self) -> BTreeMap<String, Vec<u8>> {
        self.session_files()
            .into_iter()
            .map(|path| {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let raw = unpack_file(&path);
                (name, split_header(&raw).1.to_vec())
            })
            .collect()
    }

    fn rows(&self) -> Vec<ThreadRow> {
        let mut statement = self
            .db
            .prepare("SELECT id, archived, model_provider, creator_user_id, creator_account_id FROM threads ORDER BY id")
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                Ok(ThreadRow {
                    id: row.get(0)?,
                    archived: row.get::<_, i64>(1)? != 0,
                    provider: row.get(2)?,
                    user: row.get(3)?,
                    account: row.get(4)?,
                })
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        rows
    }

    fn turns(&self) -> Vec<TurnRow> {
        let db = Connection::open(self.paths.sqlite.join("thread_history_1.sqlite")).unwrap();
        let mut statement = db
            .prepare("SELECT thread_id, rollout_byte_offset, rollout_end_byte_offset FROM thread_turns ORDER BY thread_id")
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                Ok(TurnRow {
                    thread: row.get(0)?,
                    start: row.get(1)?,
                    end: row.get(2)?,
                })
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        rows
    }

    fn projections(&self) -> Vec<ProjectionRow> {
        let db = Connection::open(self.paths.sqlite.join("thread_history_1.sqlite")).unwrap();
        let mut statement = db
            .prepare("SELECT thread_id, next_rollout_byte_offset, items_revision_byte_offset FROM thread_history_projection_state ORDER BY thread_id")
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                Ok(ProjectionRow {
                    thread: row.get(0)?,
                    next: row.get(1)?,
                    revision: row.get(2)?,
                })
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        rows
    }

    fn history(&self) -> History {
        History {
            turns: self.turns(),
            projections: self.projections(),
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            files: self
                .session_files()
                .into_iter()
                .map(|path| {
                    let relative = path.strip_prefix(&self.paths.home).unwrap().to_path_buf();
                    (relative, fs::read(&path).unwrap())
                })
                .collect(),
            rows: self.rows(),
            history: self.history(),
        }
    }

    fn assert_history_shifted(&self, before: &History, plan: &Plan) {
        let expected_turns: Vec<TurnRow> = before
            .turns
            .iter()
            .map(|row| {
                let delta = plan.shifts.get(row.thread.as_str()).copied().unwrap_or(0);
                TurnRow {
                    thread: row.thread.clone(),
                    start: row.start.map(|value| value + delta),
                    end: row.end.map(|value| value + delta),
                }
            })
            .collect();
        assert_eq!(
            self.turns(),
            expected_turns,
            "turn offsets must move by each segment's header delta"
        );
        let expected_projections: Vec<ProjectionRow> = before
            .projections
            .iter()
            .map(|row| {
                let delta = plan.shifts.get(row.thread.as_str()).copied().unwrap_or(0);
                ProjectionRow {
                    thread: row.thread.clone(),
                    next: row.next.map(|value| value + delta),
                    revision: row.revision.map(|value| value + delta),
                }
            })
            .collect();
        assert_eq!(
            self.projections(),
            expected_projections,
            "projection offsets must use the same deltas"
        );
    }

    fn assert_row(&self, id: &str, archived: bool, provider: &str, creator: &Identity) {
        let rows = self.rows();
        let row = rows.iter().find(|row| row.id == id).expect("fixture row");
        assert_eq!(row.archived, archived, "archive flag for {id}");
        assert_eq!(row.provider, provider, "provider for {id}");
        assert_eq!(
            row.user.as_deref(),
            Some(creator.user.as_str()),
            "creator for {id}"
        );
        assert_eq!(
            row.account.as_deref(),
            Some(creator.account.as_str()),
            "account for {id}"
        );
    }

    fn assert_header(
        &self,
        file_name: &str,
        provider: &str,
        creator: &Identity,
        parent: Option<(&str, i64)>,
    ) {
        let raw = unpack_file(&self.file(file_name));
        let (header, _) = split_header(&raw);
        assert_header(header, provider, creator, parent);
    }

    fn assert_branch_end_matches_parent(&self) {
        let parent_raw = unpack_file(&self.file("rollout-bbb.jsonl.zst"));
        let (parent_header, _) = split_header(&parent_raw);
        let child_raw = unpack_file(&self.file("rollout-aaa.jsonl"));
        let (child_header, _) = split_header(&child_raw);
        let payload = payload_of(child_header);
        assert_eq!(payload["history_base"]["thread_id"], json!("bbb"));
        assert_eq!(
            payload["history_base"]["end_byte_offset"].as_u64(),
            Some(parent_header.len() as u64),
            "child branch must end at the current decompressed parent header"
        );
    }
}

fn assert_converged(fixture: &Fixture, target: &Target) {
    let plan = fixture.plan(target);
    assert!(plan.files.is_empty(), "expected no file edits: {plan:?}");
    assert!(plan.rows.is_empty(), "expected no index edits: {plan:?}");
    assert!(plan.shifts.is_empty(), "expected no offset edits: {plan:?}");
    assert!(
        plan.deferred.is_empty(),
        "expected no deferred sessions: {plan:?}"
    );
    assert_eq!(plan.repairs, 0);
}

fn exact_record_with_metadata(ending: &str) -> Vec<u8> {
    json_line(
        json!({"type": "response_item", "payload": {
            "type": "reasoning",
            "id": "rs_gw_0",
            "summary": [{"type": "summary_text", "text": "Thinking..."}],
            "content": null,
            "encrypted_content": null,
            "metadata": {"source": "合成 #%"}
        }}),
        ending,
    )
}

fn item_record(
    ending: &str,
    id: Value,
    item_type: &str,
    summary: Value,
    content: Value,
    encrypted_content: Value,
) -> Vec<u8> {
    json_line(
        json!({"type": "response_item", "payload": {
            "type": item_type,
            "id": id,
            "summary": summary,
            "content": content,
            "encrypted_content": encrypted_content
        }}),
        ending,
    )
}

fn is_exact_placeholder(value: &Value) -> bool {
    value["type"] == json!("response_item")
        && value["payload"]["type"] == json!("reasoning")
        && value["payload"]["id"] == json!("rs_gw_0")
        && value["payload"]["summary"] == json!([{"type": "summary_text", "text": "Thinking..."}])
        && value["payload"]["content"].is_null()
        && value["payload"]["encrypted_content"].is_null()
}

struct SessionLock {
    child: Child,
    stdin: Option<ChildStdin>,
    ready: PathBuf,
    active: bool,
}

impl SessionLock {
    fn start(home: &Path, id: &str) -> Self {
        let lock_path = home.join("thread-writer-locks").join(format!("{id}.lock"));
        fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .unwrap();
        let ready = home
            .join("thread-writer-locks")
            .join(format!(".ready-{id}-{}", std::process::id()));
        let _ = fs::remove_file(&ready);
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", LOCK_ENTRY, "--ignored", "--nocapture"])
            .env(WRITER_LOCK_ENV, &lock_path)
            .env(WRITER_READY_ENV, &ready)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if ready.is_file() {
                break;
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("lock-holder process exited before acquiring the session lock: {status}");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&ready);
                panic!("lock-holder process did not acquire the session lock in time");
            }
            thread::sleep(Duration::from_millis(10));
        }
        Self {
            child,
            stdin: Some(stdin),
            ready,
            active: true,
        }
    }

    fn release(mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                let _ = fs::remove_file(&self.ready);
                self.active = false;
                assert!(status.success(), "lock-holder process failed: {status}");
                return;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                let _ = fs::remove_file(&self.ready);
                self.active = false;
                panic!("lock-holder process did not release its session lock in time");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        if self.active {
            drop(self.stdin.take());
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = fs::remove_file(&self.ready);
        }
    }
}

#[test]
#[ignore = "只由跨进程会话锁测试启动"]
fn hold_session_lock() {
    let Some(lock_path) = std::env::var_os(WRITER_LOCK_ENV) else {
        return;
    };
    let ready = PathBuf::from(std::env::var_os(WRITER_READY_ENV).expect("ready path"));
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(PathBuf::from(lock_path))
        .expect("fixture writer lock");
    lock.try_lock()
        .expect("fixture writer lock must be free in the child");
    fs::write(&ready, b"held").unwrap();
    let mut release = Vec::new();
    std::io::stdin().read_to_end(&mut release).unwrap();
    drop(lock);
}

#[test]
fn sync_preserves_transcripts_updates_offsets_and_is_idempotent() {
    let fixture = Fixture::new();
    let target = default_target();
    let work = work_identity();
    let initial = fixture.snapshot();
    let bodies = fixture.bodies();
    let original_parent_len = split_header(&unpack_file(&fixture.file("rollout-bbb.jsonl.zst")))
        .0
        .len();

    let plan = fixture.plan(&target);
    assert_eq!(plan.files.len(), 4);
    assert_eq!(plan.rows.len(), 3);
    assert_eq!(plan.repairs, 0);
    assert!(plan.deferred.is_empty());
    let expected_shifts = shifts_from_edits(&plan);
    assert!(
        expected_shifts.get("bbb").copied().unwrap_or(0) > 0,
        "parent header must grow"
    );
    let actual_shifts: BTreeMap<String, i64> = plan
        .shifts
        .iter()
        .filter(|(_, delta)| **delta != 0)
        .map(|(key, delta)| (key.clone(), *delta))
        .collect();
    assert_eq!(actual_shifts, expected_shifts);

    for edit in &plan.files {
        let source = fixture.paths.home.join(&edit.relative);
        let raw = unpack_file(&source);
        let (header, _) = split_header(&raw);
        let metadata = fs::metadata(&source).unwrap();
        assert_eq!(edit.before.as_slice(), header);
        assert!(edit.after.ends_with(b"\n"));
        assert_ne!(edit.after, edit.before);
        assert!(!edit.repair);
        assert_eq!(edit.size, metadata.len());
        let modified = metadata
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap();
        assert_eq!(edit.modified_ns, modified.as_nanos());
        assert!(
            edit.relative.components().count() >= 3,
            "edits use relative nested paths"
        );
    }
    for name in [
        "rollout-aaa.jsonl",
        "rollout-bbb.jsonl.zst",
        "rollout-bbb_part2.jsonl.zst",
        "rollout-ccc.jsonl",
    ] {
        assert!(plan.files.iter().any(|edit| edit.relative.ends_with(name)));
    }

    let parent_end = original_parent_len as i64 + expected_shifts.get("bbb").copied().unwrap_or(0);
    let by_id: BTreeMap<String, &RowEdit> =
        plan.rows.iter().map(|row| (row.id.clone(), row)).collect();
    assert_eq!(by_id.len(), 3);
    for (id, before_provider, after_provider, before_identity, after_identity) in [
        ("aaa", "custom", "openai", work_identity(), work_identity()),
        ("bbb", "openai", "openai", main_identity(), work_identity()),
        ("ccc", "custom", "openai", work_identity(), work_identity()),
    ] {
        let row = by_id.get(id).unwrap();
        assert_eq!(row.before, row_values(before_provider, &before_identity));
        assert_eq!(row.after, row_values(after_provider, &after_identity));
    }
    let aaa_edit = edit_for(&plan, "rollout-aaa.jsonl");
    assert_eq!(
        payload_of(&aaa_edit.after)["history_base"]["thread_id"],
        json!("bbb")
    );
    assert_eq!(
        payload_of(&aaa_edit.after)["history_base"]["end_byte_offset"].as_i64(),
        Some(parent_end)
    );
    assert_header(&aaa_edit.after, "openai", &work, Some(("bbb", parent_end)));
    assert_header(
        &edit_for(&plan, "rollout-ccc.jsonl").after,
        "openai",
        &work,
        None,
    );
    for name in ["rollout-bbb.jsonl.zst", "rollout-bbb_part2.jsonl.zst"] {
        let edit = edit_for(&plan, name);
        assert_header(&edit.after, "openai", &work, None);
        assert_eq!(payload_of(&edit.after)["id"], json!("bbb"));
    }

    fixture.apply(&target, &plan, None).unwrap();
    assert_eq!(fixture.bodies(), bodies);
    for edit in &plan.files {
        let raw = unpack_file(&fixture.paths.home.join(&edit.relative));
        let (header, _) = split_header(&raw);
        assert_eq!(header, edit.after.as_slice());
    }
    for id in ["aaa", "ccc"] {
        fixture.assert_row(id, false, "openai", &work);
    }
    fixture.assert_row("bbb", true, "openai", &work);
    fixture.assert_history_shifted(&initial.history, &plan);
    fixture.assert_header(
        "rollout-aaa.jsonl",
        "openai",
        &work,
        Some(("bbb", parent_end)),
    );
    fixture.assert_branch_end_matches_parent();
    let report = storage::inspect(fixture.store(), 36_500).unwrap();
    assert_eq!(report.recovery, "none");
    assert!(report.bytes > 0);
    assert!(report.free > 0);
    assert_converged(&fixture, &target);
}

#[test]
fn account_and_archive_switches_preserve_transcript_bytes() {
    let fixture = Fixture::new();
    let main = main_identity();
    let work = work_identity();
    let initial_bodies = fixture.bodies();
    let target_a = default_target();
    let plan = fixture.sync(&target_a);
    assert_eq!(plan.files.len(), 4);
    fixture.assert_row("aaa", false, "openai", &work);
    fixture.assert_row("bbb", true, "openai", &work);
    fixture.assert_row("ccc", false, "openai", &work);
    fixture.assert_branch_end_matches_parent();

    // 官方账号切换，归档跟随活动账号。
    let account_target = target("openai", main.clone(), true);
    let before_history = fixture.history();
    let plan = fixture.sync(&account_target);
    assert!(!plan.files.is_empty());
    fixture.assert_history_shifted(&before_history, &plan);
    assert_eq!(fixture.bodies(), initial_bodies);
    for name in [
        "rollout-aaa.jsonl",
        "rollout-bbb.jsonl.zst",
        "rollout-bbb_part2.jsonl.zst",
        "rollout-ccc.jsonl",
    ] {
        fixture.assert_header(name, "openai", &main, None);
    }
    for id in ["aaa", "ccc"] {
        fixture.assert_row(id, false, "openai", &main);
    }
    fixture.assert_row("bbb", true, "openai", &main);
    fixture.assert_branch_end_matches_parent();
    assert_converged(&fixture, &account_target);

    // 切到中转站并固定归档主账号：只有活动会话改变。
    let fixed_target = target("custom", work.clone(), false);
    let before_history = fixture.history();
    let plan = fixture.sync(&fixed_target);
    assert_eq!(plan.files.len(), 2);
    assert!(plan
        .files
        .iter()
        .all(|edit| edit.thread == "aaa" || edit.thread == "ccc"));
    fixture.assert_history_shifted(&before_history, &plan);
    assert_eq!(fixture.bodies(), initial_bodies);
    fixture.assert_header("rollout-aaa.jsonl", "custom", &main, None);
    fixture.assert_header("rollout-ccc.jsonl", "custom", &main, None);
    fixture.assert_header("rollout-bbb.jsonl.zst", "openai", &main, None);
    fixture.assert_header("rollout-bbb_part2.jsonl.zst", "openai", &main, None);
    for id in ["aaa", "ccc"] {
        fixture.assert_row(id, false, "custom", &main);
    }
    fixture.assert_row("bbb", true, "openai", &main);
    fixture.assert_branch_end_matches_parent();
    assert_converged(&fixture, &fixed_target);

    // 外部归档 aaa：移动文件并翻转 archived，再同步其固定的目标归属。
    let from = fixture.file("rollout-aaa.jsonl");
    let to = fixture
        .paths
        .home
        .join("archived_sessions")
        .join(ARCHIVE_SUB)
        .join("rollout-aaa.jsonl");
    fs::rename(&from, &to).unwrap();
    fixture
        .db
        .execute("UPDATE threads SET archived=1 WHERE id='aaa'", [])
        .unwrap();
    let before_history = fixture.history();
    let plan = fixture.sync(&fixed_target);
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].thread, "aaa");
    fixture.assert_history_shifted(&before_history, &plan);
    assert_eq!(fixture.bodies(), initial_bodies);
    fixture.assert_row("aaa", true, "openai", &main);
    fixture.assert_row("ccc", false, "custom", &main);
    fixture.assert_row("bbb", true, "openai", &main);
    fixture.assert_header("rollout-aaa.jsonl", "openai", &main, None);
    fixture.assert_branch_end_matches_parent();
    assert_converged(&fixture, &fixed_target);

    // 外部取消归档 aaa：活动目标与正文都正确恢复。
    let restored = fixture
        .paths
        .home
        .join("sessions")
        .join(ACTIVE_SUB)
        .join("rollout-aaa.jsonl");
    fs::rename(&to, &restored).unwrap();
    fixture
        .db
        .execute("UPDATE threads SET archived=0 WHERE id='aaa'", [])
        .unwrap();
    let active_target = target("openai", work.clone(), false);
    let before_history = fixture.history();
    let plan = fixture.sync(&active_target);
    assert_eq!(plan.files.len(), 2);
    assert!(plan
        .files
        .iter()
        .all(|edit| edit.thread == "aaa" || edit.thread == "ccc"));
    fixture.assert_history_shifted(&before_history, &plan);
    assert_eq!(fixture.bodies(), initial_bodies);
    for id in ["aaa", "ccc"] {
        fixture.assert_row(id, false, "openai", &work);
    }
    fixture.assert_row("bbb", true, "openai", &main);
    fixture.assert_header("rollout-aaa.jsonl", "openai", &work, None);
    fixture.assert_header("rollout-ccc.jsonl", "openai", &work, None);
    fixture.assert_branch_end_matches_parent();
    assert_converged(&fixture, &active_target);
}

#[test]
fn stage_validates_original_header_and_body() {
    let fixture = Fixture::new();
    let target = default_target();
    let plan = fixture.plan(&target);
    let staging = tempfile::Builder::new()
        .prefix("Suisei 暂存 #%")
        .tempdir()
        .unwrap();

    for edit in &plan.files {
        let source = fixture.paths.home.join(&edit.relative);
        let source_before = fs::read(&source).unwrap();
        let dest = staging.path().join(&edit.relative);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        planner::stage(&source, &dest, edit).unwrap();
        let original = unpack_file(&source);
        let (original_header, original_body) = split_header(&original);
        assert_eq!(original_header, edit.before.as_slice());
        let mut expected = edit.after.clone();
        expected.extend_from_slice(original_body);
        assert_eq!(unpack_file(&dest), expected);
        assert_eq!(
            fs::read(&source).unwrap(),
            source_before,
            "stage must not alter its source"
        );
    }

    let source = fixture.file("rollout-bbb.jsonl.zst");
    let mut bad = edit_for(&plan, "rollout-bbb.jsonl.zst").clone();
    bad.before = json_line(
        json!({"type": "session_meta", "payload": {"id": "bbb", "model_provider": "custom"}}),
        "\r\n",
    );
    let rejected = staging
        .path()
        .join("bad-header")
        .join("rollout-bbb.jsonl.zst");
    fs::create_dir_all(rejected.parent().unwrap()).unwrap();
    assert!(planner::stage(&source, &rejected, &bad).is_err());

    let edit = edit_for(&plan, "rollout-bbb.jsonl.zst");
    let source = fixture.file("rollout-bbb.jsonl.zst");
    let mut changed = fs::read(&source).unwrap();
    let truncated = changed.len() - 4;
    changed.truncate(truncated);
    fs::write(&source, changed).unwrap();
    let rejected = staging.path().join("bad-data").join(&edit.relative);
    fs::create_dir_all(rejected.parent().unwrap()).unwrap();
    assert!(planner::stage(&source, &rejected, edit).is_err());
}

#[test]
fn repairs_only_exact_placeholder_in_target_thread() {
    let fixture = Fixture::new();
    let target = default_target();
    fixture.sync(&target);
    assert_converged(&fixture, &target);
    // 多选集合中只有 bbb 有命中；被选中但没有命中的 ccc 不得被顺带改写。
    let repairs = BTreeSet::from(["bbb".to_owned(), "ccc".to_owned()]);
    let rows_before = fixture.rows();
    let history_before = fixture.history();

    let aaa_path = fixture.file("rollout-aaa.jsonl");
    let ccc_path = fixture.file("rollout-ccc.jsonl");
    let ccc_before = fs::read(&ccc_path).unwrap();
    OpenOptions::new()
        .append(true)
        .open(&aaa_path)
        .unwrap()
        .write_all(&exact_record_with_metadata("\r\n"))
        .unwrap();
    let aaa_before = fs::read(&aaa_path).unwrap();

    let thinking = json!([{"type": "summary_text", "text": "Thinking..."}]);
    let mut added = Vec::new();
    added.extend_from_slice(&exact_record_with_metadata("\r\n"));
    added.extend_from_slice(&item_record(
        "\n",
        json!("rs_gw_0"),
        "reasoning",
        thinking.clone(),
        Value::Null,
        Value::Null,
    ));
    added.extend_from_slice(&item_record(
        "\n",
        json!("rs_gw_0"),
        "message",
        thinking.clone(),
        Value::Null,
        Value::Null,
    ));
    added.extend_from_slice(&item_record(
        "\r\n",
        json!("rs_other"),
        "reasoning",
        thinking.clone(),
        Value::Null,
        Value::Null,
    ));
    added.extend_from_slice(&item_record(
        "\n",
        json!("rs_gw_0"),
        "reasoning",
        thinking.clone(),
        Value::Null,
        json!("protected-cipher"),
    ));
    added.extend_from_slice(&item_record(
        "\r\n",
        json!("rs_gw_0"),
        "reasoning",
        thinking.clone(),
        json!("protected-content"),
        Value::Null,
    ));
    added.extend_from_slice(&item_record(
        "\n",
        json!("rs_gw_0"),
        "reasoning",
        json!([{"type": "summary_text", "text": "Thinking differently"}]),
        Value::Null,
        Value::Null,
    ));
    added.extend_from_slice(&item_record(
        "\r\n",
        json!("rs_gw_0"),
        "reasoning",
        json!([
            {"type": "summary_text", "text": "Thinking..."},
            {"type": "summary_text", "text": "extra"}
        ]),
        Value::Null,
        Value::Null,
    ));
    added.extend_from_slice(&item_record(
        "\n",
        Value::Null,
        "reasoning",
        thinking.clone(),
        Value::Null,
        Value::Null,
    ));
    added.extend_from_slice(&json_line(
        json!({"type": "event_msg", "payload": {
            "type": "reasoning", "id": "rs_gw_0", "summary": thinking.clone(),
            "content": null, "encrypted_content": null
        }}),
        "\r\n",
    ));
    let bbb_path = fixture.file("rollout-bbb.jsonl.zst");
    let mut bbb_plain = unpack_file(&bbb_path);
    bbb_plain.extend_from_slice(&added);
    multi_frame_file(&bbb_path, &bbb_plain);

    let part2_path = fixture.file("rollout-bbb_part2.jsonl.zst");
    let mut part2_plain = unpack_file(&part2_path);
    part2_plain.extend_from_slice(&exact_record_with_metadata("\n"));
    part2_plain.extend_from_slice(&item_record(
        "\r\n",
        json!("rs_gw_0"),
        "reasoning",
        thinking,
        Value::Null,
        json!("protected"),
    ));
    multi_frame_file(&part2_path, &part2_plain);
    let modified: BTreeMap<&str, Vec<u8>> = [
        ("rollout-bbb.jsonl.zst", bbb_plain),
        ("rollout-bbb_part2.jsonl.zst", part2_plain),
    ]
    .into_iter()
    .collect();

    let plan = fixture.plan_with(&target, Some(&repairs)).unwrap();
    assert!(plan.rows.is_empty(), "repair must not migrate state rows");
    assert!(plan.shifts.is_empty(), "repair must not move offsets");
    assert!(plan.deferred.is_empty());
    assert!(plan.repairs > 0);
    let edited_files: BTreeSet<&str> = plan
        .files
        .iter()
        .map(|edit| {
            edit.relative
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap()
        })
        .collect();
    assert_eq!(
        edited_files,
        BTreeSet::from(["rollout-bbb.jsonl.zst", "rollout-bbb_part2.jsonl.zst"])
    );
    for edit in &plan.files {
        assert_eq!(edit.thread, "bbb");
        assert!(edit.repair);
        assert_eq!(
            edit.before, edit.after,
            "repair-only plan must preserve the target header"
        );
    }

    fixture.apply(&target, &plan, Some(&repairs)).unwrap();
    assert_eq!(fixture.rows(), rows_before);
    assert_eq!(fixture.history(), history_before);
    assert_eq!(
        fs::read(&aaa_path).unwrap(),
        aaa_before,
        "unrelated thread stays byte-identical"
    );
    assert_eq!(fs::read(&ccc_path).unwrap(), ccc_before);
    let mut fixed = 0usize;
    for (&name, old) in &modified {
        let new = unpack_file(&fixture.file(name));
        assert_eq!(
            new.len(),
            old.len(),
            "repair must preserve decompressed byte length"
        );
        let (old_header, old_body) = split_header(old);
        let (new_header, new_body) = split_header(&new);
        assert_eq!(new_header, old_header);
        let old_lines: Vec<&[u8]> = old_body.split_inclusive(|&byte| byte == b'\n').collect();
        let new_lines: Vec<&[u8]> = new_body.split_inclusive(|&byte| byte == b'\n').collect();
        assert_eq!(old_lines.len(), new_lines.len());
        for (old_line, new_line) in old_lines.iter().copied().zip(new_lines.iter().copied()) {
            let old_json: Value = serde_json::from_slice(old_line).unwrap();
            let new_json: Value = serde_json::from_slice(new_line).unwrap();
            if is_exact_placeholder(&old_json) {
                let mut expected = old_json.clone();
                expected["payload"]["id"] = Value::Null;
                assert_eq!(new_json, expected, "only payload.id may change");
                assert_eq!(
                    new_line.len(),
                    old_line.len(),
                    "record byte length must be kept"
                );
                fixed += 1;
            } else {
                assert_eq!(
                    new_line, old_line,
                    "non-matching record must stay byte-identical"
                );
            }
        }
    }
    assert_eq!(
        fixed, 3,
        "two exact placeholders in the main segment and one in its sibling"
    );

    let again = fixture.plan_with(&target, Some(&repairs)).unwrap();
    assert!(again.files.is_empty());
    assert!(again.rows.is_empty());
    assert!(again.shifts.is_empty());
    assert_eq!(again.repairs, 0);
    assert_converged(&fixture, &target);
    assert_eq!(
        storage::inspect(fixture.store(), 36_500).unwrap().recovery,
        "none"
    );
}

#[test]
fn subprocess_lock_is_detected_and_stale_plan_is_rejected() {
    let fixture = Fixture::new();
    let target = default_target();
    let work = work_identity();
    let initial = fixture.snapshot();
    let bodies = fixture.bodies();
    let parent_header_len = split_header(&unpack_file(&fixture.file("rollout-bbb.jsonl.zst")))
        .0
        .len() as u64;
    let stale = fixture.plan(&target);
    assert_eq!(stale.files.len(), 4);

    let held = SessionLock::start(&fixture.paths.home, "bbb");
    let busy = fixture.busy();
    assert_eq!(
        busy.iter().map(String::as_str).collect::<Vec<_>>(),
        vec!["bbb"]
    );
    assert!(
        fixture.apply(&target, &stale, None).is_err(),
        "a plan prepared before a new session lock must not be published"
    );
    assert_eq!(fixture.snapshot(), initial);
    assert_eq!(
        storage::inspect(fixture.store(), 0).unwrap().recovery,
        "none"
    );

    let deferred = planner::build(&fixture.paths, &fixture.db, &target, &busy, None).unwrap();
    assert!(deferred.deferred.iter().any(|id| id == "bbb"));
    assert!(deferred.files.iter().all(|edit| edit.thread != "bbb"));
    assert!(deferred.rows.iter().all(|row| row.id != "bbb"));
    assert!(deferred.files.iter().any(|edit| edit.thread == "ccc"));
    assert!(deferred.rows.iter().any(|row| row.id == "ccc"));
    assert!(!deferred.shifts.contains_key("bbb"));
    assert!(!deferred.shifts.contains_key("part2"));
    for edit in deferred.files.iter().filter(|edit| edit.thread == "aaa") {
        assert_eq!(
            payload_of(&edit.after)["history_base"]["end_byte_offset"].as_u64(),
            Some(parent_header_len),
            "a deferred parent must not have its child point past the unchanged header"
        );
    }

    held.release();
    assert!(
        fixture.lock_file("bbb").is_file(),
        "released lock files may remain on disk"
    );
    assert!(
        fixture.busy().is_empty(),
        "probing must not mistake an unlocked file for a writer"
    );
    let fresh = fixture.plan(&target);
    fixture.apply(&target, &fresh, None).unwrap();
    assert_eq!(fixture.bodies(), bodies);
    for id in ["aaa", "bbb", "ccc"] {
        fixture.assert_row(id, id == "bbb", "openai", &work);
    }
    assert_converged(&fixture, &target);
}

#[test]
fn busy_branch_defers_parent_and_leaves_independent_task() {
    let fixture = Fixture::new();
    let target = default_target();
    let _held = SessionLock::start(&fixture.paths.home, "aaa");
    let busy = fixture.busy();
    assert_eq!(
        busy.iter().map(String::as_str).collect::<Vec<_>>(),
        vec!["aaa"]
    );
    let plan = planner::build(&fixture.paths, &fixture.db, &target, &busy, None).unwrap();
    assert!(plan.deferred.iter().any(|id| id == "aaa"));
    assert!(plan.deferred.iter().any(|id| id == "bbb"));
    assert!(plan.files.iter().all(|edit| edit.thread == "ccc"));
    assert_eq!(plan.files.len(), 1);
    assert!(plan.rows.iter().all(|row| row.id == "ccc"));
    assert_eq!(plan.rows.len(), 1);
    assert!(plan.shifts.keys().all(|key| key.as_str() == "ccc"));
    for key in ["aaa", "bbb", "part2"] {
        assert!(!plan.shifts.contains_key(key));
    }
}

#[test]
fn stale_source_target_check_and_sqlite_failure_are_atomic() {
    let fixture = Fixture::new();
    let target = default_target();
    let work = work_identity();
    let initial = fixture.snapshot();
    let bodies = fixture.bodies();

    let plan = fixture.plan(&target);
    let source = fixture.file("rollout-ccc.jsonl");
    let original = fs::read(&source).unwrap();
    let mut appended = original.clone();
    appended.extend_from_slice(&json_line(
        json!({"type": "event_msg", "payload": {"late": true}}),
        "\r\n",
    ));
    fs::write(&source, appended).unwrap();
    let changed = fixture.snapshot();
    assert!(fixture.apply(&target, &plan, None).is_err());
    assert_eq!(
        fixture.snapshot(),
        changed,
        "a stale plan must not overwrite a new message"
    );
    assert_eq!(
        storage::inspect(fixture.store(), 0).unwrap().recovery,
        "none"
    );
    fs::write(&source, original).unwrap();

    let plan = fixture.plan(&target);
    let invoked = AtomicBool::new(false);
    // 模拟提交前发现目标已切换：复核失败时不得留下本次文件或索引改写。
    let reject = || -> Result<()> {
        invoked.store(true, Ordering::SeqCst);
        bail!("synthetic target change");
    };
    assert!(storage::apply(fixture.store(), &target, &plan, None, &reject).is_err());
    assert!(
        invoked.load(Ordering::SeqCst),
        "the target check must be consulted"
    );
    assert_eq!(
        fixture.snapshot(),
        initial,
        "a rejected target must leave no applied edits"
    );
    assert_eq!(
        storage::inspect(fixture.store(), 0).unwrap().recovery,
        "none",
        "a rejected target must not leave a committed change to recover"
    );

    fixture
        .db
        .execute_batch(
            "CREATE TRIGGER reject_update BEFORE UPDATE ON threads
             BEGIN SELECT RAISE(ABORT, 'synthetic database failure'); END;",
        )
        .unwrap();
    assert!(
        fixture.apply(&target, &plan, None).is_err(),
        "database failure must abort publication"
    );
    assert_eq!(
        fixture.snapshot(),
        initial,
        "files and both indexes must roll back together"
    );
    let report = storage::inspect(fixture.store(), 0).unwrap();
    if report.recovery != "none" {
        assert!(
            report.recovery == "before" || report.recovery == "mixed",
            "unexpected recovery classification: {}",
            report.recovery
        );
        assert!(
            !report.token.is_empty(),
            "recovery must require a confirmation token"
        );
        assert!(storage::recover(fixture.store(), "not-the-token").is_err());
        storage::recover(fixture.store(), &report.token).unwrap();
        assert_eq!(fixture.snapshot(), initial);
        assert_eq!(
            storage::inspect(fixture.store(), 0).unwrap().recovery,
            "none"
        );
    }
    fixture
        .db
        .execute_batch("DROP TRIGGER reject_update")
        .unwrap();
    let fresh = fixture.plan(&target);
    fixture.apply(&target, &fresh, None).unwrap();
    assert_eq!(fixture.bodies(), bodies);
    for id in ["aaa", "bbb", "ccc"] {
        fixture.assert_row(id, id == "bbb", "openai", &work);
    }
    assert_converged(&fixture, &target);
}

#[test]
fn backup_inspection_and_cleanup_retain_latest_success() {
    let fixture = Fixture::new();
    let target = default_target();
    let plan = fixture.plan(&target);
    fixture.apply(&target, &plan, None).unwrap();
    let report = storage::inspect(fixture.store(), 36_500).unwrap();
    assert_eq!(report.recovery, "none");
    assert!(report.bytes > 0);
    assert!(report.free > 0);
    assert_eq!(report.expired, 0);
    storage::cleanup(fixture.store(), 0).unwrap();
    let remaining = storage::inspect(fixture.store(), 0).unwrap();
    assert_eq!(remaining.recovery, "none");
    assert!(
        remaining.bytes > 0,
        "cleanup must retain the most recent successful backup"
    );
    assert!(remaining.free > 0);
    assert_converged(&fixture, &target);
}
