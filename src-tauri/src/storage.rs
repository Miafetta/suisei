//! 应用私有备份、前后值恢复与受限清理。会话及已有数据库始终留在数据目录。
#[cfg(test)]
mod tests;

use crate::{planner, FileEdit, Paths, Plan, RowEdit, Target};
use anyhow::{anyhow, bail, ensure, Result};
use fs2::FileExt;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

const FORMAT: &str = "suisei/2";
const LEGACY_FORMAT: &str = "codex-provider-sync/1";
const LOCK_DIR: &str = "thread-writer-locks";
const LOCK_FILE: &str = ".coordination.lock";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    /// 备份目录 ID，仅供 UI 回传定位。
    pub id: String,
    /// 完成时间，Unix 毫秒。
    pub completed: i64,
    pub files: usize,
    pub rows: usize,
    /// 该备份目录下文件的占用总量，与 `BackupInfo.bytes` 同一统计口径。
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct BackupInfo {
    pub bytes: u64,
    pub free: u64,
    pub expired: usize,
    pub(crate) expired_ids: Vec<String>,
    pub(crate) files: usize,
    pub(crate) rows: usize,
    /// 合法且已完成的备份摘要，按完成时间倒序，最多展示最近 100 条。
    pub entries: Vec<BackupEntry>,
    /// 当前目录中所有合法且已完成的备份数量，不受展示上限影响。
    pub completed_count: usize,
    /// none | before | after | mixed | conflict
    pub recovery: String,
    /// 中断状态可确认的恢复令牌；冲突或无需恢复时为空。
    pub token: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Phase {
    Pending,
    Completed,
    RolledBack,
    NotApplied,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct FileChange {
    relative: String,
    before_sha: String,
    after_sha: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum OffsetTable {
    Turns,
    Projection,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct OffsetEdit {
    table: OffsetTable,
    rowid: i64,
    thread_id: String,
    before: [Option<i64>; 2],
    after: [Option<i64>; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    id: String,
    token: String,
    home: String,
    sqlite: String,
    created: i64,
    completed: Option<i64>,
    phase: Phase,
    files: Vec<FileChange>,
    rows: Vec<RowEdit>,
    offsets: Vec<OffsetEdit>,
}

struct Ctx {
    home: PathBuf,
    sqlite: PathBuf,
    root: PathBuf,
    home_s: String,
    sqlite_s: String,
}

struct Staged {
    relative: String,
    dest: PathBuf,
    before_sha: String,
    after_sha: String,
}

struct CoordinationLock {
    _file: File,
}
struct Scan {
    manifests: Vec<(String, Manifest)>,
    untrusted: bool,
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}
fn valid_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn valid_recovery_token(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn recovery_action(state: &str) -> Option<&'static str> {
    match state {
        "before" => Some("mark_not_applied"),
        "after" => Some("mark_completed"),
        "mixed" => Some("rollback_pending"),
        _ => None,
    }
}
fn recovery_auth_token(m: &Manifest, state: &str) -> Option<String> {
    let action = recovery_action(state)?;
    let mut h = Sha256::new();
    h.update(b"suisei/recovery-auth/v2\0");
    h.update(m.format.as_bytes());
    h.update(b"\0");
    h.update(Sha256::digest(serde_json::to_vec(m).ok()?));
    h.update(b"\0");
    h.update(m.id.as_bytes());
    h.update(b"\0");
    h.update(m.token.as_bytes());
    h.update(b"\0");
    h.update(state.as_bytes());
    h.update(b"\0");
    h.update(action.as_bytes());
    Some(hex(&h.finalize()))
}
fn valid_sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn now_ns() -> i64 {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    i64::try_from(ns).unwrap_or(i64::MAX)
}
/// 应用目录由桌面端提供，不参与账号信任判断，也不能来自用户选择的 Codex 路径。
#[derive(Clone, Copy)]
pub struct Store<'a> {
    paths: &'a Paths,
    app_dir: &'a Path,
}

impl<'a> Store<'a> {
    pub fn new(paths: &'a Paths, app_dir: &'a Path) -> Self {
        Self { paths, app_dir }
    }

    fn context(self) -> Result<Ctx> {
        let (home, sqlite) = canonical_dirs(self.paths)?;
        ensure!(self.app_dir.is_absolute(), "path_not_absolute");
        let meta = fs::symlink_metadata(self.app_dir).map_err(|_| anyhow!("backup_unavailable"))?;
        ensure!(
            meta.is_dir() && !crate::redirected(&meta),
            "path_redirected"
        );
        let app = fs::canonicalize(self.app_dir).map_err(|_| anyhow!("backup_unavailable"))?;
        let home_s = home
            .to_str()
            .ok_or_else(|| anyhow!("path_not_absolute"))?
            .to_owned();
        let sqlite_s = sqlite
            .to_str()
            .ok_or_else(|| anyhow!("path_not_absolute"))?
            .to_owned();
        // 按会话目录分组，给 Windows 长文件名留空间。清单仍校验完整的会话和索引路径。
        let scope = Sha256::digest(home_s.as_bytes());
        let root = app.join("backups").join(hex(&scope[..12]));
        Ok(Ctx {
            home,
            sqlite,
            root,
            home_s,
            sqlite_s,
        })
    }
}

fn canonical_dirs(paths: &Paths) -> Result<(PathBuf, PathBuf)> {
    ensure!(
        paths.home.is_absolute() && paths.sqlite.is_absolute(),
        "path_not_absolute"
    );
    let home = fs::canonicalize(&paths.home).map_err(|_| anyhow!("home_unavailable"))?;
    let sqlite = fs::canonicalize(&paths.sqlite).map_err(|_| anyhow!("sqlite_unavailable"))?;
    ensure!(home.is_dir() && sqlite.is_dir(), "path_not_absolute");
    Ok((home, sqlite))
}

use crate::redirected as is_linklike;
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(f) = File::open(dir) {
            let _ = f.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}
fn checked_dir(path: &Path) -> Result<()> {
    let m = fs::symlink_metadata(path).map_err(|_| anyhow!("path_redirected"))?;
    ensure!(m.is_dir() && !is_linklike(&m), "path_redirected");
    ensure!(
        fs::canonicalize(path).map_err(|_| anyhow!("path_redirected"))? == path,
        "path_redirected"
    );
    Ok(())
}
/// 只从真实目录顶层向下走；中间目录与末级文件都必须是普通、非重定向对象。
fn walk_path(base: &Path, rel: &Path) -> Result<PathBuf> {
    let mut cur = base.to_path_buf();
    let parts: Vec<_> = rel.components().collect();
    ensure!(!parts.is_empty(), "path_redirected");
    for (i, c) in parts.iter().enumerate() {
        let Component::Normal(x) = c else {
            bail!("path_redirected");
        };
        cur.push(x);
        let m = fs::symlink_metadata(&cur).map_err(|_| anyhow!("path_redirected"))?;
        if i + 1 == parts.len() {
            ensure!(m.is_file() && !is_linklike(&m), "path_redirected");
        } else {
            ensure!(m.is_dir() && !is_linklike(&m), "path_redirected");
        }
        ensure!(
            fs::canonicalize(&cur).map_err(|_| anyhow!("path_redirected"))? == cur,
            "path_redirected"
        );
    }
    Ok(cur)
}
fn relative_path(s: &str) -> Result<PathBuf> {
    ensure!(
        !s.is_empty() && !s.contains('\\') && !s.contains('\0'),
        "path_redirected"
    );
    let parts: Vec<&str> = s.split('/').collect();
    ensure!(
        parts.len() >= 2 && matches!(parts[0], "sessions" | "archived_sessions"),
        "path_redirected"
    );
    let mut out = PathBuf::new();
    for part in &parts {
        ensure!(
            !part.is_empty()
                && *part != "."
                && *part != ".."
                && !part
                    .chars()
                    .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c)),
            "path_redirected"
        );
        out.push(part);
    }
    let name = parts[parts.len() - 1];
    ensure!(
        name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")),
        "path_redirected"
    );
    Ok(out)
}
fn relative_string(p: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for c in p.components() {
        match c {
            Component::Normal(x) => {
                parts.push(x.to_str().ok_or_else(|| anyhow!("path_redirected"))?)
            }
            _ => bail!("path_redirected"),
        }
    }
    let s = parts.join("/");
    relative_path(&s)?;
    Ok(s)
}
fn target_path(ctx: &Ctx, rel: &str) -> Result<PathBuf> {
    walk_path(&ctx.home, &relative_path(rel)?)
}
fn backup_root(ctx: &Ctx, create: bool) -> Result<Option<PathBuf>> {
    let parent = ctx
        .root
        .parent()
        .ok_or_else(|| anyhow!("backup_unavailable"))?;
    for dir in [parent, &ctx.root] {
        if create {
            match fs::create_dir(dir) {
                Ok(()) => {
                    checked_dir(dir)?;
                    restrict_new_dir(dir)?;
                    sync_dir(dir.parent().unwrap());
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => bail!("backup_unavailable"),
            }
        } else if let Err(e) = fs::symlink_metadata(dir) {
            if e.kind() == io::ErrorKind::NotFound {
                return Ok(None);
            }
            bail!("backup_unavailable");
        }
        checked_dir(dir)?;
    }
    Ok(Some(ctx.root.clone()))
}
fn existing_root(ctx: &Ctx) -> Result<Option<PathBuf>> {
    backup_root(ctx, false)
}
fn get_root(ctx: &Ctx) -> Result<PathBuf> {
    backup_root(ctx, true)?.ok_or_else(|| anyhow!("backup_unavailable"))
}
fn id_dir(ctx: &Ctx, id: &str) -> Result<PathBuf> {
    ensure!(valid_id(id), "backup_invalid");
    let root = existing_root(ctx)?.ok_or_else(|| anyhow!("backup_invalid"))?;
    let dir = root.join(id);
    checked_dir(&dir)?;
    Ok(dir)
}
fn backup_file(ctx: &Ctx, id: &str, rel: &str) -> Result<PathBuf> {
    let dir = id_dir(ctx, id)?;
    walk_path(&dir, &relative_path(rel)?)
}
#[cfg(windows)]
fn restrict_new_dir(dir: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SetFileSecurityW,
            DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
        },
    };
    let name: Vec<_> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut descriptor = null_mut();
    // Protected, inheritable full access for the owner of each newly created object.
    // SAFETY: both UTF-16 strings are NUL-terminated, and LocalFree owns the converted descriptor.
    unsafe {
        let parsed = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            windows_sys::core::w!("D:P(A;OICI;FA;;;OW)"),
            1,
            &mut descriptor,
            null_mut(),
        );
        ensure!(parsed != 0, "backup_unavailable");
        let applied = SetFileSecurityW(
            name.as_ptr(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor,
        );
        LocalFree(descriptor);
        ensure!(applied != 0, "backup_unavailable");
    }
    Ok(())
}

#[cfg(unix)]
fn restrict_new_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        .map_err(|_| anyhow!("backup_unavailable"))
}

fn prepare_app_dir(ctx: &Ctx, id: &str) -> Result<tempfile::TempDir> {
    ensure!(valid_id(id), "backup_invalid");
    let root = get_root(ctx)?;
    let dir = tempfile::Builder::new()
        .prefix(id)
        .rand_bytes(0)
        .tempdir_in(&root)
        .map_err(|_| anyhow!("backup_unavailable"))?;
    checked_dir(dir.path())?;
    restrict_new_dir(dir.path())?;
    sync_dir(&root);
    Ok(dir)
}
fn file_sha(path: &Path) -> Result<String> {
    let mut f = File::open(path).map_err(|_| anyhow!("file_unavailable"))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|_| anyhow!("file_unavailable"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}
fn read_line<R: BufRead>(r: &mut R) -> Result<Vec<u8>> {
    let mut line = Vec::new();
    let n = r
        .read_until(b'\n', &mut line)
        .map_err(|_| anyhow!("file_unavailable"))?;
    ensure!(n > 0 && line.ends_with(b"\n"), "file_invalid");
    Ok(line)
}
fn first_line(path: &Path) -> Result<Vec<u8>> {
    let f = File::open(path).map_err(|_| anyhow!("file_unavailable"))?;
    if path.extension().and_then(|x| x.to_str()) == Some("zst") {
        let d = zstd::stream::read::Decoder::new(f).map_err(|_| anyhow!("file_unavailable"))?;
        read_line(&mut BufReader::new(d))
    } else {
        read_line(&mut BufReader::new(f))
    }
}
fn modified_ns(m: &fs::Metadata) -> Result<u128> {
    m.modified()
        .map_err(|_| anyhow!("file_unavailable"))?
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .map_err(|_| anyhow!("file_invalid"))
}
fn verify_source(ctx: &Ctx, edit: &FileEdit, rel: &str) -> Result<PathBuf> {
    let p = target_path(ctx, rel)?;
    let m = fs::symlink_metadata(&p).map_err(|_| anyhow!("file_changed"))?;
    ensure!(
        m.len() == edit.size && modified_ns(&m)? == edit.modified_ns,
        "file_changed"
    );
    ensure!(first_line(&p)? == edit.before, "file_changed");
    Ok(p)
}
fn validate_plan(plan: &Plan) -> Result<()> {
    let mut rels = HashSet::new();
    for e in &plan.files {
        let rel = relative_string(&e.relative)?;
        ensure!(
            !e.before.is_empty()
                && e.before.ends_with(b"\n")
                && !e.after.is_empty()
                && e.after.ends_with(b"\n"),
            "plan_invalid"
        );
        ensure!(e.before != e.after || e.repair, "plan_invalid");
        ensure!(rels.insert(rel), "plan_invalid");
    }
    let mut ids = HashSet::new();
    for r in &plan.rows {
        ensure!(
            !r.id.is_empty() && r.before != r.after && ids.insert(r.id.as_str()),
            "plan_invalid"
        );
    }
    Ok(())
}
fn validate_manifest(m: &Manifest, ctx: &Ctx, id: &str) -> Result<()> {
    ensure!(
        m.home == ctx.home_s && m.sqlite == ctx.sqlite_s,
        "backup_mismatch"
    );
    validate_fields(m, id)
}
fn validate_fields(m: &Manifest, id: &str) -> Result<()> {
    ensure!(
        matches!(m.format.as_str(), FORMAT | LEGACY_FORMAT)
            && m.id == id
            && valid_id(id)
            && valid_id(&m.token),
        "backup_invalid"
    );
    ensure!(
        Path::new(&m.home).is_absolute() && Path::new(&m.sqlite).is_absolute(),
        "backup_invalid"
    );
    ensure!(m.created >= 0, "backup_invalid");
    match m.phase {
        Phase::Pending => ensure!(m.completed.is_none(), "backup_invalid"),
        _ => ensure!(
            m.completed.is_some_and(|t| t >= m.created),
            "backup_invalid"
        ),
    }
    ensure!(
        !m.files.is_empty() || !m.rows.is_empty() || !m.offsets.is_empty(),
        "backup_invalid"
    );
    let mut files = HashSet::new();
    for f in &m.files {
        relative_path(&f.relative)?;
        ensure!(files.insert(f.relative.as_str()), "backup_invalid");
        ensure!(
            valid_sha(&f.before_sha) && valid_sha(&f.after_sha) && f.before_sha != f.after_sha,
            "backup_invalid"
        );
    }
    let mut ids = HashSet::new();
    for r in &m.rows {
        ensure!(
            !r.id.is_empty() && r.before != r.after && ids.insert(r.id.as_str()),
            "backup_invalid"
        );
    }
    let mut offsets = HashSet::new();
    for o in &m.offsets {
        ensure!(
            !o.thread_id.is_empty() && o.before != o.after,
            "backup_invalid"
        );
        let tag = if o.table == OffsetTable::Turns { 0 } else { 1 };
        ensure!(offsets.insert((tag, o.rowid)), "backup_invalid");
        for (b, a) in [(o.before[0], o.after[0]), (o.before[1], o.after[1])] {
            match (b, a) {
                (Some(b), Some(a)) => ensure!(
                    b >= 0 && a >= 0 && (b == a || (b > 0 && a >= 0)),
                    "backup_invalid"
                ),
                (None, None) => {}
                _ => bail!("backup_invalid"),
            }
        }
    }
    Ok(())
}
fn save_manifest(ctx: &Ctx, m: &Manifest) -> Result<()> {
    validate_manifest(m, ctx, &m.id)?;
    let dir = id_dir(ctx, &m.id)?;
    let raw = serde_json::to_vec(m).map_err(|_| anyhow!("backup_invalid"))?;
    let tmp = dir.join(format!(".manifest-{}.tmp", new_id()));
    let write_res = (|| -> Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|_| anyhow!("backup_unavailable"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|_| anyhow!("backup_unavailable"))?;
        }
        f.write_all(&raw)
            .and_then(|_| f.sync_all())
            .map_err(|_| anyhow!("backup_unavailable"))?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(anyhow!("backup_unavailable"));
    }
    if fs::rename(&tmp, dir.join("manifest.json")).is_err() {
        let _ = fs::remove_file(&tmp);
        bail!("backup_unavailable");
    }
    sync_dir(&dir);
    Ok(())
}
fn load_manifest(ctx: &Ctx, id: &str) -> Result<Manifest> {
    let dir = id_dir(ctx, id)?;
    let m = read_manifest(&dir)?;
    validate_manifest(&m, ctx, id)?;
    Ok(m)
}
fn read_manifest(dir: &Path) -> Result<Manifest> {
    let p = dir.join("manifest.json");
    let meta = fs::symlink_metadata(&p).map_err(|_| anyhow!("backup_invalid"))?;
    ensure!(meta.is_file() && !is_linklike(&meta), "backup_invalid");
    let raw = fs::read(&p).map_err(|_| anyhow!("backup_unavailable"))?;
    serde_json::from_slice(&raw).map_err(|_| anyhow!("backup_invalid"))
}

/// Check every local backup group before replacing v1 settings. Never follow
/// a home or database path supplied by a manifest during this offline check.
pub(crate) fn preflight_upgrade(app: &Path) -> Result<()> {
    let backups = fs::canonicalize(app)?.join("backups");
    match fs::symlink_metadata(&backups) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => bail!("backup_unavailable"),
        Ok(_) => checked_dir(&backups)?,
    }
    for item in fs::read_dir(backups)? {
        let group = item?.path();
        if group.file_name().is_some_and(|n| n == ".DS_Store")
            && fs::symlink_metadata(&group)?.is_file()
        {
            continue;
        }
        checked_dir(&group)?;
        let key = group
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| anyhow!("backup_invalid"))?;
        ensure!(
            key.len() == 24 && key.bytes().all(|b| b.is_ascii_hexdigit()),
            "backup_invalid"
        );
        let found = scan_group(&group, |id| {
            let dir = group.join(id);
            let m = read_manifest(&dir)?;
            validate_fields(&m, id)?;
            ensure!(
                hex(&Sha256::digest(m.home.as_bytes())[..12]) == key,
                "backup_mismatch"
            );
            for file in &m.files {
                let path = walk_path(&dir, &relative_path(&file.relative)?)?;
                ensure!(file_sha(&path)? == file.before_sha, "backup_corrupt");
            }
            Ok(m)
        })?;
        ensure!(!found.untrusted, "backup_invalid");
    }
    Ok(())
}
fn scan(ctx: &Ctx) -> Result<Scan> {
    // 旧版可能留下待恢复的写入。迁移前不允许把空的新目录当作可继续同步。
    let old = ctx.home.join("provider-sync-backups");
    match fs::symlink_metadata(&old) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => bail!("backup_unavailable"),
        Ok(_) => {
            checked_dir(&old)?;
            ensure!(
                fs::read_dir(old)
                    .map_err(|_| anyhow!("backup_unavailable"))?
                    .next()
                    .is_none(),
                "backup_migration_required"
            );
        }
    }
    let Some(root) = existing_root(ctx)? else {
        return Ok(Scan {
            manifests: Vec::new(),
            untrusted: false,
        });
    };
    scan_group(&root, |id| load_manifest(ctx, id))
}
fn scan_group(root: &Path, load: impl Fn(&str) -> Result<Manifest>) -> Result<Scan> {
    let mut out = Vec::new();
    let mut untrusted = false;
    let entries = fs::read_dir(root).map_err(|_| anyhow!("backup_unavailable"))?;
    for entry in entries {
        let entry = entry.map_err(|_| anyhow!("backup_unavailable"))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !valid_id(name) {
            continue;
        }
        let dir = root.join(name);
        let Ok(md) = fs::symlink_metadata(&dir) else {
            untrusted = true;
            continue;
        };
        if !md.is_dir()
            || is_linklike(&md)
            || fs::canonicalize(&dir).ok().as_deref() != Some(dir.as_path())
        {
            untrusted = true;
            continue;
        }
        let mp = dir.join("manifest.json");
        let mm = match fs::symlink_metadata(&mp) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // Only a provably empty staging directory can be ignored. An orphan
                // may be the last evidence of an interrupted write or a partial copy.
                if fs::read_dir(&dir)
                    .map_err(|_| anyhow!("backup_unavailable"))?
                    .next()
                    .is_some()
                {
                    untrusted = true;
                }
                continue;
            }
            Err(_) => {
                untrusted = true;
                continue;
            }
        };
        if !mm.is_file() || is_linklike(&mm) {
            untrusted = true;
            continue;
        }
        let Ok(man) = load(name) else {
            untrusted = true;
            continue;
        };
        out.push((name.to_owned(), man));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Scan {
        manifests: out,
        untrusted,
    })
}
fn verify_backups(ctx: &Ctx, id: &str, m: &Manifest) -> Result<()> {
    for f in &m.files {
        let p = backup_file(ctx, id, &f.relative)?;
        ensure!(file_sha(&p)? == f.before_sha, "backup_corrupt");
    }
    Ok(())
}
fn slash_path(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(x) => {
                parts.push(x.to_str().ok_or_else(|| anyhow!("backup_invalid"))?)
            }
            _ => bail!("backup_invalid"),
        }
    }
    Ok(parts.join("/"))
}
/// 成功目录必须只包含清单与该次备份的原文件，删除前也用它阻断未知文件与重定向。
fn backup_layout(ctx: &Ctx, id: &str, m: &Manifest) -> Result<()> {
    let dir = id_dir(ctx, id)?;
    let mut expected = BTreeSet::new();
    expected.insert("manifest.json".to_owned());
    for f in &m.files {
        expected.insert(slash_path(&relative_path(&f.relative)?)?);
    }
    let mut actual = BTreeSet::new();
    for e in WalkDir::new(&dir).follow_links(false).min_depth(1) {
        let e = e.map_err(|_| anyhow!("backup_unexpected"))?;
        let md = fs::symlink_metadata(e.path()).map_err(|_| anyhow!("backup_unexpected"))?;
        ensure!(!is_linklike(&md), "path_redirected");
        if md.is_dir() {
            continue;
        }
        ensure!(md.is_file(), "backup_unexpected");
        let rel = e
            .path()
            .strip_prefix(&dir)
            .map_err(|_| anyhow!("backup_unexpected"))?;
        actual.insert(slash_path(rel)?);
    }
    ensure!(actual == expected, "backup_unexpected");
    Ok(())
}
fn lock_coordination(ctx: &Ctx) -> Result<CoordinationLock> {
    let dir = ctx.home.join(LOCK_DIR);
    let md = fs::symlink_metadata(&dir).map_err(|_| anyhow!("lock_unavailable"))?;
    ensure!(md.is_dir() && !is_linklike(&md), "lock_unavailable");
    ensure!(
        fs::canonicalize(&dir).map_err(|_| anyhow!("lock_unavailable"))? == dir,
        "lock_unavailable"
    );
    let path = dir.join(LOCK_FILE);
    if let Ok(m) = fs::symlink_metadata(&path) {
        ensure!(m.is_file() && !is_linklike(&m), "path_redirected");
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|_| anyhow!("lock_unavailable"))?;
    let md = fs::symlink_metadata(&path).map_err(|_| anyhow!("lock_unavailable"))?;
    ensure!(md.is_file() && !is_linklike(&md), "path_redirected");
    file.try_lock_exclusive()
        .map_err(|_| anyhow!("sync_busy"))?;
    Ok(CoordinationLock { _file: file })
}
fn db_file(sqlite: &Path, name: &str) -> Result<PathBuf> {
    let p = sqlite.join(name);
    let md = fs::symlink_metadata(&p).map_err(|_| anyhow!("index_unavailable"))?;
    ensure!(md.is_file() && !is_linklike(&md), "path_redirected");
    ensure!(
        fs::canonicalize(&p).map_err(|_| anyhow!("index_unavailable"))? == p,
        "path_redirected"
    );
    Ok(p)
}
fn file_url(p: &Path) -> Result<url::Url> {
    // Windows 的 canonicalize 带 \\?\ 前缀；转成 file URL 前还原为普通绝对路径。
    #[cfg(windows)]
    let plain: PathBuf;
    #[cfg(windows)]
    let p = {
        let s = p.as_os_str().to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            plain = PathBuf::from(format!(r"\\{rest}"));
        } else if let Some(rest) = s.strip_prefix(r"\\?\") {
            plain = PathBuf::from(rest);
        } else {
            plain = p.to_path_buf();
        }
        plain.as_path()
    };
    url::Url::from_file_path(p).map_err(|_| anyhow!("path_redirected"))
}
fn attach_history(conn: &Connection, sqlite: &Path, rw: bool) -> Result<()> {
    let p = db_file(sqlite, "thread_history_1.sqlite")?;
    let mut url = file_url(&p)?;
    url.set_query(Some(if rw { "mode=rw" } else { "mode=ro" }));
    conn.execute("ATTACH DATABASE ?1 AS hist", [url.as_str()])
        .map(|_| ())
        .map_err(|_| anyhow!("index_unavailable"))
}
fn open_db(sqlite: &Path, rw: bool, history: bool) -> Result<Connection> {
    let p = db_file(sqlite, "state_5.sqlite")?;
    // 主库同样按 URI 打开，使 ATTACH 中的 file: URL 可被解析；flags 不含 CREATE。
    let uri = file_url(&p)?;
    let kind = if rw {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let flags = OpenFlags::SQLITE_OPEN_URI | kind;
    let conn = Connection::open_with_flags(uri.as_str(), flags)
        .map_err(|_| anyhow!("index_unavailable"))?;
    conn.busy_timeout(Duration::from_millis(250))
        .map_err(|_| anyhow!("index_unavailable"))?;
    if history {
        attach_history(&conn, sqlite, rw)?;
    }
    Ok(conn)
}
pub(crate) fn open_readonly(paths: &Paths) -> Result<Connection> {
    open_db(&canonical_dirs(paths)?.1, false, false)
}

pub(crate) fn preview_offsets(paths: &Paths, db: &Connection, plan: &mut Plan) -> Result<()> {
    if !plan.shifts.is_empty() {
        attach_history(db, &canonical_dirs(paths)?.1, false)?;
        plan.offsets = Some(build_offsets(db, &plan.shifts)?);
    }
    Ok(())
}

fn checkpoint(conn: &Connection) -> Result<()> {
    conn.execute_batch("ROLLBACK")
        .map_err(|_| anyhow!("rollback_failed"))?;
    ensure!(conn.is_autocommit(), "rollback_failed");
    Ok(())
}
fn read_row(conn: &Connection, id: &str) -> Result<Option<[Option<String>; 3]>> {
    let mut st = conn
        .prepare(
            "SELECT model_provider, creator_user_id, creator_account_id FROM threads WHERE id = ?",
        )
        .map_err(|_| anyhow!("index_unavailable"))?;
    st.query_row(params![id], |r| {
        Ok([
            r.get::<_, Option<String>>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ])
    })
    .optional()
    .map_err(|_| anyhow!("index_unavailable"))
}
fn update_row(
    conn: &Connection,
    id: &str,
    set: &[Option<String>; 3],
    guard: &[Option<String>; 3],
) -> Result<()> {
    let n = if set[1..] == guard[1..] {
        conn.execute(
            "UPDATE threads SET model_provider = ? WHERE id = ? AND model_provider IS ? \
             AND creator_user_id IS ? AND creator_account_id IS ?",
            params![&set[0], id, &guard[0], &guard[1], &guard[2]],
        )
    } else {
        conn.execute(
            "UPDATE threads SET model_provider = ?, creator_user_id = ?, creator_account_id = ? \
             WHERE id = ? AND model_provider IS ? AND creator_user_id IS ? AND creator_account_id IS ?",
            params![&set[0], &set[1], &set[2], id, &guard[0], &guard[1], &guard[2]],
        )
    }
        .map_err(|_| anyhow!("index_write_failed"))?;
    ensure!(n == 1, "index_conflict");
    Ok(())
}
fn apply_rows(conn: &Connection, rows: &[RowEdit], mut row_done: impl FnMut(&str)) -> Result<()> {
    for r in rows {
        ensure!(
            read_row(conn, &r.id)?.as_ref() == Some(&r.before),
            "plan_stale"
        );
        update_row(conn, &r.id, &r.after, &r.before)?;
        ensure!(
            read_row(conn, &r.id)?.as_ref() == Some(&r.after),
            "index_verify_failed"
        );
        row_done(&r.id);
    }
    Ok(())
}
fn revert_rows(conn: &Connection, rows: &[RowEdit]) -> Result<()> {
    for r in rows {
        let cur = read_row(conn, &r.id)?.ok_or_else(|| anyhow!("recovery_conflict"))?;
        if cur == r.before {
            continue;
        }
        ensure!(cur == r.after, "recovery_conflict");
        update_row(conn, &r.id, &r.before, &r.after).map_err(|_| anyhow!("recovery_conflict"))?;
        ensure!(
            read_row(conn, &r.id)?.as_ref() == Some(&r.before),
            "recovery_conflict"
        );
    }
    Ok(())
}
fn read_offset(conn: &Connection, o: &OffsetEdit) -> Result<Option<(String, [Option<i64>; 2])>> {
    let sql = match o.table {
        OffsetTable::Turns => "SELECT thread_id, rollout_byte_offset, rollout_end_byte_offset FROM hist.thread_turns WHERE rowid = ?",
        OffsetTable::Projection => "SELECT thread_id, next_rollout_byte_offset, items_revision_byte_offset FROM hist.thread_history_projection_state WHERE rowid = ?",
    };
    let mut st = conn
        .prepare(sql)
        .map_err(|_| anyhow!("index_unavailable"))?;
    st.query_row(params![o.rowid], |r| {
        Ok((
            r.get::<_, String>(0)?,
            [r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?],
        ))
    })
    .optional()
    .map_err(|_| anyhow!("index_unavailable"))
}
fn update_offset(
    conn: &Connection,
    o: &OffsetEdit,
    set: &[Option<i64>; 2],
    guard: &[Option<i64>; 2],
) -> Result<()> {
    let n = match o.table {
        OffsetTable::Turns => conn.execute(
            "UPDATE hist.thread_turns SET rollout_byte_offset = ?, rollout_end_byte_offset = ? \
             WHERE rowid = ? AND thread_id = ? AND rollout_byte_offset IS ? AND rollout_end_byte_offset IS ?",
            params![&set[0], &set[1], o.rowid, &o.thread_id, &guard[0], &guard[1]],
        ),
        OffsetTable::Projection => conn.execute(
            "UPDATE hist.thread_history_projection_state SET next_rollout_byte_offset = ?, items_revision_byte_offset = ? \
             WHERE rowid = ? AND thread_id = ? AND next_rollout_byte_offset IS ? AND items_revision_byte_offset IS ?",
            params![&set[0], &set[1], o.rowid, &o.thread_id, &guard[0], &guard[1]],
        ),
    }.map_err(|_| anyhow!("index_write_failed"))?;
    ensure!(n == 1, "index_conflict");
    Ok(())
}
fn apply_offsets(conn: &Connection, offsets: &[OffsetEdit]) -> Result<()> {
    for o in offsets {
        let cur = read_offset(conn, o)?.ok_or_else(|| anyhow!("plan_stale"))?;
        ensure!(cur.0 == o.thread_id && cur.1 == o.before, "plan_stale");
        update_offset(conn, o, &o.after, &o.before)?;
        ensure!(
            read_offset(conn, o)?.is_some_and(|v| v.0 == o.thread_id && v.1 == o.after),
            "index_verify_failed"
        );
    }
    Ok(())
}
fn revert_offsets(conn: &Connection, offsets: &[OffsetEdit]) -> Result<()> {
    for o in offsets {
        let cur = read_offset(conn, o)?.ok_or_else(|| anyhow!("recovery_conflict"))?;
        ensure!(cur.0 == o.thread_id, "recovery_conflict");
        if cur.1 == o.before {
            continue;
        }
        ensure!(cur.1 == o.after, "recovery_conflict");
        update_offset(conn, o, &o.before, &o.after).map_err(|_| anyhow!("recovery_conflict"))?;
        ensure!(
            read_offset(conn, o)?.is_some_and(|v| v.0 == o.thread_id && v.1 == o.before),
            "recovery_conflict"
        );
    }
    Ok(())
}
fn shift(v: Option<i64>, delta: i64) -> Result<Option<i64>> {
    match v {
        Some(x) if x > 0 => {
            let y = x
                .checked_add(delta)
                .ok_or_else(|| anyhow!("plan_invalid"))?;
            ensure!(y >= 0, "plan_invalid");
            Ok(Some(y))
        }
        other => Ok(other),
    }
}
fn build_offsets(conn: &Connection, shifts: &BTreeMap<String, i64>) -> Result<Vec<OffsetEdit>> {
    let mut out = Vec::new();
    for (key, delta) in shifts {
        if *delta == 0 {
            continue;
        }
        {
            let mut st = conn.prepare("SELECT rowid, thread_id, rollout_byte_offset, rollout_end_byte_offset FROM hist.thread_turns WHERE thread_id = ?")
                .map_err(|_| anyhow!("index_unavailable"))?;
            let rows = st
                .query_map(params![key], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                })
                .map_err(|_| anyhow!("index_unavailable"))?;
            for row in rows {
                let (rowid, tid, a, b) = row.map_err(|_| anyhow!("index_unavailable"))?;
                let before = [a, b];
                let after = [shift(a, *delta)?, shift(b, *delta)?];
                if before != after {
                    out.push(OffsetEdit {
                        table: OffsetTable::Turns,
                        rowid,
                        thread_id: tid,
                        before,
                        after,
                    });
                }
            }
        }
        {
            let mut st = conn.prepare("SELECT rowid, thread_id, next_rollout_byte_offset, items_revision_byte_offset FROM hist.thread_history_projection_state WHERE thread_id = ?")
                .map_err(|_| anyhow!("index_unavailable"))?;
            let rows = st
                .query_map(params![key], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                })
                .map_err(|_| anyhow!("index_unavailable"))?;
            for row in rows {
                let (rowid, tid, a, b) = row.map_err(|_| anyhow!("index_unavailable"))?;
                let before = [a, b];
                let after = [shift(a, *delta)?, shift(b, *delta)?];
                if before != after {
                    out.push(OffsetEdit {
                        table: OffsetTable::Projection,
                        rowid,
                        thread_id: tid,
                        before,
                        after,
                    });
                }
            }
        }
    }
    Ok(out)
}
fn verify_files(ctx: &Ctx, m: &Manifest, after: bool) -> Result<()> {
    for f in &m.files {
        let p = target_path(ctx, &f.relative)?;
        let want = if after { &f.after_sha } else { &f.before_sha };
        ensure!(&file_sha(&p)? == want, "verification_failed");
    }
    Ok(())
}
fn verify_db(conn: &Connection, m: &Manifest, after: bool) -> Result<()> {
    for r in &m.rows {
        let want = if after { &r.after } else { &r.before };
        ensure!(
            read_row(conn, &r.id)?.as_ref() == Some(want),
            "verification_failed"
        );
    }
    for o in &m.offsets {
        let want = if after { &o.after } else { &o.before };
        let cur = read_offset(conn, o)?.ok_or_else(|| anyhow!("verification_failed"))?;
        ensure!(
            cur.0 == o.thread_id && cur.1 == *want,
            "verification_failed"
        );
    }
    Ok(())
}
fn verify_snapshot(ctx: &Ctx, conn: Option<&Connection>, m: &Manifest, after: bool) -> Result<()> {
    verify_files(ctx, m, after)?;
    if !m.rows.is_empty() || !m.offsets.is_empty() {
        let c = conn.ok_or_else(|| anyhow!("index_unavailable"))?;
        verify_db(c, m, after)?;
    }
    Ok(())
}
/// 每个对象必须精确在前值或后值；否则仅报告冲突，不写入任何目标。
fn classify(ctx: &Ctx, m: &Manifest) -> Result<&'static str> {
    let conn = if m.rows.is_empty() && m.offsets.is_empty() {
        None
    } else {
        Some(open_db(&ctx.sqlite, false, !m.offsets.is_empty())?)
    };
    classify_snapshot(ctx, m, conn.as_ref())
}
fn classify_snapshot(ctx: &Ctx, m: &Manifest, conn: Option<&Connection>) -> Result<&'static str> {
    verify_backups(ctx, &m.id, m)?;
    let (mut before, mut after) = (false, false);
    for f in &m.files {
        let p = target_path(ctx, &f.relative)?;
        let d = file_sha(&p)?;
        if d == f.before_sha {
            before = true;
        } else if d == f.after_sha {
            after = true;
        } else {
            bail!("recovery_conflict");
        }
    }
    if let Some(c) = conn {
        for r in &m.rows {
            let cur = read_row(c, &r.id)?.ok_or_else(|| anyhow!("recovery_conflict"))?;
            if cur == r.before {
                before = true;
            } else if cur == r.after {
                after = true;
            } else {
                bail!("recovery_conflict");
            }
        }
        for o in &m.offsets {
            let cur = read_offset(c, o)?.ok_or_else(|| anyhow!("recovery_conflict"))?;
            ensure!(cur.0 == o.thread_id, "recovery_conflict");
            if cur.1 == o.before {
                before = true;
            } else if cur.1 == o.after {
                after = true;
            } else {
                bail!("recovery_conflict");
            }
        }
    }
    Ok(if before && after {
        "mixed"
    } else if before {
        "before"
    } else if after {
        "after"
    } else {
        "conflict"
    })
}
fn copy_new_file(source: &Path, dest: &Path) -> Result<()> {
    let mut src = File::open(source).map_err(|_| anyhow!("backup_unavailable"))?;
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|_| anyhow!("target_write_failed"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let md = fs::symlink_metadata(source).map_err(|_| anyhow!("backup_unavailable"))?;
        out.set_permissions(fs::Permissions::from_mode(md.permissions().mode() & 0o777))
            .map_err(|_| anyhow!("target_write_failed"))?;
    }
    io::copy(&mut src, &mut out).map_err(|_| anyhow!("target_write_failed"))?;
    out.sync_all().map_err(|_| anyhow!("target_write_failed"))?;
    Ok(())
}
fn restore_file(backup: &Path, target: &Path, change: &FileChange) -> Result<()> {
    let parent = target.parent().ok_or_else(|| anyhow!("path_redirected"))?;
    let tmp = parent.join(format!(".suisei-restore-{}.tmp", new_id()));
    let res = (|| -> Result<()> {
        copy_new_file(backup, &tmp)?;
        ensure!(file_sha(&tmp)? == change.before_sha, "backup_corrupt");
        ensure!(file_sha(target)? == change.after_sha, "recovery_conflict");
        fs::rename(&tmp, target).map_err(|_| anyhow!("target_write_failed"))?;
        sync_dir(parent);
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}
/// 假设已持有协调锁。将精确匹配后值的文件与索引回退到前值，不覆盖未知差异。
fn rollback_pending_locked(ctx: &Ctx, m: &Manifest, authorization: Option<&str>) -> Result<bool> {
    let need_db = !m.rows.is_empty() || !m.offsets.is_empty();
    let conn = if need_db {
        Some(open_db(&ctx.sqlite, true, !m.offsets.is_empty())?)
    } else {
        None
    };
    if let Some(c) = conn.as_ref() {
        c.execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| anyhow!("index_busy"))?;
    }
    // Re-read under the write transaction, after the final busy probe. Only
    // compensation for a failed local commit may roll back an all-after state.
    if authorization.is_some() {
        ensure!(pending_manifest(ctx)? == *m, "recovery_changed");
    }
    let state = classify_snapshot(ctx, m, conn.as_ref())?;
    if let Some(token) = authorization {
        ensure!(
            state == "mixed" && recovery_auth_token(m, state).as_deref() == Some(token),
            "recovery_changed"
        );
    }
    if state == "before" {
        return Ok(false);
    }
    ensure!(state != "conflict", "recovery_conflict");
    let result = (|| -> Result<()> {
        if let Some(c) = conn.as_ref() {
            revert_rows(c, &m.rows)?;
            revert_offsets(c, &m.offsets)?;
        }
        for f in &m.files {
            let p = target_path(ctx, &f.relative)?;
            let d = file_sha(&p)?;
            if d == f.before_sha {
                continue;
            }
            ensure!(d == f.after_sha, "recovery_conflict");
            let b = backup_file(ctx, &m.id, &f.relative)?;
            ensure!(file_sha(&b)? == f.before_sha, "backup_corrupt");
            restore_file(&b, &p, f)?;
            ensure!(file_sha(&p)? == f.before_sha, "recovery_conflict");
        }
        verify_snapshot(ctx, conn.as_ref(), m, false)?;
        verify_backups(ctx, &m.id, m)?;
        Ok(())
    })();
    if let Err(e) = result {
        if let Some(c) = conn.as_ref() {
            let _ = c.execute_batch("ROLLBACK");
        }
        return Err(e);
    }
    if let Some(c) = conn.as_ref() {
        c.execute_batch("COMMIT")
            .map_err(|_| anyhow!("commit_uncertain"))?;
    }
    verify_snapshot(ctx, conn.as_ref(), m, false)?;
    Ok(true)
}
/// 锁外暂存；进入协调锁后重新核对会话锁、计划和目标，再持久化原文件副本与清单。
pub fn apply(
    store: Store<'_>,
    target: &Target,
    plan: &Plan,
    repair: Option<&BTreeSet<String>>,
    check: &dyn Fn() -> Result<()>,
) -> Result<()> {
    apply_with_progress(store, target, plan, repair, check, &|_, _| {})
}

/// 按实际可写会话上报中间进度；0 与最终总数由调用方在事务前后另行上报。
pub(crate) fn apply_with_progress(
    store: Store<'_>,
    target: &Target,
    plan: &Plan,
    repair: Option<&BTreeSet<String>>,
    check: &dyn Fn() -> Result<()>,
    progress: &dyn Fn(usize, usize),
) -> Result<()> {
    apply_with(store, target, plan, repair, check, progress, planner::build)
}

fn apply_with<D>(
    store: Store<'_>,
    target: &Target,
    plan: &Plan,
    repair: Option<&BTreeSet<String>>,
    check: &dyn Fn() -> Result<()>,
    progress: &dyn Fn(usize, usize),
    build_fn: D,
) -> Result<()>
where
    D: Fn(
        &Paths,
        &Connection,
        &Target,
        &BTreeSet<String>,
        Option<&BTreeSet<String>>,
    ) -> Result<Plan>,
{
    if plan.files.is_empty() && plan.rows.is_empty() && plan.shifts.is_empty() {
        return Ok(());
    }
    validate_plan(plan)?;
    let paths = store.paths;
    let ctx = store.context()?;
    check()?;
    let pre = scan(&ctx)?;
    ensure!(
        !pre.untrusted && pre.manifests.iter().all(|(_, m)| m.phase != Phase::Pending),
        "recovery_required"
    );
    let staging_size = plan
        .files
        .iter()
        .fold(0u64, |n, edit| n.saturating_add(edit.size));
    let free = |path: &Path| fs2::available_space(path).map_err(|_| anyhow!("storage_unavailable"));
    // Leave headroom for the manifest, SQLite journals and a recovery attempt.
    const RESERVE: u64 = 16 * 1024 * 1024;
    ensure!(
        free(&ctx.home)? >= staging_size.saturating_add(RESERVE) && free(&ctx.sqlite)? >= RESERVE,
        "disk_space_low"
    );
    let mut staged = Vec::new();
    let mut last_file = BTreeMap::new();
    let _stage_guard = if plan.files.is_empty() {
        None
    } else {
        // 最终替换使用原子重命名，暂存必须和会话同盘。
        let td = tempfile::Builder::new()
            .prefix(".suisei-stage-")
            .tempdir_in(&ctx.home)
            .map_err(|_| anyhow!("backup_unavailable"))?;
        restrict_new_dir(td.path())?;
        for (i, edit) in plan.files.iter().enumerate() {
            // A session's segments can be interleaved with other sessions in the plan.
            if repair.is_none_or(|ids| ids.contains(&edit.thread)) {
                last_file.insert(edit.thread.as_str(), i);
            }
            let rel = relative_string(&edit.relative)?;
            let source = verify_source(&ctx, edit, &rel)?;
            let before_sha = file_sha(&source)?;
            let dest = td.path().join(relative_path(&rel)?);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|_| anyhow!("backup_unavailable"))?;
            }
            planner::stage(&source, &dest, edit).map_err(|_| anyhow!("stage_failed"))?;
            let md = fs::symlink_metadata(&dest).map_err(|_| anyhow!("stage_failed"))?;
            ensure!(md.is_file() && !is_linklike(&md), "stage_failed");
            ensure!(first_line(&dest)? == edit.after, "stage_failed");
            let after_sha = file_sha(&dest)?;
            ensure!(after_sha != before_sha, "stage_invalid");
            staged.push(Staged {
                relative: rel,
                dest,
                before_sha,
                after_sha,
            });
        }
        Some(td)
    };
    ensure!(
        free(&ctx.home)? >= RESERVE && free(store.app_dir)? >= staging_size.saturating_add(RESERVE),
        "disk_space_low"
    );
    let _lock = lock_coordination(&ctx)?;
    check()?;
    let again = scan(&ctx)?;
    ensure!(
        !again.untrusted
            && again
                .manifests
                .iter()
                .all(|(_, m)| m.phase != Phase::Pending),
        "recovery_required"
    );
    let actual_busy = planner::busy(paths).map_err(|_| anyhow!("sessions_unavailable"))?;
    let conn = open_db(&ctx.sqlite, true, !plan.shifts.is_empty())?;
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| anyhow!("index_busy"))?;
    let mut rebuilt = match build_fn(paths, &conn, target, &actual_busy, repair) {
        Ok(p) => p,
        Err(_) => {
            let _ = checkpoint(&conn);
            bail!("plan_failed");
        }
    };
    let offsets = match build_offsets(&conn, &plan.shifts) {
        Ok(v) => v,
        Err(e) => {
            let _ = checkpoint(&conn);
            return Err(e);
        }
    };
    if plan.offsets.is_some() {
        rebuilt.offsets = Some(offsets.clone());
    }
    if rebuilt != *plan {
        let _ = checkpoint(&conn);
        bail!("plan_stale");
    }
    if plan.files.is_empty() && plan.rows.is_empty() && offsets.is_empty() {
        let _ = checkpoint(&conn);
        return Ok(());
    }
    let id = new_id();
    let prepared = (|| -> Result<(Manifest, tempfile::TempDir)> {
        let dir = prepare_app_dir(&ctx, &id)?;
        ensure!(
            free(dir.path())? >= staging_size.saturating_add(RESERVE),
            "disk_space_low"
        );
        let mut changes = Vec::with_capacity(plan.files.len());
        for (i, edit) in plan.files.iter().enumerate() {
            let st = &staged[i];
            let source = verify_source(&ctx, edit, &st.relative)?;
            let md = fs::symlink_metadata(&st.dest).map_err(|_| anyhow!("stage_failed"))?;
            ensure!(md.is_file() && !is_linklike(&md), "stage_failed");
            ensure!(
                first_line(&st.dest)? == edit.after && file_sha(&st.dest)? == st.after_sha,
                "stage_failed"
            );
            let before_sha = file_sha(&source)?;
            ensure!(before_sha == st.before_sha, "file_changed");
            let bp = id_dir(&ctx, &id)?.join(relative_path(&st.relative)?);
            if let Some(parent) = bp.parent() {
                fs::create_dir_all(parent).map_err(|_| anyhow!("backup_unavailable"))?;
                checked_dir(parent)?;
            }
            copy_new_file(&source, &bp).map_err(|_| anyhow!("backup_unavailable"))?;
            let bp = backup_file(&ctx, &id, &st.relative)?;
            ensure!(file_sha(&bp)? == before_sha, "file_changed");
            if let Some(parent) = bp.parent() {
                sync_dir(parent);
            }
            changes.push(FileChange {
                relative: st.relative.clone(),
                before_sha,
                after_sha: st.after_sha.clone(),
            });
        }
        ensure!(free(dir.path())? >= RESERVE, "disk_space_low");
        // 跨盘复制期间可能有新的会话开始写入，先复查再替换任何文件。
        let busy = planner::busy(paths).map_err(|_| anyhow!("sessions_unavailable"))?;
        ensure!(busy.is_subset(&actual_busy), "plan_stale");
        Ok((
            Manifest {
                format: FORMAT.to_owned(),
                id: id.clone(),
                token: new_id(),
                home: ctx.home_s.clone(),
                sqlite: ctx.sqlite_s.clone(),
                created: now_ns(),
                completed: None,
                phase: Phase::Pending,
                files: changes,
                rows: plan.rows.clone(),
                offsets,
            },
            dir,
        ))
    })();
    let (mut manifest, dir) = match prepared {
        Ok(m) => m,
        Err(e) => {
            let _ = checkpoint(&conn);
            return Err(e);
        }
    };
    if save_manifest(&ctx, &manifest).is_err() {
        let _ = checkpoint(&conn);
        bail!("backup_unavailable");
    }
    // 从此刻起清单可能被恢复流程使用，绝不能随临时目录自动删除。
    let _ = dir.keep();
    let result = (|| -> Result<()> {
        let total = repair.map_or_else(|| plan.write_total(), BTreeSet::len);
        let mut processed = 0usize;
        apply_rows(&conn, &manifest.rows, |id| {
            if repair.is_none() && !last_file.contains_key(id) {
                processed += 1;
                if processed < total {
                    progress(processed, total);
                }
            }
        })?;
        apply_offsets(&conn, &manifest.offsets)?;
        for (i, f) in manifest.files.iter().enumerate() {
            let st = &staged[i];
            ensure!(st.relative == f.relative, "stage_invalid");
            let target = target_path(&ctx, &f.relative)?;
            ensure!(file_sha(&target)? == f.before_sha, "plan_stale");
            ensure!(file_sha(&st.dest)? == f.after_sha, "stage_invalid");
            fs::rename(&st.dest, &target).map_err(|_| anyhow!("target_write_failed"))?;
            if let Some(parent) = target.parent() {
                sync_dir(parent);
            }
            ensure!(file_sha(&target)? == f.after_sha, "verification_failed");
            if total > 1 && last_file.get(plan.files[i].thread.as_str()) == Some(&i) {
                processed += 1;
                if processed < total {
                    progress(processed, total);
                }
            }
            #[cfg(test)]
            if i == 0 {
                test_crash::hit(test_crash::FIRST_REPLACED);
            }
        }
        #[cfg(test)]
        test_crash::hit(test_crash::ALL_REPLACED);
        verify_snapshot(&ctx, Some(&conn), &manifest, true)?;
        verify_backups(&ctx, &manifest.id, &manifest)?;
        check()?;
        let current = planner::busy(paths).map_err(|_| anyhow!("sessions_unavailable"))?;
        // A released lock cannot add a writer to the verified write set.
        ensure!(current.is_subset(&actual_busy), "plan_stale");
        Ok(())
    })();
    if let Err(err) = result {
        if checkpoint(&conn).is_err() {
            return Err(anyhow!("rollback_failed"));
        }
        let current = planner::busy(paths).map_err(|_| anyhow!("sessions_unavailable"))?;
        if !current.is_subset(&actual_busy) {
            return Err(anyhow!("rollback_deferred"));
        }
        let changed = match rollback_pending_locked(&ctx, &manifest, None) {
            Ok(v) => v,
            Err(_) => return Err(anyhow!("rollback_failed")),
        };
        manifest.phase = if changed {
            Phase::RolledBack
        } else {
            Phase::NotApplied
        };
        manifest.completed = Some(now_ns());
        if save_manifest(&ctx, &manifest).is_err() {
            return Err(anyhow!("rollback_mark_failed"));
        }
        return Err(err);
    }
    #[cfg(test)]
    test_crash::hit(test_crash::BEFORE_COMMIT);
    conn.execute_batch("COMMIT")
        .map_err(|_| anyhow!("commit_uncertain"))?;
    #[cfg(test)]
    test_crash::hit(test_crash::AFTER_COMMIT);
    if verify_snapshot(&ctx, Some(&conn), &manifest, true).is_err() {
        bail!("commit_verification_failed");
    }
    #[cfg(test)]
    test_crash::hit(test_crash::BEFORE_MARKED);
    manifest.phase = Phase::Completed;
    manifest.completed = Some(now_ns());
    if save_manifest(&ctx, &manifest).is_err() {
        bail!("backup_mark_failed");
    }
    Ok(())
}

fn is_expired(t: i64, days: u32, now: i64) -> bool {
    days > 0 && (t as i128) < (now as i128) - (days as i128) * 86_400_000_000_000i128
}

/// 合法且已完成的备份，按完成时间、创建时间、ID 倒序排列；同一毫秒也有稳定次序。
fn completed_newest_first(scan: &Scan) -> Vec<(i64, &str, &Manifest)> {
    let mut completed: Vec<_> = scan
        .manifests
        .iter()
        .filter_map(|(id, m)| {
            if m.phase != Phase::Completed {
                return None;
            }
            m.completed.map(|t| (t, id.as_str(), m))
        })
        .collect();
    completed.sort_by(|a, b| (b.0, b.2.created, b.1).cmp(&(a.0, a.2.created, a.1)));
    completed
}

// A completed manifest alone does not prove a usable backup still exists.
fn newest_intact<'a>(ctx: &Ctx, completed: &[(i64, &'a str, &Manifest)]) -> Option<&'a str> {
    completed.iter().find_map(|&(_, id, m)| {
        (backup_layout(ctx, id, m).is_ok() && verify_backups(ctx, id, m).is_ok()).then_some(id)
    })
}

/// 选择过期或超过数量上限的已完成且完整备份，最新一份始终保留。days=0/count=0 分别关闭条件。
fn cleanup_candidates(
    ctx: &Ctx,
    scan: &Scan,
    days: u32,
    count: u32,
    now: i64,
) -> Result<Vec<(String, Manifest)>> {
    if days == 0 && count == 0 {
        return Ok(Vec::new());
    }
    let completed = completed_newest_first(scan);
    let limit = count as usize;
    let mut out = Vec::new();
    for (index, &(t, id, m)) in completed.iter().enumerate() {
        if index == 0 {
            continue;
        }
        let over_limit = count > 0 && index >= limit;
        if !over_limit && !is_expired(t, days, now) {
            continue;
        }
        if verify_backups(ctx, id, m).is_err() || backup_layout(ctx, id, m).is_err() {
            continue;
        }
        out.push((id.to_owned(), m.clone()));
    }
    if !out.is_empty() {
        let keep = newest_intact(ctx, &completed).ok_or_else(|| anyhow!("backup_corrupt"))?;
        out.retain(|(id, _)| id != keep);
    }
    Ok(out)
}

/// 一次根目录遍历同时得到总占用量和各备份目录的占用量；不跟随符号链接。
fn usage_bytes(ctx: &Ctx) -> Result<(u64, BTreeMap<String, u64>)> {
    let Some(root) = existing_root(ctx)? else {
        return Ok((0, BTreeMap::new()));
    };
    let mut total = 0u64;
    let mut per_backup = BTreeMap::new();
    for e in WalkDir::new(root).follow_links(false) {
        let Ok(e) = e else {
            continue;
        };
        let Ok(md) = fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !md.is_file() || is_linklike(&md) {
            continue;
        }
        total = total.saturating_add(md.len());
        if e.depth() < 2 {
            continue;
        }
        let id = e
            .path()
            .strip_prefix(&ctx.root)
            .ok()
            .and_then(|rel| rel.iter().next())
            .and_then(|dir| dir.to_str())
            .filter(|id| valid_id(id));
        if let Some(id) = id {
            let used = per_backup.entry(id.to_owned()).or_insert(0u64);
            *used = used.saturating_add(md.len());
        }
    }
    Ok((total, per_backup))
}

fn delete_backup(ctx: &Ctx, id: &str, m: &Manifest) -> Result<()> {
    verify_backups(ctx, id, m)?;
    backup_layout(ctx, id, m)?;
    let dir = id_dir(ctx, id)?;
    let trash = existing_root(ctx)?
        .ok_or_else(|| anyhow!("backup_unavailable"))?
        .join(format!(".deleting-{}-{}", id, new_id()));
    fs::rename(&dir, &trash).map_err(|_| anyhow!("cleanup_failed"))?;
    let res = (|| -> Result<()> {
        checked_dir(&trash)?;
        for f in &m.files {
            let p = walk_path(&trash, &relative_path(&f.relative)?)?;
            fs::remove_file(&p).map_err(|_| anyhow!("cleanup_failed"))?;
        }
        let mut dirs = Vec::new();
        for e in WalkDir::new(&trash).follow_links(false).min_depth(1) {
            let e = e.map_err(|_| anyhow!("cleanup_failed"))?;
            let md = fs::symlink_metadata(e.path()).map_err(|_| anyhow!("cleanup_failed"))?;
            ensure!(!is_linklike(&md), "path_redirected");
            if md.is_dir() {
                dirs.push(e.path().to_path_buf());
            }
        }
        dirs.sort_by_key(|p| Reverse(p.components().count()));
        for d in dirs {
            fs::remove_dir(&d).map_err(|_| anyhow!("cleanup_failed"))?;
        }
        let mp = trash.join("manifest.json");
        let mm = fs::symlink_metadata(&mp).map_err(|_| anyhow!("cleanup_failed"))?;
        ensure!(mm.is_file() && !is_linklike(&mm), "cleanup_failed");
        fs::remove_file(&mp).map_err(|_| anyhow!("cleanup_failed"))?;
        fs::remove_dir(&trash).map_err(|_| anyhow!("cleanup_failed"))?;
        Ok(())
    })();
    res.map_err(|_| anyhow!("cleanup_failed"))
}

pub fn inspect(store: Store<'_>, days: u32) -> Result<BackupInfo> {
    inspect_limits(store, days, 0)
}

pub(crate) fn inspect_limits(store: Store<'_>, days: u32, count: u32) -> Result<BackupInfo> {
    inspect_with(store, days, count, planner::busy)
}

/// 有会话占用时中断恢复只能查看，不发放确认令牌；实际恢复时还会再次探测。
fn inspect_with<B>(store: Store<'_>, days: u32, count: u32, busy_fn: B) -> Result<BackupInfo>
where
    B: Fn(&Paths) -> Result<BTreeSet<String>>,
{
    let paths = store.paths;
    let ctx = store.context()?;
    let scan = scan(&ctx)?;
    let backup_disk = existing_root(&ctx)?.unwrap_or_else(|| store.app_dir.to_owned());
    let mut free = u64::MAX;
    for dir in [&ctx.home, &ctx.sqlite, &backup_disk] {
        free = free.min(fs2::available_space(dir).map_err(|_| anyhow!("storage_unavailable"))?);
    }
    let expired_ids: Vec<_> = cleanup_candidates(&ctx, &scan, days, count, now_ns())?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let mut files = 0;
    let mut rows = 0;
    for (_, m) in scan
        .manifests
        .iter()
        .filter(|(_, m)| m.phase == Phase::Pending)
    {
        files += m.files.len();
        rows += m.rows.len() + m.offsets.len();
    }
    let (bytes, per_backup) = usage_bytes(&ctx)?;
    let completed = completed_newest_first(&scan);
    let completed_count = completed.len();
    let entries: Vec<BackupEntry> = completed
        .into_iter()
        .take(100)
        .map(|(t, id, m)| BackupEntry {
            id: id.to_owned(),
            completed: t / 1_000_000,
            files: m.files.len(),
            rows: m.rows.len() + m.offsets.len(),
            bytes: per_backup.get(id).copied().unwrap_or(0),
        })
        .collect();
    let (recovery, token) = if scan.untrusted {
        ("conflict".to_owned(), String::new())
    } else {
        let pending: Vec<&Manifest> = scan
            .manifests
            .iter()
            .filter(|(_, m)| m.phase == Phase::Pending)
            .map(|(_, m)| m)
            .collect();
        match pending.len() {
            0 => ("none".to_owned(), String::new()),
            1 => {
                let occupied = busy_fn(paths).map(|b| !b.is_empty()).unwrap_or(true);
                if occupied {
                    ("conflict".to_owned(), String::new())
                } else {
                    let state = classify(&ctx, pending[0]).unwrap_or("conflict");
                    match recovery_auth_token(pending[0], state) {
                        Some(token) => (state.to_owned(), token),
                        None => ("conflict".to_owned(), String::new()),
                    }
                }
            }
            _ => ("conflict".to_owned(), String::new()),
        }
    };
    Ok(BackupInfo {
        bytes,
        free,
        expired: expired_ids.len(),
        expired_ids,
        files,
        rows,
        entries,
        completed_count,
        recovery,
        token,
    })
}

pub fn recover(store: Store<'_>, token: &str) -> Result<()> {
    recover_with(store, token, planner::busy)
}

fn pending_manifest(ctx: &Ctx) -> Result<Manifest> {
    let scan = scan(ctx)?;
    if scan.untrusted {
        bail!("recovery_conflict");
    }
    let mut pending = scan
        .manifests
        .into_iter()
        .filter(|(_, m)| m.phase == Phase::Pending)
        .map(|(_, m)| m);
    let m = pending.next().ok_or_else(|| anyhow!("recovery_invalid"))?;
    ensure!(pending.next().is_none(), "recovery_conflict");
    Ok(m)
}

/// 确认令牌与清单、分类和允许动作绑定；持锁复查时任何变化均拒绝写入。
fn recover_with<B>(store: Store<'_>, token: &str, busy_fn: B) -> Result<()>
where
    B: Fn(&Paths) -> Result<BTreeSet<String>>,
{
    ensure!(valid_recovery_token(token), "recovery_invalid");
    let paths = store.paths;
    let ctx = store.context()?;
    let _lock = lock_coordination(&ctx)?;
    let mut m = pending_manifest(&ctx)?;
    let busy = busy_fn(paths).map_err(|_| anyhow!("sessions_unavailable"))?;
    ensure!(busy.is_empty(), "sessions_busy");
    let state = classify(&ctx, &m).map_err(|_| anyhow!("recovery_conflict"))?;
    let Some(expected) = recovery_auth_token(&m, state) else {
        bail!("recovery_conflict");
    };
    if token != expected {
        if ["before", "after", "mixed"]
            .iter()
            .any(|other| recovery_auth_token(&m, other).as_deref() == Some(token))
        {
            bail!("recovery_changed");
        }
        bail!("recovery_invalid");
    }
    let again = busy_fn(paths).map_err(|_| anyhow!("sessions_unavailable"))?;
    ensure!(again.is_empty(), "sessions_busy");
    let phase = match state {
        "before" | "after" => {
            ensure!(classify(&ctx, &m).ok() == Some(state), "recovery_changed");
            if state == "before" {
                Phase::NotApplied
            } else {
                Phase::Completed
            }
        }
        "mixed" => {
            let changed = rollback_pending_locked(&ctx, &m, Some(token)).map_err(|err| {
                if err.to_string() == "recovery_changed" {
                    err
                } else {
                    anyhow!("recovery_failed")
                }
            })?;
            ensure!(changed, "recovery_changed");
            Phase::RolledBack
        }
        _ => bail!("recovery_conflict"),
    };
    ensure!(pending_manifest(&ctx)? == m, "recovery_changed");
    m.phase = phase;
    m.completed = Some(now_ns());
    m.format = FORMAT.into();
    save_manifest(&ctx, &m).map_err(|_| anyhow!("recovery_mark_failed"))?;
    Ok(())
}

pub fn cleanup(store: Store<'_>, days: u32) -> Result<()> {
    cleanup_checked(store, days, 0, None).map(|_| ())
}

pub(crate) fn cleanup_checked(
    store: Store<'_>,
    days: u32,
    count: u32,
    expected: Option<&[String]>,
) -> Result<usize> {
    if days == 0 && count == 0 {
        return Ok(0);
    }
    let ctx = store.context()?;
    let _lock = lock_coordination(&ctx)?;
    let scan = scan(&ctx)?;
    ensure!(
        !scan.untrusted
            && scan
                .manifests
                .iter()
                .all(|(_, m)| m.phase != Phase::Pending),
        "recovery_required"
    );
    let candidates = cleanup_candidates(&ctx, &scan, days, count, now_ns())?;
    if let Some(ids) = expected {
        ensure!(
            candidates.iter().map(|(id, _)| id).eq(ids),
            "preview_changed"
        );
    }
    let mut deleted = 0usize;
    for (id, m) in candidates {
        delete_backup(&ctx, &id, &m)?;
        deleted += 1;
    }
    Ok(deleted)
}

/// 只读定位合法已完成备份的目录；ID 必须是 32 位十六进制，不接受任意路径。
#[cfg(any(feature = "desktop", test))]
pub(crate) fn backup_path(store: Store<'_>, id: &str) -> Result<PathBuf> {
    ensure!(valid_id(id), "backup_invalid");
    let ctx = store.context()?;
    let scan = scan(&ctx)?;
    let Some(found) = scan
        .manifests
        .iter()
        .find(|(current, _)| current.as_str() == id)
    else {
        bail!("backup_invalid");
    };
    let m = &found.1;
    ensure!(m.phase == Phase::Completed, "backup_invalid");
    backup_layout(&ctx, id, m)?;
    id_dir(&ctx, id)
}

/// 在协调锁内按精确 ID 手动删除一个可确认完整的已完成备份，最新一份始终受保护。
pub(crate) fn remove_completed(store: Store<'_>, id: &str) -> Result<()> {
    ensure!(valid_id(id), "backup_invalid");
    let ctx = store.context()?;
    let _lock = lock_coordination(&ctx)?;
    let scan = scan(&ctx)?;
    ensure!(
        !scan.untrusted
            && scan
                .manifests
                .iter()
                .all(|(_, m)| m.phase != Phase::Pending),
        "recovery_required"
    );
    let completed = completed_newest_first(&scan);
    let Some(found) = completed.iter().find(|item| item.1 == id) else {
        bail!("backup_invalid");
    };
    let keep = newest_intact(&ctx, &completed).ok_or_else(|| anyhow!("backup_corrupt"))?;
    ensure!(keep != id, "backup_protected");
    delete_backup(&ctx, id, found.2)
}

/// 仅测试构建可用的强退探针：在指定持久化边界调用 `process::exit`，不运行回滚。
#[cfg(test)]
pub(crate) mod test_crash {
    use std::sync::atomic::{AtomicU8, Ordering};

    pub const FIRST_REPLACED: u8 = 1;
    pub const ALL_REPLACED: u8 = 2;
    pub const BEFORE_COMMIT: u8 = 3;
    pub const AFTER_COMMIT: u8 = 4;
    pub const BEFORE_MARKED: u8 = 5;
    pub const CODE: i32 = 86;
    static POINT: AtomicU8 = AtomicU8::new(0);

    pub fn at(point: u8) {
        POINT.store(point, Ordering::SeqCst);
    }
    pub fn hit(point: u8) {
        if POINT.load(Ordering::SeqCst) == point {
            std::process::exit(CODE);
        }
    }
}
