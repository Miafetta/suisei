//! 串行同步控制器。预览在内存中一次性消费；写入前重验环境、目标和计划，
//! 写入后核对恢复标记。账号标识与错误不含原始账户、有效端点参数或令牌细节；
//! 本机展示资料只用于辨认账号，不能用于判定信任或决定写入目标。
mod candidates;
mod directory;
mod permissions;
pub use directory::{AccountChoice, ApiChoice, Catalog};
mod state;

use crate::environment::SeenProfile;
use crate::{environment, planner, storage, Environment, Identity, Paths, Plan, Target};
use anyhow::{anyhow, bail, ensure, Result};
use chrono::Local;
use permissions::Consent;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use storage::{BackupInfo, Store};
use uuid::Uuid;

const PREVIEW_TTL: Duration = Duration::from_secs(300);
const RETRY_DELAY: Duration = Duration::from_secs(5);
const AUDIT_DELAY: Duration = Duration::from_secs(30);
const STABLE_DELAY: Duration = Duration::from_millis(350);
const BACKUP_POLL: Duration = AUDIT_DELAY;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrustItem {
    pub id: String,
    #[serde(default)]
    pub transfer_count: usize,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub primary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub active: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rule: String,
    #[serde(default)]
    pub current: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ListItem {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) api: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) transfers: BTreeSet<String>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub email: String,
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Profile")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl SeenProfile {
    fn from_env(env: &Environment, known: &[Self]) -> Option<Self> {
        let profile = Self {
            identity: env.login.clone()?,
            name: env.name.clone().unwrap_or_default(),
            email: env.email.clone().unwrap_or_default(),
        }
        .with_fallback(known);
        (!profile.name.is_empty() || !profile.email.is_empty()).then_some(profile)
    }

    fn with_fallback(mut self, known: &[Self]) -> Self {
        if let Some(old) = known.iter().find(|p| p.identity == self.identity) {
            if self.email.is_empty() {
                self.email.clone_from(&old.email);
            }
            if self.name.is_empty()
                && (old.email.is_empty() || old.email.eq_ignore_ascii_case(&self.email))
            {
                self.name.clone_from(&old.name);
            }
        }
        self
    }
}

#[derive(Default)]
struct ProfileCache {
    paths: Option<Paths>,
    entries: Vec<SeenProfile>,
}

impl ProfileCache {
    fn clear(&mut self) {
        self.paths = None;
        self.entries.clear();
    }

    fn observe(&mut self, env: &Environment, primary: Option<&Identity>, last: Option<&Identity>) {
        if self.paths.as_ref() != Some(&env.paths) {
            self.clear();
            self.paths = Some(env.paths.clone());
        }
        let current = SeenProfile::from_env(env, &self.entries);
        self.entries.retain(|seen| {
            let id = Some(&seen.identity);
            id != env.login.as_ref() && (id == primary || id == last)
        });
        self.entries.extend(current);
    }

    fn find(&self, paths: &Paths, identity: &Identity) -> Option<&SeenProfile> {
        if self.paths.as_ref() != Some(paths) {
            return None;
        }
        self.entries.iter().find(|seen| seen.identity.eq(identity))
    }

    #[cfg(test)]
    fn snapshot_profiles(
        &self,
        env: Option<&Environment>,
        identities: &[Option<&Identity>],
    ) -> Vec<Profile> {
        let referenced: BTreeSet<String> = identities
            .iter()
            .copied()
            .flatten()
            .map(account_label)
            .filter(|id| !id.is_empty())
            .collect();
        let refs: BTreeSet<&str> = referenced.iter().map(String::as_str).collect();
        self.snapshot_profiles_for(env.map(|e| &e.paths), &refs, &[])
    }

    fn snapshot_profiles_for(
        &self,
        paths: Option<&Paths>,
        referenced: &BTreeSet<&str>,
        saved: &[SeenProfile],
    ) -> Vec<Profile> {
        let Some(paths) = paths else {
            return Vec::new();
        };
        if self.paths.as_ref() != Some(paths) || referenced.is_empty() {
            return Vec::new();
        }
        let mut profiles: Vec<Profile> = Vec::new();
        for seen in saved.iter().chain(&self.entries) {
            let id = account_label(&seen.identity);
            if id.is_empty()
                || !referenced.contains(id.as_str())
                || profiles.iter().any(|profile| profile.id == id)
            {
                continue;
            }
            profiles.push(Profile {
                id,
                name: seen.name.clone(),
                email: seen.email.clone(),
            });
        }
        profiles
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Backups {
    pub bytes: u64,
    pub free: u64,
    pub expired: usize,
    pub completed_count: usize,
    pub entries: Vec<storage::BackupEntry>,
    pub recovery: String,
    pub token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted: Option<usize>,
}
impl Default for Backups {
    fn default() -> Self {
        Self {
            bytes: 0,
            free: 0,
            expired: 0,
            completed_count: 0,
            entries: Vec::new(),
            recovery: "none".into(),
            token: String::new(),
            error: String::new(),
            deleted: None,
        }
    }
}
impl From<BackupInfo> for Backups {
    fn from(value: BackupInfo) -> Self {
        Self {
            bytes: value.bytes,
            free: value.free,
            expired: value.expired,
            completed_count: value.completed_count,
            entries: value.entries,
            recovery: if value.recovery.is_empty() {
                "none".into()
            } else {
                value.recovery
            },
            token: value.token,
            error: String::new(),
            deleted: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PathChange {
    pub home: String,
    pub cc: String,
    pub previous_sqlite: String,
    pub sqlite: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub status: String,
    pub message: String,
    pub language: String,
    pub mac: bool,
    pub writable: bool,
    pub paused: bool,
    pub autostart: bool,
    pub home: String,
    pub cc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_change: Option<PathChange>,
    pub primary: String,
    pub login: String,
    pub active: String,
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub catalog: Catalog,
    pub provider: String,
    pub provider_name: String,
    pub endpoint: String,
    pub source: String,
    pub follow_archived: bool,
    pub provider_trusted: bool,
    pub transfers: Vec<permissions::TransferReview>,
    pub trusted: bool,
    pub current_trust: String,
    pub threads: u64,
    pub archives: u64,
    pub files: u64,
    pub rows: u64,
    pub busy: u64,
    pub busy_titles: Vec<String>,
    pub repairs: u64,
    pub scan_checked: usize,
    pub scan_busy: usize,
    pub scan_failed: usize,
    pub last_sync: String,
    pub token: String,
    pub retention: u32,
    pub retention_count: u32,
    pub backup: Backups,
    pub sessions: Vec<candidates::Candidate>,
    pub trusts: Vec<TrustItem>,
}

#[derive(Clone)]
struct Observed {
    api: Option<String>,
    env: Environment,
    target: Target,
    source: String,
    trust: String,
}
impl std::fmt::Debug for Observed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Observed")
            .field("trust", &self.trust)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Sync,
    Bind,
    Rule(bool),
    Repair(BTreeSet<String>),
    Retention {
        days: u32,
        count: u32,
    },
    DeleteBackup(storage::BackupEntry),
    Paths {
        home: Option<PathBuf>,
        cc: Option<PathBuf>,
    },
}

#[derive(Clone, Debug)]
struct Preview {
    token: String,
    issued: Instant,
    kind: Kind,
    observed: Option<Observed>,
    target: Option<Target>,
    plan: Option<Plan>,
    paths: Option<Paths>,
    expired_ids: Vec<String>,
}
impl Preview {
    fn expired(&self) -> bool {
        self.issued.elapsed() >= PREVIEW_TTL
    }
}

#[derive(Clone, Debug, Default)]
struct Counts {
    transfers: Vec<permissions::TransferReview>,
    threads: u64,
    archives: u64,
    files: u64,
    rows: u64,
    busy: u64,
    busy_titles: Vec<String>,
    held: BTreeSet<String>,
    repairs: u64,
}
impl Counts {
    fn from_plan(plan: &Plan) -> Self {
        let total = plan.active_count as u64 + plan.archived_count as u64;
        let busy = (plan.deferred.iter().collect::<BTreeSet<_>>().len() as u64).min(total);
        Self {
            threads: total,
            archives: plan.archived_count as u64,
            files: plan.files.len() as u64,
            rows: (plan.rows.len() + plan.offsets.as_ref().map_or(0, Vec::len)) as u64,
            busy,
            repairs: plan.repairs as u64,
            ..Self::default()
        }
    }
    fn for_sync(plan: &Plan, paths: &Paths) -> Self {
        let mut stats = Self::from_plan(plan);
        if stats.busy > 0 {
            if let Ok(held) = planner::busy(paths) {
                stats.held = plan
                    .deferred
                    .iter()
                    .filter(|id| held.contains(*id))
                    .cloned()
                    .collect();
                if !stats.held.is_empty() {
                    stats.busy_titles = open_ro(paths)
                        .and_then(|db| candidates::busy_titles(&db, &paths.home, &stats.held))
                        .unwrap_or_default();
                }
            }
        }
        stats
    }
}

fn transient_sync_error(code: &str) -> bool {
    matches!(
        code,
        "sync_busy" | "index_busy" | "plan_stale" | "file_changed" | "target_changed"
    )
}

fn safe_error(error: &anyhow::Error) -> String {
    let text = error.to_string();
    if !text.is_empty()
        && text.len() <= 128
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        && text.bytes().any(|b| b.is_ascii_alphanumeric())
    {
        text
    } else {
        "operation_failed".into()
    }
}

fn endpoint_key(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(mut url) => {
            url.set_fragment(None);
            url.to_string().trim_end_matches('/').to_owned()
        }
        Err(_) => raw.trim().trim_end_matches('/').to_owned(),
    }
}

fn endpoint_authority(raw: &str) -> String {
    let Ok(url) = url::Url::parse(raw) else {
        return String::new();
    };
    let Some(host) = url.host_str() else {
        return String::new();
    };
    url.port_or_known_default()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

fn same_verified_env(a: &Environment, b: &Environment) -> bool {
    a.paths == b.paths
        && a.provider == b.provider
        && a.provider_id == b.provider_id
        && a.api_revision == b.api_revision
        && a.endpoint == b.endpoint
        && a.managed_account_id == b.managed_account_id
        && a.login == b.login
}

fn parse_legacy_trust_title(title: &str) -> Option<(String, String, String, String, String)> {
    let parts: Vec<&str> = title
        .strip_prefix("v2 · ")
        .unwrap_or(title)
        .split(" · ")
        .collect();
    if parts.len() != 7 {
        return None;
    }
    let provider = parts[0];
    if !matches!(provider, "openai" | "custom") {
        return None;
    }
    if !parts[1].starts_with('#') || parts[1].len() != 9 {
        return None;
    }
    let host = parts[2]
        .strip_suffix(":443")
        .or_else(|| parts[2].strip_suffix(":80"))
        .unwrap_or(parts[2])
        .to_owned();
    let (primary_ws, active_user) = parts[4].split_once(" → ")?;
    let primary = format!("{} · {}", parts[3], primary_ws);
    let active = format!("{active_user} · {}", parts[5]);
    let is_label = |value: &str, prefix: &str| {
        value.strip_prefix(prefix).is_some_and(|suffix| {
            suffix.len() == 6
                && suffix
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        })
    };
    if !is_label(parts[3], "user-")
        || !is_label(primary_ws, "ws-")
        || !is_label(active_user, "user-")
        || !is_label(parts[5], "ws-")
    {
        return None;
    }
    let rule = parts[6];
    if !matches!(rule, "fixed" | "follow") {
        return None;
    }
    Some((provider.to_owned(), host, primary, active, rule.to_owned()))
}

fn workspace_label(identity: &Identity) -> String {
    let workspace = state::sha(&[b"account-workspace", identity.account.as_bytes()]);
    format!("ws-{}", &workspace[..6])
}

fn account_label(identity: &Identity) -> String {
    if identity.user.is_empty() || identity.account.is_empty() {
        return String::new();
    }
    let user = state::sha(&[b"account-user", identity.user.as_bytes()]);
    format!("user-{} · {}", &user[..6], workspace_label(identity))
}

pub(crate) fn display_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(local) = raw.strip_prefix(r"\\?\") {
        return local
            .strip_prefix(r"UNC\")
            .map_or_else(|| local.to_owned(), |server| format!(r"\\{server}"));
    }
    raw.into_owned()
}

fn trust_title(observed: &Observed) -> String {
    let host = endpoint_authority(&observed.env.endpoint_display);
    format!(
        "v2 · {} · #{} · {} · {} → {} · {}",
        observed.env.provider,
        &observed.trust[..8],
        host.chars().take(96).collect::<String>(),
        account_label(&observed.target.primary),
        account_label(&observed.target.active),
        if observed.target.follow_archived {
            "follow"
        } else {
            "fixed"
        }
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CanonicalPaths {
    home: String,
    sqlite: String,
    cc: String,
}

impl CanonicalPaths {
    fn scope(&self) -> String {
        state::sha(&[
            b"directory-scope",
            self.home.as_bytes(),
            self.sqlite.as_bytes(),
            self.cc.as_bytes(),
        ])
    }

    fn from_paths(paths: &Paths) -> Result<Self> {
        let canonical = |path: &Path| -> Result<String> {
            let path = fs::canonicalize(path).map_err(|_| anyhow!("path_unavailable"))?;
            let text = path.to_str().ok_or_else(|| anyhow!("path_invalid"))?;
            if cfg!(windows) {
                Ok(text.replace('/', "\\").to_ascii_lowercase())
            } else {
                Ok(text.to_owned())
            }
        };
        Ok(Self {
            home: canonical(&paths.home)?,
            sqlite: canonical(&paths.sqlite)?,
            cc: canonical(&paths.cc)?,
        })
    }
}

fn trust_id_with_canonical(
    paths: &CanonicalPaths,
    provider: &str,
    provider_id: &str,
    endpoint: &str,
    target: &Target,
) -> String {
    let endpoint = endpoint_key(endpoint);
    let domain: &[u8] = b"trust";
    let follow: &[u8] = if target.follow_archived { b"1" } else { b"0" };
    state::sha(&[
        domain,
        paths.home.as_bytes(),
        paths.sqlite.as_bytes(),
        paths.cc.as_bytes(),
        provider.as_bytes(),
        provider_id.as_bytes(),
        endpoint.as_bytes(),
        target.primary.user.as_bytes(),
        target.primary.account.as_bytes(),
        target.active.user.as_bytes(),
        target.active.account.as_bytes(),
        follow,
    ])
}

fn trust_id(env: &Environment, target: &Target) -> Result<String> {
    let paths = CanonicalPaths::from_paths(&env.paths)?;
    Ok(trust_id_with_canonical(
        &paths,
        &env.provider,
        &env.provider_id,
        &env.endpoint,
        target,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProviderDbStamp {
    cc: PathBuf,
    change_counter: u32,
    db_len: u64,
    db_mtime: u128,
    wal_len: u64,
    wal_mtime: u128,
}

fn file_stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || crate::redirected(&meta) {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    Some((meta.len(), modified))
}

fn provider_db_stamp(cc_dir: &Path) -> Option<ProviderDbStamp> {
    let dir = fs::symlink_metadata(cc_dir).ok()?;
    if !dir.is_dir() || crate::redirected(&dir) {
        return None;
    }
    let db_path = cc_dir.join("cc-switch.db");
    let (db_len, db_mtime) = file_stamp(&db_path)?;
    let mut header = [0u8; 28];
    let mut file = File::open(&db_path).ok()?;
    let change_counter = if file.read_exact(&mut header).is_ok() {
        u32::from_be_bytes([header[24], header[25], header[26], header[27]])
    } else {
        0
    };
    let wal_path = cc_dir.join("cc-switch.db-wal");
    let (wal_len, wal_mtime) = file_stamp(&wal_path).unwrap_or((0, 0));
    Some(ProviderDbStamp {
        cc: cc_dir.to_path_buf(),
        change_counter,
        db_len,
        db_mtime,
        wal_len,
        wal_mtime,
    })
}

fn derive_observed(
    settings: &state::Settings,
    env: Environment,
    primary: &Identity,
    follow: bool,
) -> Result<Observed> {
    ensure!(
        matches!(env.provider.as_str(), "openai" | "custom"),
        "provider_unconfirmed"
    );
    ensure!(
        !primary.user.is_empty() && !primary.account.is_empty(),
        "primary_required"
    );
    let (active, source) = if env.provider == "openai" {
        let login = env
            .login
            .as_ref()
            .ok_or_else(|| anyhow!("login_unconfirmed"))?;
        (login.clone(), "current")
    } else if let Some(login) = env.login.as_ref() {
        (login.clone(), "current")
    } else if let Some(last) = settings.last.as_ref() {
        (last.clone(), "last")
    } else {
        (primary.clone(), "primary")
    };
    ensure!(
        !active.user.is_empty() && !active.account.is_empty(),
        "identity_unconfirmed"
    );
    let target = Target {
        provider: env.provider.clone(),
        primary: primary.clone(),
        active,
        follow_archived: follow,
    };
    let trust = trust_id(&env, &target)?;
    Ok(Observed {
        api: permissions::active_provider(&env)?,
        env,
        target,
        source: source.into(),
        trust,
    })
}

fn now_text() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}
fn is_recovery(recovery: &str) -> bool {
    !matches!(recovery, "" | "none")
}

fn open_ro(paths: &Paths) -> Result<Connection> {
    storage::open_readonly(paths).map_err(|_| anyhow!("database_unavailable"))
}

fn build_plan(paths: &Paths, target: &Target, repair: Option<&BTreeSet<String>>) -> Result<Plan> {
    build_plan_with_progress(paths, target, repair, &|_, _| {})
}

fn build_plan_with_progress(
    paths: &Paths,
    target: &Target,
    repair: Option<&BTreeSet<String>>,
    progress: &dyn Fn(usize, usize),
) -> Result<Plan> {
    let busy = planner::busy(paths).map_err(|_| anyhow!("lock_unavailable"))?;
    let db = open_ro(paths)?;
    let mut plan = planner::build_with_progress(paths, &db, target, &busy, repair, progress)
        .map_err(|_| anyhow!("plan_failed"))?;
    storage::preview_offsets(paths, &db, &mut plan)?;
    Ok(plan)
}

fn parse_repair_ids(value: &str) -> Result<BTreeSet<String>> {
    let ids: Vec<String> = serde_json::from_str(value).map_err(|_| anyhow!("invalid_request"))?;
    ensure!(!ids.is_empty(), "invalid_request");
    let mut selected = BTreeSet::new();
    for id in ids {
        ensure!(
            !id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control),
            "invalid_request"
        );
        ensure!(selected.insert(id), "invalid_request");
    }
    Ok(selected)
}

fn repair_plan(paths: &Paths, target: &Target, ids: &BTreeSet<String>) -> Result<Plan> {
    let plan = build_plan(paths, target, Some(ids))?;
    ensure!(plan.deferred.is_empty(), "sessions_busy");
    let planned: BTreeSet<_> = plan.files.iter().map(|edit| &edit.thread).collect();
    ensure!(
        plan.rows.is_empty()
            && plan.shifts.is_empty()
            && plan
                .offsets
                .as_ref()
                .is_none_or(|offsets| offsets.is_empty())
            && plan
                .files
                .iter()
                .all(|edit| edit.repair && edit.before == edit.after)
            && planned.into_iter().eq(plan.repair_hits.keys())
            && plan
                .repair_hits
                .iter()
                .all(|(id, &hits)| ids.contains(id) && hits > 0)
            && plan
                .repair_hits
                .values()
                .try_fold(0usize, |n, hits| n.checked_add(*hits))
                == Some(plan.repairs),
        "repair_invalid"
    );
    Ok(plan)
}

fn stamp(hash: &mut Sha256, path: &Path) {
    match fs::metadata(path) {
        Ok(meta) => {
            hash.update([1]);
            hash.update(meta.len().to_le_bytes());
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0u128, |d| d.as_nanos());
            hash.update(modified.to_le_bytes());
        }
        Err(_) => hash.update([0]),
    }
}

/// 同步控制器。`handle` 与 `tick` 由桌面层的同一工作线程串行调用。
pub struct Service {
    user_home: PathBuf,
    app_dir: PathBuf,
    _locks: Vec<File>,
    settings: state::Settings,
    login_save_pending: bool,
    snapshot: Snapshot,
    backup: BackupInfo,
    backup_error: Option<String>,
    last_retention_deleted: Option<usize>,
    preview: Option<Preview>,
    preview_prior: Option<(Option<Observed>, Counts)>,
    observed: Option<Observed>,
    last_env: Option<Environment>,
    inventory: environment::ProviderInventory,
    choice_nonce: Uuid,
    managed: environment::ManagedDirectory,
    managed_error: bool,
    known_providers_stamp: Option<ProviderDbStamp>,
    managed_stamp: Option<(u64, u128)>,
    seen_profiles: ProfileCache,
    scan_binding: Option<(Target, String)>,
    paths: Option<Paths>,
    candidates: Vec<candidates::Candidate>,
    scan_checked: usize,
    scan_busy: usize,
    scan_failed: usize,
    stats: Counts,
    error: Option<String>,
    message: String,
    last_mark: Option<String>,
    stable_mark: Option<String>,
    stable_since: Option<Instant>,
    audit_due: Option<Instant>,
    retry_at: Option<Instant>,
    backup_checked: Option<Instant>,
    pub(crate) progress: Option<Box<dyn Fn(Snapshot) + Send>>,
    pub(crate) scan_cancelled: Option<Box<dyn Fn() -> bool + Send>>,
}

impl Service {
    pub fn new(user_home: PathBuf, app_dir: PathBuf) -> Result<Self> {
        Self::open(user_home, app_dir, false).map(|(service, _)| service)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop(home: PathBuf, app: PathBuf) -> Result<(Self, bool)> {
        Self::open(home, app, true)
    }

    fn open(user_home: PathBuf, app_dir: PathBuf, desktop: bool) -> Result<(Self, bool)> {
        ensure!(
            user_home.is_absolute() && app_dir.is_absolute(),
            "path_not_absolute"
        );
        let user_home = fs::canonicalize(&user_home).map_err(|_| anyhow!("path_unavailable"))?;
        ensure!(user_home.is_dir(), "path_invalid");
        let (app_dir, locks) = if desktop {
            state::desktop_root(&app_dir)?
        } else {
            let lock = state::lock(&app_dir)?;
            (app_dir, vec![lock])
        };
        let app_dir =
            fs::canonicalize(&app_dir).map_err(|_| anyhow!("app_directory_unavailable"))?;
        let (mut settings, upgraded) = state::load_with_home(&app_dir, Some(&user_home))?;
        // Old titles embedded unchecked hostnames. Keep trust IDs and account
        // references, but never forward or re-save that host or a free-form title.
        for item in &mut settings.trusts {
            if !item.title.starts_with("v2 · ") {
                item.title = match parse_legacy_trust_title(&item.title) {
                    Some((provider, _, primary, active, rule)) => {
                        format!("v2 · {provider} · #-------- ·  · {primary} → {active} · {rule}")
                    }
                    None => String::new(),
                };
            }
        }
        let mut service = Self {
            user_home,
            app_dir,
            _locks: locks,
            settings,
            login_save_pending: false,
            snapshot: Snapshot::default(),
            backup: BackupInfo::default(),
            backup_error: None,
            last_retention_deleted: None,
            preview: None,
            preview_prior: None,
            observed: None,
            last_env: None,
            inventory: Default::default(),
            choice_nonce: Uuid::new_v4(),
            managed: Default::default(),
            managed_error: false,
            known_providers_stamp: None,
            managed_stamp: None,
            seen_profiles: ProfileCache::default(),
            scan_binding: None,
            paths: None,
            candidates: Vec::new(),
            scan_checked: 0,
            scan_busy: 0,
            scan_failed: 0,
            stats: Counts::default(),
            error: None,
            message: String::new(),
            last_mark: None,
            stable_mark: None,
            stable_since: None,
            audit_due: None,
            retry_at: None,
            backup_checked: None,
            progress: None,
            scan_cancelled: None,
        };
        service.sync_snapshot();
        service.refresh_catalog(true);
        Ok((service, upgraded))
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.clone()
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn reveal_backup(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            self.snapshot
                .backup
                .entries
                .iter()
                .any(|entry| entry.id == id),
            "backup_invalid"
        );
        let paths = self
            .paths
            .as_ref()
            .ok_or_else(|| anyhow!("environment_unavailable"))?;
        let backup = storage::backup_path(Store::new(paths, &self.app_dir), id)
            .map_err(|e| anyhow!(safe_error(&e)))?;
        let data = self.app_dir.join("backups");
        let backup = fs::canonicalize(&backup).map_err(|_| anyhow!("backup_unavailable"))?;
        ensure!(
            backup.starts_with(&data) && backup.file_name() == Some(id.as_ref()),
            "backup_invalid"
        );
        Ok(backup)
    }

    pub fn next_poll(&self) -> Duration {
        if self.stable_mark.is_some() {
            STABLE_DELAY
        } else {
            Duration::from_secs(1)
        }
    }

    fn working(&self, plan: &Plan) {
        if let Some(send) = &self.progress {
            let mut s = self.snapshot();
            let counts = Counts::from_plan(plan);
            s.status = "working".into();
            s.message.clear();
            s.token.clear();
            s.threads = counts.threads;
            s.archives = counts.archives;
            s.files = counts.files;
            s.rows = counts.rows;
            s.busy = counts.busy;
            s.repairs = counts.repairs;
            send(s);
        }
    }

    pub fn handle(&mut self, action: &str, value: &str) -> Result<Snapshot> {
        self.handle_with_progress(action, value, &|_, _| {})
    }

    pub fn handle_with_progress(
        &mut self,
        action: &str,
        value: &str,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Snapshot> {
        // Presentation-only reordering must not clear errors, refresh routing or alter a running plan.
        if action == "orderTrusts" {
            self.order_trusts(value)?;
            return Ok(self.snapshot.clone());
        }
        if action != "status" {
            self.error = None;
            self.last_retention_deleted = None;
        }
        if let Err(error) = self.dispatch(action, value, progress) {
            let code = safe_error(&error);
            self.error = Some(code.clone());
            let _ = self.poll_backup();
            self.sync_snapshot();
            self.refresh_catalog(true);
            return Err(anyhow!(code));
        }
        self.refresh_catalog(matches!(
            action,
            "refresh"
                | "confirm"
                | "confirmTransfer"
                | "approveOwnership"
                | "revokeTransfers"
                | "selectPrimary"
                | "trustProvider"
                | "revokeProvider"
        ));
        Ok(self.snapshot.clone())
    }

    /// 每秒调用。无变化时不向界面重复投递；失败后暂停自动写入或按固定间隔重试。
    pub fn tick(&mut self) -> Option<Snapshot> {
        self.tick_with_progress(&|_, _| {})
    }

    pub fn tick_with_progress(&mut self, progress: &dyn Fn(usize, usize)) -> Option<Snapshot> {
        let before = self.snapshot.clone();
        let reported = std::cell::Cell::new(false);
        let report = |processed: usize, total: usize| {
            reported.set(true);
            progress(processed, total);
        };
        self.tick_once(&report);
        self.refresh_catalog(false);
        (reported.get() || self.snapshot != before).then(|| self.snapshot.clone())
    }

    fn dispatch(
        &mut self,
        action: &str,
        value: &str,
        progress: &dyn Fn(usize, usize),
    ) -> Result<()> {
        match action {
            "status" => {
                ensure!(value.is_empty(), "invalid_request");
                Ok(())
            }
            "refresh" => {
                ensure!(value.is_empty(), "invalid_request");
                self.refresh_cmd()
            }
            "pause" => {
                ensure!(value.is_empty(), "invalid_request");
                self.pause_cmd()
            }
            "resume" => {
                ensure!(value.is_empty(), "invalid_request");
                self.resume_cmd()
            }
            "preview" => {
                ensure!(value.is_empty(), "invalid_request");
                let follow = self.settings.follow_archived;
                self.begin_preview(Kind::Sync, follow, progress)
            }
            "previewBind" => {
                let follow = match value {
                    "" => self.settings.follow_archived,
                    "follow" => true,
                    "fixed" => false,
                    _ => bail!("invalid_request"),
                };
                self.begin_preview(Kind::Bind, follow, progress)
            }
            "previewRule" => {
                let follow = match value {
                    "follow" => true,
                    "fixed" => false,
                    _ => bail!("invalid_request"),
                };
                self.begin_preview(Kind::Rule(follow), follow, progress)
            }
            "trustProvider" | "revokeProvider" => {
                self.change_provider(value, action == "trustProvider")
            }
            "revokeTransfers" => self.revoke_transfers(value),
            "confirm" | "confirmTransfer" | "approveOwnership" => {
                ensure!(!value.is_empty(), "token_required");
                let consent = match action {
                    "approveOwnership" => Consent::Ownership,
                    "confirmTransfer" => Consent::Transfer,
                    _ => Consent::Sync,
                };
                self.confirm_cmd(value, consent, progress)
            }
            "cancel" => {
                ensure!(value.is_empty(), "invalid_request");
                self.cancel_cmd()
            }
            "sessions" => {
                ensure!(value.is_empty(), "invalid_request");
                self.sessions_cmd(progress)
            }
            "previewRepair" => self.preview_repair(value),
            "repair" => {
                ensure!(!value.is_empty(), "token_required");
                self.repair_cmd(value, progress)
            }
            "selectPrimary" => self.select_primary(value),
            "revoke" => {
                ensure!(!value.is_empty(), "invalid_request");
                self.revoke_cmd(value)
            }
            "recover" => {
                ensure!(!value.is_empty(), "token_required");
                self.recover_cmd(value)
            }
            "previewRetention" => {
                let days: u32 = value.parse().map_err(|_| anyhow!("invalid_request"))?;
                self.preview_retention_limits(days, self.settings.retention_count)
            }
            "previewRetentionCount" => {
                let count: u32 = value.parse().map_err(|_| anyhow!("invalid_request"))?;
                self.preview_retention_limits(self.settings.retention, count)
            }
            "previewDeleteBackup" => {
                ensure!(!value.is_empty(), "invalid_request");
                self.preview_delete_backup(value)
            }
            "deleteBackup" => {
                ensure!(!value.is_empty(), "token_required");
                self.delete_backup(value)
            }
            "retention" => {
                ensure!(!value.is_empty(), "token_required");
                self.confirm_retention(value)
            }
            "language" => {
                ensure!(matches!(value, "system" | "en" | "zh"), "invalid_request");
                self.set_language(value)
            }
            "enableWrites" => {
                ensure!(value == "yes", "invalid_request");
                ensure!(cfg!(target_os = "macos"), "unsupported_action");
                self.enable_writes()
            }
            "autostart" => {
                let enabled = match value {
                    "true" => true,
                    "false" => false,
                    _ => bail!("invalid_request"),
                };
                self.set_autostart(enabled)
            }
            "setHome" => self.set_directory(true, value),
            "setCc" => self.set_directory(false, value),
            "confirmPaths" => self.confirm_paths(value),
            "resetPaths" => {
                ensure!(value.is_empty(), "invalid_request");
                self.reset_paths()
            }
            "pickHome" | "pickCc" => bail!("unsupported_action"),
            _ => bail!("unsupported_action"),
        }
    }

    fn tick_once(&mut self, progress: &dyn Fn(usize, usize)) {
        self.last_retention_deleted = None;
        if self.preview.as_ref().is_some_and(Preview::expired) {
            self.restore_view();
            self.error = None;
            self.message = "preview_expired".into();
            self.sync_snapshot();
            return;
        }
        if self.paths.is_none() {
            match self.detect_env() {
                Ok(env) => {
                    if let Some(primary) = self.settings.primary.clone() {
                        if let Ok(observed) = derive_observed(
                            &self.settings,
                            env,
                            &primary,
                            self.settings.follow_archived,
                        ) {
                            self.observed = Some(observed);
                        }
                    }
                }
                Err(error) => {
                    let code = safe_error(&error);
                    let _ = self.poll_backup();
                    if self.settings.primary.is_some() && !self.settings.paused && self.writable() {
                        self.retry_error(&code);
                    } else if self.settings.primary.is_some() {
                        self.error = Some(code);
                        self.sync_snapshot();
                    } else {
                        self.message = code;
                        self.sync_snapshot();
                    }
                    return;
                }
            }
        }
        if self
            .backup_checked
            .is_none_or(|at| at.elapsed() >= BACKUP_POLL)
        {
            if let Err(error) = self.poll_backup() {
                self.write_failed(error);
                return;
            }
        }
        if !self.recovery_pending() && self.preview.is_none() {
            if self.settings.paused || !self.writable() || self.settings.primary.is_none() {
                // A preview/cancel can replace the observation between identical
                // input snapshots. Re-read the current route, caching only the provider list.
                let prior = (self.observed.take(), std::mem::take(&mut self.stats));
                self.refresh_observed(Some(prior));
                self.sync_snapshot();
                return;
            }
            if self.retry_at.is_some_and(|at| Instant::now() < at) {
                let released = self.error.is_none()
                    && !self.stats.held.is_empty()
                    && self.paths.as_ref().is_some_and(|paths| {
                        planner::busy(paths).is_ok_and(|held| !self.stats.held.is_subset(&held))
                    });
                if !released {
                    return;
                }
                self.retry_at = None;
                self.audit_due = None;
                self.last_mark = None;
            }
            let now = Instant::now();
            let mark = match self.probe_mark() {
                Ok(mark) => mark,
                Err(error) => {
                    let code = safe_error(&error);
                    self.retry_error(&code);
                    return;
                }
            };
            let due = self.audit_due.is_none_or(|at| now >= at);
            if self.last_mark.as_deref() == Some(mark.as_str()) && !due {
                self.stable_mark = None;
                self.stable_since = None;
                if self.error.is_some() {
                    self.error = None;
                    self.sync_snapshot();
                }
                return;
            }
            if self.stable_mark.as_deref() != Some(mark.as_str()) {
                self.stable_mark = Some(mark);
                self.stable_since = Some(now);
                return;
            }
            if self
                .stable_since
                .is_none_or(|at| now.saturating_duration_since(at) < STABLE_DELAY)
            {
                return;
            }
            let wanted = mark.clone();
            self.stable_mark = None;
            self.stable_since = None;
            self.error = None;
            if let Err(error) = self.background(&wanted, progress) {
                let code = safe_error(&error);
                self.retry_error(&code);
            }
            return;
        }
        self.sync_snapshot();
    }
    fn probe_mark(&mut self) -> Result<String> {
        let env = self.detect_env()?;
        let primary = self
            .settings
            .primary
            .clone()
            .ok_or_else(|| anyhow!("primary_required"))?;
        let observed =
            derive_observed(&self.settings, env, &primary, self.settings.follow_archived)?;
        let mark = self.input_mark(&observed);
        self.observed = Some(observed);
        Ok(mark)
    }

    fn retry_error(&mut self, code: &str) {
        if code == "primary_required" && self.settings.primary.is_none() {
            self.error = None;
            self.message = code.to_owned();
            self.sync_snapshot();
            return;
        }
        self.error = Some(code.to_owned());
        let at = Instant::now() + RETRY_DELAY;
        self.retry_at = Some(at);
        self.audit_due = Some(at);
        self.last_mark = None;
        self.stable_mark = None;
        self.stable_since = None;
        self.sync_snapshot();
    }

    fn force_pause(&mut self) {
        self.restore_view();
        self.last_mark = None;
        self.stable_mark = None;
        self.stable_since = None;
        self.audit_due = None;
        self.retry_at = None;
        if !self.settings.paused {
            let mut next = self.settings.clone();
            next.paused = true;
            let _ = state::save(&self.app_dir, &next);
            self.settings = next;
        }
    }

    fn write_failed(&mut self, error: anyhow::Error) {
        let code = safe_error(&error);
        self.force_pause();
        self.error = Some(code);
        let _ = self.poll_backup();
        self.sync_snapshot();
    }

    fn writable(&self) -> bool {
        !cfg!(target_os = "macos") || self.settings.mac_writes
    }
    fn trusted(&self, observed: &Observed) -> bool {
        observed
            .api
            .as_deref()
            .is_none_or(|k| self.settings.provider_allowed(k))
            && self
                .settings
                .trusts
                .iter()
                .any(|t| t.id == observed.trust && t.api == observed.api)
    }
    fn recovery_pending(&self) -> bool {
        !self.backup.token.is_empty() || is_recovery(&self.backup.recovery)
    }

    fn poll_backup(&mut self) -> Result<()> {
        let paths = self.paths.clone().unwrap_or_else(|| self.default_paths());
        self.backup_checked = Some(Instant::now());
        let (days, count) = match self.preview.as_ref().map(|preview| &preview.kind) {
            Some(Kind::Retention { days, count }) => (*days, *count),
            _ => (self.settings.retention, self.settings.retention_count),
        };
        let info = match storage::inspect_limits(Store::new(&paths, &self.app_dir), days, count) {
            Ok(info) => info,
            Err(error) => {
                let code = safe_error(&error);
                self.backup = BackupInfo::default();
                self.backup_error = Some(code.clone());
                return Err(anyhow!(code));
            }
        };
        if !info.token.is_empty() || is_recovery(&info.recovery) {
            self.restore_view();
            self.stats = Counts {
                files: info.files as u64,
                rows: info.rows as u64,
                ..Counts::default()
            };
            self.retry_at = None;
            self.audit_due = None;
        }
        self.backup = info;
        self.backup_error = None;
        Ok(())
    }

    fn refresh_known_providers(&mut self, cc_dir: &Path) {
        let stamp = provider_db_stamp(cc_dir);
        if stamp.is_some() && self.known_providers_stamp == stamp && self.inventory.readable {
            return;
        }
        self.inventory = environment::provider_inventory(cc_dir);
        self.managed_stamp = None;
        self.known_providers_stamp = stamp;
    }

    // Display-only changes must never enter input_mark or trigger a sync.
    fn update_trusted_profiles(&mut self) {
        let Some(env) = &self.last_env else {
            return;
        };
        if self.preview.is_some()
            || self.recovery_pending()
            || self.settings.trusts.is_empty()
            || self.paths.as_ref() != Some(&env.paths)
            || !self
                .inventory
                .records
                .iter()
                .any(|p| p.managed_account_id.is_some())
        {
            return;
        }
        let Ok(paths) = CanonicalPaths::from_paths(&env.paths) else {
            return;
        };
        if self.settings.directory_scope.as_deref() != Some(paths.scope().as_str()) {
            return;
        }

        let profiles: BTreeMap<_, _> = self
            .inventory
            .records
            .iter()
            .filter_map(|p| p.managed_account_id.as_ref())
            .filter_map(|id| Some((id.clone(), self.managed.verified.get(id)?.clone())))
            .collect();
        if profiles.is_empty() {
            return;
        }
        // A label narrows the search only. Ambiguous labels are never imported.
        let mut by_label = HashMap::new();
        for (id, row) in &profiles {
            by_label
                .entry(account_label(&row.identity))
                .and_modify(|v| *v = None)
                .or_insert(Some((id, row)));
        }
        let mut next = self.settings.clone();
        for trust in &self.settings.trusts {
            let Some((kind, _, primary, active, rule)) = parse_legacy_trust_title(&trust.title)
            else {
                continue;
            };
            let Some(&(id, profile)) = by_label.get(&active).and_then(Option::as_ref) else {
                continue;
            };
            let primary = self
                .settings
                .primary
                .iter()
                .chain(self.settings.display_profiles.iter().map(|p| &p.identity))
                .find(|identity| account_label(identity) == primary)
                .or_else(|| by_label.get(&primary)?.as_ref().map(|(_, p)| &p.identity));
            let Some(primary) = primary else {
                continue;
            };
            let target = Target {
                primary: primary.clone(),
                active: profile.identity.clone(),
                follow_archived: rule == "follow",
                provider: kind,
            };
            if !self.inventory.records.iter().any(|p| {
                p.provider == target.provider
                    && (p.provider == "custom" || p.managed_account_id.as_ref() == Some(id))
                    && trust_id_with_canonical(
                        &paths,
                        &p.provider,
                        &p.provider_id,
                        &p.endpoint,
                        &target,
                    ) == trust.id
            }) {
                continue;
            }

            let mut candidate = profile.clone();
            if env.login.as_ref() == Some(&profile.identity) {
                candidate =
                    SeenProfile::from_env(env, std::slice::from_ref(profile)).unwrap_or(candidate);
            }
            let candidate = candidate.with_fallback(&self.settings.display_profiles);
            if candidate.name.is_empty() && candidate.email.is_empty() {
                continue;
            }
            if !next.display_profiles.contains(&candidate) {
                next.remember(candidate);
            }
        }
        if next.display_profiles != self.settings.display_profiles
            && state::save(&self.app_dir, &next).is_ok()
        {
            self.settings = next;
            self.sync_snapshot();
        }
    }

    // Before directory scopes existed, only a matching trust ID proves where
    // an existing binding belongs. A provider need not be the current one.
    fn legacy_scope_matches(&self, paths: &CanonicalPaths, env: &Environment) -> bool {
        let Some(primary) = self.settings.primary.as_ref() else {
            return false;
        };
        let ids: BTreeSet<_> = self.settings.trusts.iter().map(|t| t.id.as_str()).collect();
        self.inventory.records.iter().any(|provider| {
            [
                Some(primary),
                self.settings.last.as_ref(),
                env.login.as_ref(),
            ]
            .into_iter()
            .flatten()
            .any(|active| {
                let target = Target {
                    provider: provider.provider.clone(),
                    primary: primary.clone(),
                    active: active.clone(),
                    follow_archived: self.settings.follow_archived,
                };
                ids.contains(
                    trust_id_with_canonical(
                        paths,
                        &provider.provider,
                        &provider.provider_id,
                        &provider.endpoint,
                        &target,
                    )
                    .as_str(),
                )
            })
        })
    }

    fn clear_directory_view(&mut self) {
        self.invalidate_destination();
        self.seen_profiles.clear();
        self.paths = None;
        self.backup = BackupInfo::default();
        self.backup_error = None;
        self.backup_checked = None;
        self.error = None;
        self.audit_due = None;
        self.retry_at = None;
    }

    fn detect_env(&mut self) -> Result<Environment> {
        let env = self.detect_env_ro()?;
        let new_paths = self.paths.as_ref() != Some(&env.paths);
        let login_changed = env.login.is_some() && env.login != self.settings.last;
        let profile = SeenProfile::from_env(&env, &self.settings.display_profiles).filter(|p| {
            !self.settings.display_profiles.contains(p)
                && self.settings.has_display_target(&p.identity)
        });
        if new_paths || login_changed || self.login_save_pending || profile.is_some() {
            let mut next = self.settings.clone();
            let mut reset = false;
            if new_paths {
                let canonical = CanonicalPaths::from_paths(&env.paths)?;
                let scope = canonical.scope();
                reset = match next.directory_scope.as_ref() {
                    Some(old) => *old != scope,
                    None if next.primary.is_some() => {
                        self.refresh_known_providers(&env.paths.cc);
                        !self.legacy_scope_matches(&canonical, &env)
                    }
                    None => true,
                };
                if reset {
                    next.reset_context();
                }
                next.directory_scope = Some(scope);
            }
            // A verified login seen while paused must be the same fallback
            // used by preview, resume and the final pre-write check.
            if let Some(login) = &env.login {
                next.last = Some(login.clone());
            }
            if !reset {
                if let Some(profile) = profile {
                    next.remember(profile);
                }
            }
            if next != self.settings || self.login_save_pending {
                if let Err(error) = state::save(&self.app_dir, &next) {
                    self.settings.paused = true;
                    if !reset {
                        // Keep the verified identity even if the next check sees only
                        // an API key. Retry persisting the pause and login together.
                        self.settings.last = next.last;
                        self.login_save_pending = true;
                    }
                    self.invalidate_destination();
                    return Err(error);
                }
                self.settings = next;
                self.login_save_pending = false;
                if self.error.as_deref() == Some("settings_write_failed") {
                    self.error = None;
                }
            }
            if new_paths {
                if reset {
                    self.clear_directory_view();
                    self.message = "primary_required".into();
                }
                self.paths = Some(env.paths.clone());
                self.poll_backup()?;
            }
        }
        self.refresh_known_providers(&env.paths.cc);
        if new_paths || self.last_env.as_ref().and_then(|e| e.login.as_ref()) != env.login.as_ref()
        {
            self.managed_stamp = None;
        }
        self.last_env = Some(env.clone());
        Ok(env)
    }

    fn detect_env_ro(&self) -> Result<Environment> {
        environment::detect(
            &self.user_home,
            self.settings.home.as_deref(),
            self.settings.cc.as_deref(),
        )
        .map_err(|e| anyhow!(safe_error(&e)))
    }

    fn build_trust_items(
        &self,
        observed: Option<&Observed>,
        env: Option<&Environment>,
    ) -> Vec<TrustItem> {
        if self.settings.trusts.is_empty() {
            return Vec::new();
        }
        let mut candidate_identities: Vec<Identity> = Vec::new();
        for id in [
            self.settings.primary.as_ref(),
            self.settings.last.as_ref(),
            env.and_then(|e| e.login.as_ref()),
        ]
        .into_iter()
        .flatten()
        .chain(self.settings.display_profiles.iter().map(|p| &p.identity))
        {
            if !candidate_identities.iter().any(|existing| existing == id) {
                candidate_identities.push(id.clone());
            }
        }
        let paths = observed.map(|o| &o.env.paths).or(self.paths.as_ref());
        let primary = self.settings.primary.as_ref();
        let needs_lookup = self
            .settings
            .trusts
            .iter()
            .any(|item| !observed.is_some_and(|o| o.trust == item.id && o.api == item.api));

        let mut lookup: HashMap<String, (&environment::ProviderRecord, usize, bool)> =
            HashMap::new();
        let primary_label = primary.map(account_label).unwrap_or_default();
        let active_labels: Vec<String> = candidate_identities.iter().map(account_label).collect();
        if needs_lookup && !self.inventory.records.is_empty() {
            if let (Some(paths), Some(primary)) = (paths, primary) {
                if let Ok(canonical) = CanonicalPaths::from_paths(paths) {
                    let scope = canonical.scope();
                    let wanted: HashMap<_, _> = self
                        .settings
                        .trusts
                        .iter()
                        .map(|item| (item.id.as_str(), item.api.as_deref()))
                        .collect();
                    for rec in &self.inventory.records {
                        let key = permissions::row_key(&scope, rec);
                        if rec.provider == "custom" && key.is_none() {
                            continue;
                        }
                        for (idx, active) in candidate_identities.iter().enumerate() {
                            for follow in [false, true] {
                                let candidate_target = Target {
                                    provider: rec.provider.clone(),
                                    primary: primary.clone(),
                                    active: active.clone(),
                                    follow_archived: follow,
                                };
                                let tid = trust_id_with_canonical(
                                    &canonical,
                                    &rec.provider,
                                    &rec.provider_id,
                                    &rec.endpoint,
                                    &candidate_target,
                                );
                                if wanted.get(tid.as_str()) == Some(&key.as_deref()) {
                                    lookup.entry(tid).or_insert((rec, idx, follow));
                                }
                            }
                        }
                    }
                }
            }
        }

        self.settings
            .trusts
            .iter()
            .map(|item| {
                let is_current = observed.is_some_and(|o| o.trust == item.id && o.api == item.api);
                if let Some(o) = observed.filter(|o| o.trust == item.id && o.api == item.api) {
                    let provider_name = if o.env.provider == "openai" {
                        "OpenAI".to_owned()
                    } else {
                        o.env.provider_name.clone().unwrap_or_default()
                    };
                    let endpoint = if o.env.provider == "openai" {
                        String::new()
                    } else {
                        o.env.endpoint_display.clone()
                    };
                    return TrustItem {
                        transfer_count: item.transfers.len(),
                        id: item.id.clone(),
                        title: String::new(),
                        provider: o.env.provider.clone(),
                        provider_name,
                        endpoint,
                        host: String::new(),
                        primary: account_label(&o.target.primary),
                        active: account_label(&o.target.active),
                        rule: if o.target.follow_archived {
                            "follow"
                        } else {
                            "fixed"
                        }
                        .to_owned(),
                        current: true,
                    };
                }
                if let Some(&(rec, active_idx, follow)) = lookup.get(&item.id) {
                    let provider_name = if rec.provider == "openai" {
                        "OpenAI".to_owned()
                    } else {
                        rec.provider_name.clone().unwrap_or_default()
                    };
                    let endpoint = if rec.provider == "openai" {
                        String::new()
                    } else {
                        rec.endpoint_display.clone()
                    };
                    return TrustItem {
                        transfer_count: item.transfers.len(),
                        id: item.id.clone(),
                        title: String::new(),
                        provider: rec.provider.clone(),
                        provider_name,
                        endpoint,
                        host: String::new(),
                        primary: primary_label.clone(),
                        active: active_labels[active_idx].clone(),
                        rule: if follow { "follow" } else { "fixed" }.to_owned(),
                        current: false,
                    };
                }
                if let Some((provider, host, primary_lbl, active_lbl, rule)) =
                    parse_legacy_trust_title(&item.title)
                {
                    let provider_name = if provider == "openai" {
                        "OpenAI".to_owned()
                    } else {
                        String::new()
                    };
                    TrustItem {
                        transfer_count: item.transfers.len(),
                        id: item.id.clone(),
                        title: String::new(),
                        provider,
                        provider_name,
                        endpoint: String::new(),
                        host,
                        primary: primary_lbl,
                        active: active_lbl,
                        rule,
                        current: is_current,
                    }
                } else {
                    TrustItem {
                        transfer_count: item.transfers.len(),
                        id: item.id.clone(),
                        current: is_current,
                        ..TrustItem::default()
                    }
                }
            })
            .collect()
    }

    fn default_paths(&self) -> Paths {
        let home = self
            .settings
            .home
            .clone()
            .unwrap_or_else(|| self.user_home.join(".codex"));
        let cc = self
            .settings
            .cc
            .clone()
            .unwrap_or_else(|| self.user_home.join(".cc-switch"));
        Paths {
            sqlite: home.clone(),
            home,
            cc,
        }
    }

    fn sync_snapshot(&mut self) {
        let paths = self.paths.clone().unwrap_or_else(|| self.default_paths());
        // A failed route check invalidates the previously displayed destination.
        if self
            .error
            .as_deref()
            .is_some_and(|code| code.starts_with("error.") || code == "target_changed")
        {
            self.observed = None;
            self.last_env = None;
            self.inventory = Default::default();
            self.known_providers_stamp = None;
            self.stats = Counts::default();
            self.last_mark = None;
        }
        let observed = self.observed.as_ref();
        let env = observed.map(|o| &o.env).or(self.last_env.as_ref());
        if let Some(env) = env {
            self.seen_profiles.observe(
                env,
                self.settings.primary.as_ref(),
                self.settings.last.as_ref(),
            );
        }
        let recovery = self.recovery_pending();
        let status = if recovery {
            "recovery"
        } else if self.error.is_some() {
            "error"
        } else if self.preview.is_some() {
            "confirm"
        } else if self.settings.primary.is_none() || observed.is_none() {
            "setup"
        } else if !self.writable() {
            "readonly"
        } else if self.settings.paused {
            "paused"
        } else if !self.stats.transfers.is_empty() || !observed.is_some_and(|o| self.trusted(o)) {
            "waiting"
        } else if self.stats.threads > 0
            || self.stats.archives > 0
            || self.stats.files > 0
            || self.stats.rows > 0
        {
            if self.stats.busy > 0 {
                "waiting"
            } else {
                "ready"
            }
        } else {
            "synced"
        };
        let message = if recovery {
            "recovery_needed".to_owned()
        } else if let Some(error) = &self.error {
            error.clone()
        } else {
            self.message.clone()
        };
        let primary_identity = self
            .preview
            .as_ref()
            .and_then(|p| p.target.as_ref().map(|t| &t.primary))
            .or(self.settings.primary.as_ref());
        let primary = primary_identity.map(account_label).unwrap_or_default();
        let login_identity = if env.is_some_and(|e| e.provider == "openai") {
            env.and_then(|e| e.login.as_ref())
        } else {
            None
        };
        let login = login_identity.map(account_label).unwrap_or_default();
        let active_identity = observed
            .map(|o| &o.target.active)
            .or_else(|| env.and_then(|e| e.login.as_ref()));
        let active = active_identity.map(account_label).unwrap_or_default();
        let trusts = self.build_trust_items(observed, env);
        let mut referenced_ids: BTreeSet<&str> = BTreeSet::new();
        for id in [primary.as_str(), login.as_str(), active.as_str()] {
            if !id.is_empty() {
                referenced_ids.insert(id);
            }
        }
        for item in &trusts {
            if !item.primary.is_empty() {
                referenced_ids.insert(item.primary.as_str());
            }
            if !item.active.is_empty() {
                referenced_ids.insert(item.active.as_str());
            }
        }
        for pair in &self.stats.transfers {
            referenced_ids.insert(&pair.from);
            referenced_ids.insert(&pair.to);
        }
        let profile_paths = env.map(|e| &e.paths).or(self.paths.as_ref());
        let profiles = self.seen_profiles.snapshot_profiles_for(
            profile_paths,
            &referenced_ids,
            &self.settings.display_profiles,
        );
        let provider = env.map(|e| e.provider.clone()).unwrap_or_default();
        let provider_name = env
            .map(|e| {
                if e.provider == "openai" {
                    "OpenAI".to_owned()
                } else {
                    e.provider_name.clone().unwrap_or_default()
                }
            })
            .unwrap_or_default();
        let endpoint = env
            .filter(|e| e.provider == "custom")
            .map(|e| e.endpoint_display.clone())
            .unwrap_or_default();
        let source = observed.map(|o| o.source.clone()).unwrap_or_else(|| {
            if env.is_none() {
                String::new()
            } else if env.is_some_and(|e| e.login.is_some()) {
                "current".into()
            } else if primary_identity.is_some() && self.settings.last.is_none() {
                "primary".into()
            } else {
                String::new()
            }
        });
        let follow = if let Some(preview) = &self.preview {
            preview
                .target
                .as_ref()
                .map(|t| t.follow_archived)
                .unwrap_or(self.settings.follow_archived)
        } else {
            self.settings.follow_archived
        };
        let current_trust = observed.filter(|o| self.trusted(o));
        let mut backup = Backups::from(self.backup.clone());
        if let Some(error) = &self.backup_error {
            backup.error = error.clone();
        }
        backup.deleted = self.last_retention_deleted;
        self.snapshot = Snapshot {
            status: status.into(),
            message,
            language: self.settings.language.clone(),
            mac: cfg!(target_os = "macos"),
            writable: self.writable(),
            paused: self.settings.paused,
            autostart: self.settings.autostart,
            home: display_path(&paths.home),
            cc: display_path(&paths.cc),
            path_change: self.preview.as_ref().and_then(|preview| {
                let Kind::Paths { home, cc } = &preview.kind else {
                    return None;
                };
                let resolved = preview.paths.as_ref();
                Some(PathChange {
                    home: resolved
                        .map(|p| &p.home)
                        .or(home.as_ref())
                        .map(|p| display_path(p))
                        .unwrap_or_default(),
                    cc: resolved
                        .map(|p| &p.cc)
                        .or(cc.as_ref())
                        .map(|p| display_path(p))
                        .unwrap_or_default(),
                    previous_sqlite: display_path(&paths.sqlite),
                    sqlite: resolved
                        .map(|p| display_path(&p.sqlite))
                        .unwrap_or_default(),
                })
            }),
            primary,
            login,
            active,
            profiles,
            catalog: std::mem::take(&mut self.snapshot.catalog),
            provider,
            provider_name,
            endpoint,
            source,
            follow_archived: follow,
            trusted: current_trust.is_some() && self.stats.transfers.is_empty(),
            provider_trusted: env
                .and_then(|e| permissions::active_provider(e).ok().flatten())
                .is_some_and(|k| self.settings.provider_allowed(&k)),
            transfers: self.stats.transfers.clone(),
            current_trust: current_trust.map(|o| o.trust.clone()).unwrap_or_default(),
            threads: self.stats.threads,
            archives: self.stats.archives,
            files: self.stats.files,
            rows: self.stats.rows,
            busy: self.stats.busy,
            busy_titles: self.stats.busy_titles.clone(),
            repairs: self.stats.repairs,
            scan_checked: self.scan_checked,
            scan_busy: self.scan_busy,
            scan_failed: self.scan_failed,
            last_sync: self.settings.last_success.clone(),
            token: self
                .preview
                .as_ref()
                .map(|p| p.token.clone())
                .unwrap_or_default(),
            retention: self.settings.retention,
            retention_count: self.settings.retention_count,
            backup,
            sessions: self.candidates.clone(),
            trusts,
        };
    }

    fn clear_scan(&mut self) {
        self.candidates.clear();
        self.scan_checked = 0;
        self.scan_busy = 0;
        self.scan_failed = 0;
        self.scan_binding = None;
    }

    fn clear_view(&mut self) {
        self.preview = None;
        self.preview_prior = None;
        self.clear_scan();
        self.stable_mark = None;
        self.stable_since = None;
        self.observed = match (self.last_env.clone(), self.settings.primary.clone()) {
            (Some(env), Some(primary)) => {
                derive_observed(&self.settings, env, &primary, self.settings.follow_archived).ok()
            }
            _ => None,
        };
    }

    fn invalidate_destination(&mut self) {
        self.preview = None;
        self.preview_prior = None;
        self.clear_scan();
        self.observed = None;
        self.last_env = None;
        self.inventory = Default::default();
        self.known_providers_stamp = None;
        self.stats = Counts::default();
        self.last_mark = None;
        self.stable_mark = None;
        self.stable_since = None;
    }

    fn restore_view(&mut self) {
        let prior = self.preview_prior.take();
        self.clear_view();
        if let Some((Some(old), stats)) = prior {
            if self.observed.as_ref().is_some_and(|current| {
                same_verified_env(&old.env, &current.env) && old.target == current.target
            }) {
                self.stats = stats;
            }
        }
    }

    fn refresh_observed(&mut self, prior: Option<(Option<Observed>, Counts)>) {
        match self.detect_env() {
            Ok(env) => {
                if self
                    .error
                    .as_deref()
                    .is_some_and(|e| e.starts_with("error.") || e == "target_changed")
                {
                    self.error = None;
                }
                if self.settings.primary.is_none() && self.message.starts_with("error.") {
                    self.message = "primary_required".into();
                }
                if let Some(primary) = self.settings.primary.clone() {
                    let next = derive_observed(
                        &self.settings,
                        env,
                        &primary,
                        self.settings.follow_archived,
                    )
                    .ok();
                    let keep_stats = match (prior, &next) {
                        (Some((Some(old), old_stats)), Some(cur))
                            if same_verified_env(&old.env, &cur.env)
                                && old.target == cur.target =>
                        {
                            Some(old_stats)
                        }
                        _ => None,
                    };
                    self.observed = next;
                    self.stats = keep_stats.unwrap_or_default();
                } else {
                    self.observed = None;
                    self.stats = Counts::default();
                }
            }
            Err(error) => {
                self.invalidate_destination();
                self.error = Some(safe_error(&error));
            }
        }
    }

    fn refresh_cmd(&mut self) -> Result<()> {
        self.clear_view();
        self.stats = Counts::default();
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        if self.recovery_pending() && self.poll_backup().is_ok() && self.recovery_pending() {
            self.message = "recovery_needed".into();
            self.sync_snapshot();
            return Ok(());
        }
        let env = self.detect_env()?;
        self.poll_backup()?;
        if self.recovery_pending() {
            self.message = "recovery_needed".into();
            self.sync_snapshot();
            return Ok(());
        }
        let Some(primary) = self.settings.primary.clone() else {
            self.observed = None;
            self.message = "primary_required".into();
            self.sync_snapshot();
            return Ok(());
        };
        let observed =
            derive_observed(&self.settings, env, &primary, self.settings.follow_archived)?;
        self.observed = Some(observed.clone());
        let plan = build_plan(&observed.env.paths, &observed.target, None)?;
        self.stats = self.sync_counts(&plan, &observed);
        self.message = if !self.stats.transfers.is_empty() {
            "transfer_required"
        } else if self.trusted(&observed) {
            "refreshed"
        } else {
            "target_unconfirmed"
        }
        .into();
        self.sync_snapshot();
        Ok(())
    }

    fn pause_cmd(&mut self) -> Result<()> {
        let mut next = self.settings.clone();
        next.paused = true;
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.restore_view();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "paused".into();
        self.sync_snapshot();
        Ok(())
    }

    fn resume_cmd(&mut self) -> Result<()> {
        ensure!(!self.recovery_pending(), "recovery_needed");
        ensure!(self.writable(), "readonly");
        let env = self.detect_env()?;
        let primary = self
            .settings
            .primary
            .clone()
            .ok_or_else(|| anyhow!("primary_required"))?;
        let observed =
            derive_observed(&self.settings, env, &primary, self.settings.follow_archived)?;
        self.observed = Some(observed.clone());
        if !self.trusted(&observed) {
            self.message = "target_unconfirmed".into();
            self.sync_snapshot();
            return Ok(());
        }
        let plan = build_plan(&observed.env.paths, &observed.target, None)?;
        self.stats = self.sync_counts(&plan, &observed);
        if !self.stats.transfers.is_empty() {
            self.message = "transfer_required".into();
            self.sync_snapshot();
            return Ok(());
        }
        let mut next = self.settings.clone();
        next.paused = false;
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.observed = Some(observed);
        self.restore_view();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "resumed".into();
        self.sync_snapshot();
        Ok(())
    }

    fn begin_preview(
        &mut self,
        kind: Kind,
        follow: bool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<()> {
        ensure!(!self.recovery_pending(), "recovery_needed");
        let scope = self.settings.directory_scope.clone();
        let env = self.detect_env()?;
        ensure!(
            scope.is_none() || scope == self.settings.directory_scope,
            "target_changed"
        );
        ensure!(!self.recovery_pending(), "recovery_needed");
        let primary = if matches!(&kind, Kind::Bind) {
            ensure!(env.provider == "openai", "provider_unconfirmed");
            env.login
                .clone()
                .ok_or_else(|| anyhow!("login_unconfirmed"))?
        } else {
            self.settings
                .primary
                .clone()
                .ok_or_else(|| anyhow!("primary_required"))?
        };
        let observed = derive_observed(&self.settings, env, &primary, follow)?;
        let plan = build_plan_with_progress(&observed.env.paths, &observed.target, None, progress)?;
        let stats = self.sync_counts(&plan, &observed);
        let token = Uuid::new_v4().to_string();
        if self.preview.is_none() {
            self.preview_prior = Some((self.observed.clone(), self.stats.clone()));
        }
        self.clear_scan();
        self.observed = Some(observed.clone());
        self.preview = Some(Preview {
            token,
            issued: Instant::now(),
            kind,
            observed: Some(observed.clone()),
            target: Some(observed.target.clone()),
            plan: Some(plan),
            paths: None,
            expired_ids: vec![],
        });
        self.stats = stats;
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "awaiting_confirmation".into();
        self.sync_snapshot();
        Ok(())
    }

    fn take_preview(&mut self, token: &str, allowed: impl Fn(&Kind) -> bool) -> Result<Preview> {
        ensure!(!token.is_empty(), "token_required");
        ensure!(self.preview.is_some(), "preview_missing");
        if self.preview.as_ref().is_some_and(Preview::expired) {
            self.restore_view();
            bail!("preview_expired");
        }
        ensure!(
            self.preview
                .as_ref()
                .is_some_and(|preview| preview.token == token),
            "token_invalid"
        );
        ensure!(
            self.preview
                .as_ref()
                .is_some_and(|preview| allowed(&preview.kind)),
            "preview_mismatch"
        );
        Ok(self.preview.take().expect("preview checked above"))
    }

    fn cancel_cmd(&mut self) -> Result<()> {
        let prior = self.preview_prior.take();
        self.clear_view();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.refresh_observed(prior);
        if self.error.is_none() {
            self.message = "cancelled".into();
        }
        self.sync_snapshot();
        Ok(())
    }

    fn verify_proposed(&self, expected: &Observed, proposed: &Target) -> Result<()> {
        ensure!(self.writable(), "readonly");
        let env = self.detect_env_ro()?;
        ensure!(same_verified_env(&env, &expected.env), "target_changed");
        let derived = derive_observed(
            &self.settings,
            env,
            &proposed.primary,
            proposed.follow_archived,
        )
        .map_err(|_| anyhow!("target_changed"))?;
        ensure!(derived.target == *proposed, "target_changed");
        Ok(())
    }

    fn verify_current(&self, expected: &Observed, pause_blocks: bool) -> Result<()> {
        ensure!(self.writable(), "readonly");
        if pause_blocks {
            ensure!(!self.settings.paused, "paused");
        }
        let env = self.detect_env_ro()?;
        ensure!(same_verified_env(&env, &expected.env), "target_changed");
        let primary = self
            .settings
            .primary
            .as_ref()
            .ok_or_else(|| anyhow!("target_changed"))?;
        let derived = derive_observed(
            &self.settings,
            env,
            primary,
            expected.target.follow_archived,
        )
        .map_err(|_| anyhow!("target_changed"))?;
        ensure!(
            derived.target == expected.target && self.trusted(&derived),
            "target_changed"
        );
        Ok(())
    }

    fn confirm_cmd(
        &mut self,
        token: &str,
        consent: Consent,
        progress: &dyn Fn(usize, usize),
    ) -> Result<()> {
        let preview = self.take_preview(token, |kind| {
            matches!(kind, Kind::Sync | Kind::Bind | Kind::Rule(_))
        })?;
        self.confirm_apply(preview, consent, progress)
    }

    fn confirm_apply(
        &mut self,
        preview: Preview,
        consent: Consent,
        progress: &dyn Fn(usize, usize),
    ) -> Result<()> {
        match self.confirm_apply_inner(preview, consent, progress) {
            Ok(()) => Ok(()),
            Err(error) => {
                let code = safe_error(&error);
                if code == "target_changed" || code.starts_with("error.") {
                    self.invalidate_destination();
                } else {
                    self.restore_view();
                }
                Err(error)
            }
        }
    }

    fn confirm_apply_inner(
        &mut self,
        preview: Preview,
        consent: Consent,
        progress: &dyn Fn(usize, usize),
    ) -> Result<()> {
        ensure!(self.writable(), "readonly");
        let expected = preview
            .observed
            .as_ref()
            .ok_or_else(|| anyhow!("preview_changed"))?
            .clone();
        let proposed = preview
            .target
            .as_ref()
            .ok_or_else(|| anyhow!("preview_changed"))?
            .clone();
        let expected_plan = preview
            .plan
            .as_ref()
            .ok_or_else(|| anyhow!("preview_changed"))?
            .clone();
        let expected_total = expected_plan.write_total();
        if expected_total > 0 && consent != Consent::Ownership {
            progress(0, expected_total);
        }
        let env = self.detect_env()?;
        ensure!(same_verified_env(&env, &expected.env), "target_changed");
        let observed = derive_observed(
            &self.settings,
            env.clone(),
            &proposed.primary,
            proposed.follow_archived,
        )?;
        ensure!(observed.target == proposed, "target_changed");
        let plan = build_plan(&observed.env.paths, &proposed, None)?;
        ensure!(plan == expected_plan, "preview_changed");
        let mut next = self.approved_settings(&plan, &observed, consent)?;
        let total = if consent == Consent::Ownership {
            0
        } else {
            plan.write_total()
        };
        self.poll_backup()?;
        ensure!(!self.recovery_pending(), "recovery_needed");
        if consent == Consent::Ownership {
            self.verify_proposed(&expected, &proposed)?;
        } else if !plan.files.is_empty() || !plan.rows.is_empty() {
            self.working(&plan);
            let applied = {
                let paths = observed.env.paths.clone();
                let target = proposed.clone();
                let expected_env = expected.clone();
                let check = || -> Result<()> { self.verify_proposed(&expected_env, &target) };
                storage::apply_with_progress(
                    Store::new(&paths, &self.app_dir),
                    &target,
                    &plan,
                    None,
                    &check,
                    progress,
                )
            };
            if let Err(error) = applied {
                let code = safe_error(&error);
                if !transient_sync_error(&code) {
                    self.force_pause();
                }
                return Err(anyhow!(code));
            }
        }
        if let Some(profile) = SeenProfile::from_env(&env, &next.display_profiles).or_else(|| {
            self.seen_profiles
                .find(&env.paths, &proposed.active)
                .cloned()
        }) {
            next.remember(profile);
        }
        if state::save(&self.app_dir, &next).is_err() {
            self.force_pause();
            if total > 0 {
                bail!("settings_after_sync");
            }
            return Err(anyhow!("settings_write_failed"));
        }
        self.settings = next;
        self.observed = Some(observed.clone());
        self.error = None;
        self.clear_view();
        if consent == Consent::Ownership {
            self.last_mark = None;
            self.message = "ownership_saved".into();
            self.sync_snapshot();
            return Ok(());
        }
        let result = self.after_apply(&observed.env.paths, &proposed, !plan.deferred.is_empty());
        if result.is_ok() && total > 0 && !self.recovery_pending() {
            progress(total, total);
        }
        result
    }

    fn repair_cmd(&mut self, token: &str, progress: &dyn Fn(usize, usize)) -> Result<()> {
        let preview = self.take_preview(token, |kind| matches!(kind, Kind::Repair(_)))?;
        match self.repair_cmd_inner(preview, progress) {
            Ok(()) => Ok(()),
            Err(error) => {
                let code = safe_error(&error);
                if code == "target_changed" || code.starts_with("error.") {
                    self.invalidate_destination();
                } else {
                    self.restore_view();
                }
                Err(error)
            }
        }
    }

    fn repair_cmd_inner(
        &mut self,
        preview: Preview,
        progress: &dyn Fn(usize, usize),
    ) -> Result<()> {
        let Kind::Repair(ids) = preview.kind else {
            bail!("preview_mismatch")
        };
        progress(0, ids.len());
        let expected = preview.observed.ok_or_else(|| anyhow!("preview_changed"))?;
        let expected_plan = preview.plan.ok_or_else(|| anyhow!("preview_changed"))?;
        ensure!(self.writable(), "readonly");
        let env = self.detect_env()?;
        ensure!(same_verified_env(&env, &expected.env), "target_changed");
        let primary = self
            .settings
            .primary
            .clone()
            .ok_or_else(|| anyhow!("primary_required"))?;
        let observed =
            derive_observed(&self.settings, env, &primary, self.settings.follow_archived)?;
        ensure!(
            observed.target == expected.target && self.trusted(&observed),
            "target_changed"
        );
        self.poll_backup()?;
        ensure!(!self.recovery_pending(), "recovery_needed");
        let plan = repair_plan(&observed.env.paths, &observed.target, &ids)?;
        // An empty preview is a normal result, never permission to write.
        ensure!(plan.repairs > 0, "no_repairs");
        ensure!(plan == expected_plan, "preview_changed");
        drop(expected_plan);
        self.working(&plan);
        let applied = storage::apply_with_progress(
            Store::new(&observed.env.paths, &self.app_dir),
            &observed.target,
            &plan,
            Some(&ids),
            &|| self.verify_current(&observed, false),
            progress,
        );
        if let Err(error) = applied {
            let code = safe_error(&error);
            self.force_pause();
            return Err(anyhow!(code));
        }
        let mut next = self.settings.clone();
        next.last_success = now_text();
        if state::save(&self.app_dir, &next).is_err() {
            self.force_pause();
            bail!("settings_after_repair");
        }
        let cleanup_paths = observed.env.paths.clone();
        self.settings = next;
        self.observed = Some(observed);
        self.clear_view();
        self.stats = Counts::default();
        self.error = None;
        self.last_mark = None;
        self.audit_due = Some(Instant::now() + AUDIT_DELAY);
        self.retry_at = None;
        self.message = "repaired".into();
        self.poll_backup()?;
        self.auto_cleanup(&cleanup_paths)?;
        self.sync_snapshot();
        progress(ids.len(), ids.len());
        Ok(())
    }

    fn preview_retention_limits(&mut self, days: u32, count: u32) -> Result<()> {
        ensure!(matches!(days, 0 | 7 | 30 | 90), "invalid_request");
        ensure!(
            matches!(count, 0 | 1 | 3 | 5 | 10 | 20 | 50 | 100),
            "invalid_request"
        );
        ensure!(!self.recovery_pending(), "recovery_needed");
        let scope = self.settings.directory_scope.clone();
        let env = self.detect_env()?;
        ensure!(scope == self.settings.directory_scope, "target_changed");
        let info = match storage::inspect_limits(Store::new(&env.paths, &self.app_dir), days, count)
        {
            Ok(info) => {
                self.backup_error = None;
                info
            }
            Err(error) => {
                let code = safe_error(&error);
                self.backup = BackupInfo::default();
                self.backup_error = Some(code.clone());
                return Err(anyhow!(code));
            }
        };
        self.backup = info.clone();
        ensure!(!self.recovery_pending(), "recovery_needed");
        let token = Uuid::new_v4().to_string();
        if self.preview.is_none() {
            self.preview_prior = Some((self.observed.clone(), self.stats.clone()));
        }
        self.observed = self
            .preview_prior
            .as_ref()
            .and_then(|(observed, _)| observed.clone());
        self.clear_scan();
        self.preview = Some(Preview {
            token,
            issued: Instant::now(),
            kind: Kind::Retention { days, count },
            observed: None,
            target: None,
            plan: None,
            paths: Some(env.paths),
            expired_ids: info.expired_ids,
        });
        self.stats = Counts::default();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "awaiting_confirmation".into();
        self.sync_snapshot();
        Ok(())
    }

    fn confirm_retention(&mut self, token: &str) -> Result<()> {
        let preview = self.take_preview(token, |kind| matches!(kind, Kind::Retention { .. }))?;
        match self.confirm_retention_inner(preview) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.restore_view();
                Err(error)
            }
        }
    }

    fn confirm_retention_inner(&mut self, preview: Preview) -> Result<()> {
        let Kind::Retention { days, count } = preview.kind else {
            bail!("preview_mismatch")
        };
        let paths = preview.paths.ok_or_else(|| anyhow!("preview_changed"))?;
        let env = self.detect_env()?;
        ensure!(env.paths == paths, "preview_changed");
        let info = match storage::inspect_limits(Store::new(&paths, &self.app_dir), days, count) {
            Ok(info) => {
                self.backup_error = None;
                info
            }
            Err(error) => {
                let code = safe_error(&error);
                self.backup = BackupInfo::default();
                self.backup_error = Some(code.clone());
                return Err(anyhow!(code));
            }
        };
        self.backup = info.clone();
        ensure!(
            info.token.is_empty() && !is_recovery(&info.recovery),
            "recovery_needed"
        );
        ensure!(info.expired_ids == preview.expired_ids, "preview_changed");
        let deleted = if days > 0 || count > 0 {
            ensure!(self.writable(), "readonly");
            match storage::cleanup_checked(
                Store::new(&paths, &self.app_dir),
                days,
                count,
                Some(&preview.expired_ids),
            ) {
                Ok(deleted) => deleted,
                Err(error) => {
                    let code = safe_error(&error);
                    self.force_pause();
                    return Err(anyhow!(code));
                }
            }
        } else {
            0
        };
        let mut next = self.settings.clone();
        next.retention = days;
        next.retention_count = count;
        if let Err(error) = state::save(&self.app_dir, &next) {
            if deleted > 0 {
                // The old rule is still active, but the completed deletions cannot be rolled back.
                bail!("retention_save_after_delete");
            }
            return Err(error);
        }
        self.settings = next;
        self.backup = storage::inspect_limits(Store::new(&paths, &self.app_dir), days, count)
            .map_err(|e| anyhow!(safe_error(&e)))?;
        self.backup_error = None;
        self.last_retention_deleted = Some(deleted);
        self.restore_view();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "retention_updated".into();
        self.sync_snapshot();
        Ok(())
    }

    fn preview_delete_backup(&mut self, id: &str) -> Result<()> {
        ensure!(self.writable(), "readonly");
        ensure!(!self.recovery_pending(), "recovery_needed");
        ensure!(self.backup_error.is_none(), "backup_unavailable");
        ensure!(!id.is_empty(), "invalid_request");
        let paths = self
            .paths
            .clone()
            .ok_or_else(|| anyhow!("environment_unavailable"))?;
        let position = self
            .backup
            .entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| anyhow!("backup_invalid"))?;
        ensure!(position > 0, "backup_invalid");
        let token = Uuid::new_v4().to_string();
        if self.preview.is_none() {
            self.preview_prior = Some((self.observed.clone(), self.stats.clone()));
        }
        self.clear_scan();
        self.preview = Some(Preview {
            token,
            issued: Instant::now(),
            kind: Kind::DeleteBackup(self.backup.entries[position].clone()),
            observed: None,
            target: None,
            plan: None,
            paths: Some(paths),
            expired_ids: vec![],
        });
        self.stats = Counts::default();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "awaiting_confirmation".into();
        self.sync_snapshot();
        Ok(())
    }

    fn delete_backup(&mut self, token: &str) -> Result<()> {
        let preview = self.take_preview(token, |kind| matches!(kind, Kind::DeleteBackup(_)))?;
        match self.delete_backup_inner(preview) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.restore_view();
                Err(error)
            }
        }
    }

    fn delete_backup_inner(&mut self, preview: Preview) -> Result<()> {
        let Kind::DeleteBackup(entry) = preview.kind else {
            bail!("preview_mismatch")
        };
        let paths = preview.paths.ok_or_else(|| anyhow!("preview_changed"))?;
        ensure!(self.writable(), "readonly");
        let env = self.detect_env()?;
        ensure!(env.paths == paths, "preview_changed");
        self.poll_backup()?;
        ensure!(!self.recovery_pending(), "recovery_needed");
        ensure!(
            self.backup
                .entries
                .iter()
                .skip(1)
                .any(|item| *item == entry),
            "preview_changed"
        );
        storage::remove_completed(Store::new(&paths, &self.app_dir), &entry.id)?;
        self.poll_backup()?;
        self.restore_view();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "backup_deleted".into();
        self.sync_snapshot();
        Ok(())
    }

    fn preview_repair(&mut self, value: &str) -> Result<()> {
        ensure!(!self.recovery_pending(), "recovery_needed");
        ensure!(self.writable(), "readonly");
        ensure!(self.preview.is_none(), "preview_changed");
        let ids = parse_repair_ids(value)?;
        let expected_hits: BTreeMap<String, usize> = self
            .candidates
            .iter()
            .filter(|candidate| ids.contains(&candidate.id))
            .map(|candidate| (candidate.id.clone(), candidate.hits))
            .collect();
        ensure!(
            expected_hits.len() == ids.len() && expected_hits.values().all(|hits| *hits > 0),
            "invalid_request"
        );
        let env = self.detect_env()?;
        let primary = self
            .settings
            .primary
            .clone()
            .ok_or_else(|| anyhow!("primary_required"))?;
        let observed =
            derive_observed(&self.settings, env, &primary, self.settings.follow_archived)?;
        ensure!(
            self.scan_binding.as_ref().is_some_and(|(target, trust)| {
                target == &observed.target && trust == &observed.trust
            }),
            "preview_changed"
        );
        ensure!(self.trusted(&observed), "target_unconfirmed");
        let plan = repair_plan(&observed.env.paths, &observed.target, &ids)?;
        if plan.repairs > 0 {
            ensure!(plan.repair_hits == expected_hits, "preview_changed");
        }
        let stats = Counts::from_plan(&plan);
        let token = Uuid::new_v4().to_string();
        self.preview_prior = Some((self.observed.clone(), self.stats.clone()));
        self.clear_scan();
        self.observed = Some(observed.clone());
        self.preview = Some(Preview {
            token,
            issued: Instant::now(),
            kind: Kind::Repair(ids),
            observed: Some(observed.clone()),
            target: Some(observed.target),
            plan: Some(plan),
            paths: None,
            expired_ids: vec![],
        });
        self.stats = stats;
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "awaiting_confirmation".into();
        self.sync_snapshot();
        Ok(())
    }

    fn revoke_cmd(&mut self, id: &str) -> Result<()> {
        let mut next = self.settings.clone();
        let before = next.trusts.len();
        next.trusts.retain(|item| item.id != id);
        ensure!(next.trusts.len() != before, "trust_not_found");
        next.prune_profiles();
        if self.observed.as_ref().is_some_and(|o| o.trust == id) {
            next.paused = true;
        }
        state::save(&self.app_dir, &next)?;
        self.seen_profiles.entries.retain(|p| {
            !self
                .settings
                .display_profiles
                .iter()
                .any(|saved| saved.identity == p.identity)
                || next.has_display_target(&p.identity)
        });
        self.settings = next;
        self.restore_view();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "revoked".into();
        self.sync_snapshot();
        Ok(())
    }

    fn recover_cmd(&mut self, token: &str) -> Result<()> {
        ensure!(!token.is_empty(), "token_required");
        ensure!(self.writable(), "readonly");
        let paths = self
            .paths
            .clone()
            .ok_or_else(|| anyhow!("environment_unavailable"))?;
        ensure!(self.backup.token == token, "recovery_invalid");
        // The pending manifest blocks automatic work until recovery completes.
        // Persist its replacement guard first, including on a failed save retry.
        self.settings.paused = true;
        state::save(&self.app_dir, &self.settings)?;
        storage::recover(Store::new(&paths, &self.app_dir), token)
            .map_err(|e| anyhow!(safe_error(&e)))?;
        self.poll_backup()?;
        ensure!(!self.recovery_pending(), "recovery_incomplete");
        self.clear_view();
        self.stats = Counts::default();
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.retry_at = None;
        self.message = "recovered".into();
        self.sync_snapshot();
        Ok(())
    }

    fn checked_directory(home: bool, path: &Path) -> Result<PathBuf> {
        ensure!(path.is_absolute(), "path_not_absolute");
        ensure!(
            fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !crate::redirected(&m)),
            "path_invalid"
        );
        let required = if home { "config.toml" } else { "cc-switch.db" };
        ensure!(
            path.join(required).is_file(),
            if home {
                "codex_path_invalid"
            } else {
                "cc_path_invalid"
            }
        );
        let path = fs::canonicalize(path).map_err(|_| anyhow!("path_invalid"))?;
        ensure!(path.to_str().is_some(), "path_invalid");
        Ok(path)
    }

    fn set_directory(&mut self, home: bool, value: &str) -> Result<()> {
        ensure!(!value.is_empty() && value.len() <= 8192, "path_invalid");
        let path = Self::checked_directory(home, Path::new(value))?;
        let mut next = self.settings.clone();
        if home {
            next.home = Some(path);
        } else {
            next.cc = Some(path);
        }
        self.preview_paths(next)
    }

    fn reset_paths(&mut self) -> Result<()> {
        let mut next = self.settings.clone();
        next.home = None;
        next.cc = None;
        self.preview_paths(next)
    }

    fn proposed_paths(&self, next: &state::Settings) -> Result<Option<Paths>> {
        let detected =
            environment::detect(&self.user_home, next.home.as_deref(), next.cc.as_deref());
        if self.settings.primary.is_some() {
            let env = detected.as_ref().map_err(|e| anyhow!(safe_error(e)))?;
            open_ro(&env.paths)?;
        }
        // During initial setup the second folder may still need to be selected.
        Ok(detected.ok().map(|env| env.paths))
    }

    fn preview_paths(&mut self, next: state::Settings) -> Result<()> {
        ensure!(self.preview.is_none(), "preview_changed");
        if self.settings.home == next.home && self.settings.cc == next.cc {
            return self.refresh_cmd();
        }
        let paths = self.proposed_paths(&next)?;
        if paths.is_some() && self.paths == paths {
            state::save(&self.app_dir, &next)?;
            self.settings = next;
            return self.refresh_cmd();
        }
        self.preview_prior = Some((self.observed.clone(), self.stats.clone()));
        self.preview = Some(Preview {
            token: Uuid::new_v4().to_string(),
            issued: Instant::now(),
            kind: Kind::Paths {
                home: next.home,
                cc: next.cc,
            },
            observed: None,
            target: None,
            plan: None,
            paths,
            expired_ids: Vec::new(),
        });
        self.message = "awaiting_confirmation".into();
        self.sync_snapshot();
        Ok(())
    }

    fn confirm_paths(&mut self, token: &str) -> Result<()> {
        let preview = self.take_preview(token, |kind| matches!(kind, Kind::Paths { .. }))?;
        let Kind::Paths { home, cc } = preview.kind else {
            unreachable!()
        };
        // Even during setup, a selected folder must still be the one reviewed.
        for (is_home, path, old) in [
            (true, &home, &self.settings.home),
            (false, &cc, &self.settings.cc),
        ] {
            if let Some(path) = path.as_ref().filter(|_| path != old) {
                ensure!(
                    Self::checked_directory(is_home, path)? == *path,
                    "preview_changed"
                );
            }
        }
        let mut next = self.settings.clone();
        next.home = home;
        next.cc = cc;
        ensure!(
            self.proposed_paths(&next)? == preview.paths,
            "preview_changed"
        );
        next.reset_context();
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.clear_directory_view();
        self.refresh_cmd()?;
        if self.error.is_none() && !self.recovery_pending() {
            self.message = "paths_reset".into();
            self.sync_snapshot();
        }
        Ok(())
    }

    fn sessions_cmd(&mut self, progress: &dyn Fn(usize, usize)) -> Result<()> {
        self.clear_scan();
        ensure!(!self.recovery_pending(), "recovery_needed");
        ensure!(self.writable(), "readonly");
        let env = self.detect_env()?;
        let paths = env.paths.clone();
        self.poll_backup()?;
        ensure!(!self.recovery_pending(), "recovery_needed");
        let primary = self
            .settings
            .primary
            .clone()
            .ok_or_else(|| anyhow!("primary_required"))?;
        let observed =
            derive_observed(&self.settings, env, &primary, self.settings.follow_archived)?;
        let binding = (observed.target.clone(), observed.trust.clone());
        let trusted = self.trusted(&observed);
        self.observed = Some(observed);
        ensure!(trusted, "target_unconfirmed");
        let db = open_ro(&paths)?;
        let busy = planner::busy(&paths).map_err(|_| anyhow!("lock_unavailable"))?;
        let scan = {
            let cancelled = || self.scan_cancelled.as_ref().is_some_and(|check| check());
            planner::scan_repairs(&paths, &db, &busy, &cancelled, progress)
                .map_err(|_| anyhow!("plan_failed"))?
        };
        let Some(scan) = scan else {
            self.error = None;
            self.sync_snapshot();
            return Ok(());
        };
        let matched =
            candidates::list(&db, &paths.home, &scan.hits).map_err(|e| anyhow!(safe_error(&e)))?;
        ensure!(matched.len() == scan.hits.len(), "sessions_unavailable");
        self.candidates = matched;
        self.scan_binding = Some(binding);
        self.scan_checked = scan.checked;
        self.scan_busy = scan.busy;
        self.scan_failed = scan.failed;
        self.error = None;
        self.sync_snapshot();
        Ok(())
    }

    fn set_language(&mut self, value: &str) -> Result<()> {
        let mut next = self.settings.clone();
        next.language = value.into();
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.sync_snapshot();
        Ok(())
    }

    fn set_autostart(&mut self, enabled: bool) -> Result<()> {
        if self.settings.autostart == enabled {
            return Ok(());
        }
        let mut next = self.settings.clone();
        next.autostart = enabled;
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.sync_snapshot();
        Ok(())
    }

    fn enable_writes(&mut self) -> Result<()> {
        let mut next = self.settings.clone();
        next.mac_writes = true;
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.error = None;
        self.last_mark = None;
        self.audit_due = None;
        self.message = "writes_enabled".into();
        self.sync_snapshot();
        Ok(())
    }

    fn input_mark(&self, observed: &Observed) -> String {
        let mut hash = Sha256::new();
        hash.update(b"input-v2\0");
        let env = &observed.env;
        for text in [
            env.provider.as_str(),
            env.provider_id.as_str(),
            env.api_revision.as_str(),
            env.provider_name.as_deref().unwrap_or_default(),
            env.endpoint.as_str(),
            env.managed_account_id.as_deref().unwrap_or_default(),
        ] {
            hash.update(text.as_bytes());
            hash.update([0]);
        }
        if let Some(login) = &env.login {
            hash.update(login.user.as_bytes());
            hash.update([0]);
            hash.update(login.account.as_bytes());
            hash.update([0]);
        } else {
            hash.update([0]);
        }
        for field in [&env.email, &env.name] {
            hash.update(field.as_deref().unwrap_or_default().as_bytes());
            hash.update([0]);
        }
        for path in [&env.paths.home, &env.paths.sqlite, &env.paths.cc] {
            hash.update(path.to_string_lossy().as_bytes());
            hash.update([0]);
        }
        hash.update(observed.trust.as_bytes());
        hash.update([u8::from(self.settings.follow_archived)]);
        if let Some(primary) = &self.settings.primary {
            hash.update(primary.user.as_bytes());
            hash.update([0]);
            hash.update(primary.account.as_bytes());
            hash.update([0]);
        }
        let state_db = env.paths.sqlite.join("state_5.sqlite");
        let home_state_db = env.paths.home.join("state_5.sqlite");
        let history_db = env.paths.home.join("thread_history_1.sqlite");
        let sqlite_history = env.paths.sqlite.join("thread_history_1.sqlite");
        let sidecar = |path: &Path, suffix: &str| -> PathBuf {
            let mut name = path.as_os_str().to_os_string();
            name.push(suffix);
            PathBuf::from(name)
        };
        let watched = [
            state_db.clone(),
            sidecar(&state_db, "-wal"),
            home_state_db.clone(),
            sidecar(&home_state_db, "-wal"),
            history_db.clone(),
            sidecar(&history_db, "-wal"),
            sqlite_history.clone(),
            sidecar(&sqlite_history, "-wal"),
            env.paths.home.join("sessions"),
            env.paths.home.join("archived_sessions"),
            env.paths.home.join("thread-writer-locks"),
        ];
        for path in &watched {
            stamp(&mut hash, path);
        }
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn background(&mut self, wanted: &str, progress: &dyn Fn(usize, usize)) -> Result<()> {
        let env = self.detect_env()?;
        let primary = self
            .settings
            .primary
            .clone()
            .ok_or_else(|| anyhow!("primary_required"))?;
        let observed =
            derive_observed(&self.settings, env, &primary, self.settings.follow_archived)?;
        self.observed = Some(observed.clone());
        let mark = self.input_mark(&observed);
        if mark != wanted {
            self.stable_mark = Some(mark);
            self.stable_since = Some(Instant::now());
            return Ok(());
        }
        let now = Instant::now();
        let due = self.audit_due.is_none_or(|at| now >= at);
        if self.last_mark.as_deref() == Some(mark.as_str()) && !due {
            self.sync_snapshot();
            return Ok(());
        }
        self.last_mark = Some(mark);
        self.audit_due = Some(now + AUDIT_DELAY);
        let plan = build_plan(&observed.env.paths, &observed.target, None)?;
        let total = plan.write_total();
        self.stats = self.sync_counts(&plan, &observed);
        if !self.trusted(&observed) || !self.stats.transfers.is_empty() {
            self.message = if self.stats.transfers.is_empty() {
                "target_unconfirmed"
            } else {
                "transfer_required"
            }
            .into();
            self.sync_snapshot();
            return Ok(());
        }
        if plan.files.is_empty() && plan.rows.is_empty() {
            if plan.deferred.is_empty() {
                self.retry_at = None;
                self.message = "synced".into();
                self.auto_cleanup(&observed.env.paths)?;
            } else {
                let at = now + RETRY_DELAY;
                self.retry_at = Some(at);
                self.audit_due = Some(at);
                self.message = "sessions_busy".into();
            }
            self.sync_snapshot();
            return Ok(());
        }
        self.sync_snapshot();
        if total > 0 {
            progress(0, total);
        }
        self.working(&plan);
        let applied = {
            let paths = observed.env.paths.clone();
            let target = observed.target.clone();
            let expected = observed.clone();
            let check = || -> Result<()> { self.verify_current(&expected, true) };
            storage::apply_with_progress(
                Store::new(&paths, &self.app_dir),
                &target,
                &plan,
                None,
                &check,
                progress,
            )
        };
        if let Err(error) = applied {
            let code = safe_error(&error);
            if transient_sync_error(&code) {
                self.retry_error(&code);
            } else {
                self.write_failed(error);
            }
            return Ok(());
        }
        let mut next = self.settings.clone();
        next.last_success = now_text();
        if state::save(&self.app_dir, &next).is_err() {
            self.write_failed(anyhow!("settings_after_sync"));
            return Ok(());
        }
        self.settings = next;
        self.observed = Some(observed.clone());
        self.error = None;
        let result = self.after_apply(
            &observed.env.paths,
            &observed.target,
            !plan.deferred.is_empty(),
        );
        if result.is_ok() && total > 0 && !self.recovery_pending() {
            progress(total, total);
        }
        result
    }

    fn auto_cleanup(&mut self, paths: &Paths) -> Result<()> {
        if (self.settings.retention == 0 && self.settings.retention_count == 0)
            || !self.writable()
            || self.settings.paused
            || self.preview.is_some()
            || self.recovery_pending()
        {
            return Ok(());
        }
        let scope = CanonicalPaths::from_paths(paths)?.scope();
        ensure!(
            self.settings.directory_scope.as_ref() == Some(&scope),
            "target_changed"
        );
        storage::cleanup_checked(
            Store::new(paths, &self.app_dir),
            self.settings.retention,
            self.settings.retention_count,
            None,
        )
        .map_err(|e| anyhow!(safe_error(&e)))?;
        self.poll_backup()
    }

    fn after_apply(&mut self, paths: &Paths, target: &Target, deferred: bool) -> Result<()> {
        let now = Instant::now();
        self.poll_backup()?;
        self.last_mark = None;
        self.stats = Counts::default();
        if self.recovery_pending() {
            self.preview = None;
            self.last_mark = None;
            self.retry_at = None;
            self.audit_due = None;
            self.message = "recovery_needed".into();
            self.sync_snapshot();
            return Ok(());
        }
        if deferred {
            let rest = build_plan(paths, target, None)?;
            if let Some(o) = self.observed.as_ref() {
                self.stats = self.sync_counts(&rest, o);
            }
        }
        if self.stats.busy > 0 {
            let at = now + RETRY_DELAY;
            self.retry_at = Some(at);
            self.audit_due = Some(at);
            self.message = "sessions_busy".into();
        } else if self.stats.threads > 0 {
            self.retry_at = None;
            self.audit_due = None;
            self.message = "refreshed".into();
        } else {
            self.retry_at = None;
            self.audit_due = Some(now + AUDIT_DELAY);
            self.message = "synced".into();
        }
        self.auto_cleanup(paths)?;
        self.sync_snapshot();
        Ok(())
    }
}

/// 桌面层只允许其本地主窗口调用控制命令；不把任何网页来源视作可信。
pub mod diagnose {
    pub fn own_origin(origin: &str) -> bool {
        let Ok(url) = url::Url::parse(origin) else {
            return false;
        };
        if !url.username().is_empty() || url.password().is_some() {
            return false;
        }
        match (url.scheme(), url.host_str()) {
            ("tauri", Some("localhost")) => url.port().is_none(),
            ("http" | "https", Some("tauri.localhost")) => url.port().is_none(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(user: &str, account: &str) -> Identity {
        Identity {
            user: user.into(),
            account: account.into(),
        }
    }

    fn display_env(paths: &Paths, login: &Identity, name: &str, email: &str) -> Environment {
        Environment {
            paths: paths.clone(),
            provider: "openai".into(),
            provider_id: "provider-1".into(),
            provider_name: Some("OpenAI".into()),
            endpoint: "https://api.openai.com/v1".into(),
            api_revision: "synthetic".into(),
            endpoint_display: String::new(),
            managed_account_id: None,
            login: Some(login.clone()),
            email: (!email.is_empty()).then(|| email.to_owned()),
            name: (!name.is_empty()).then(|| name.to_owned()),
        }
    }

    #[test]
    fn profile_cache_keeps_known_identities_in_only_one_directory_with_a_bound() {
        let paths = Paths {
            home: PathBuf::from("scope-a/codex"),
            sqlite: PathBuf::from("scope-a/sqlite"),
            cc: PathBuf::from("scope-a/cc"),
        };
        let main = identity("user-main", "acct-main");
        let last = identity("user-last", "acct-last");
        let other_workspace = identity("user-main", "acct-other");
        let mut cache = ProfileCache::default();
        let mut env = display_env(&paths, &main, "主账号", "main@example.test");
        cache.observe(&env, None, None);
        env = display_env(&paths, &last, "最近用户", "last@example.test");
        cache.observe(&env, Some(&main), None);
        env = display_env(&paths, &other_workspace, "其他工作区", "other@example.test");
        cache.observe(&env, Some(&main), Some(&last));

        assert_eq!(cache.find(&paths, &main).unwrap().name, "主账号");
        assert_eq!(
            cache.find(&paths, &last).unwrap().email,
            "last@example.test"
        );
        assert_eq!(
            cache.find(&paths, &other_workspace).unwrap().name,
            "其他工作区"
        );

        env.login = None;
        env.name = None;
        env.email = None;
        cache.observe(&env, Some(&main), Some(&last));
        assert!(cache.find(&paths, &other_workspace).is_none());
        let current = cache.snapshot_profiles(Some(&env), &[Some(&main), None, Some(&last)]);
        assert_eq!(current.len(), 2);
        assert_eq!(current[0].id, account_label(&main));
        assert_eq!(current[0].email, "main@example.test");
        assert_eq!(current[1].id, account_label(&last));
        assert_eq!(current[1].name, "最近用户");

        let old_snapshot = current;
        env = display_env(&paths, &last, "新显示名", "new@example.test");
        cache.observe(&env, Some(&main), Some(&last));
        let new_snapshot = cache.snapshot_profiles(Some(&env), &[Some(&last), None, Some(&last)]);
        assert_eq!(new_snapshot.len(), 1);
        assert_eq!(new_snapshot[0].id, account_label(&last));
        assert_eq!(new_snapshot[0].name, "新显示名");
        assert_eq!(old_snapshot[1].name, "最近用户");
        assert_eq!(old_snapshot[1].email, "last@example.test");
        assert_ne!(old_snapshot[1].email, new_snapshot[0].email);
        assert!(format!("{:?}", new_snapshot[0]).contains("Profile"));
        assert!(!format!("{:?}", new_snapshot[0]).contains("新显示名"));

        let moved = Paths {
            home: PathBuf::from("scope-b/codex"),
            sqlite: PathBuf::from("scope-b/sqlite"),
            cc: PathBuf::from("scope-b/cc"),
        };
        env = display_env(&moved, &main, "", "");
        env.login = None;
        cache.observe(&env, Some(&main), Some(&last));
        assert!(cache.entries.is_empty());
        let cleared = cache.snapshot_profiles(Some(&env), &[Some(&main), None, Some(&last)]);
        assert!(cleared.is_empty());

        for index in 0..12 {
            let newest = identity(&format!("user-{index}"), &format!("acct-{index}"));
            env = display_env(&moved, &newest, "用户", "user@example.test");
            cache.observe(&env, None, None);
            assert!(cache.find(&moved, &newest).is_some());
        }
        assert_eq!(cache.entries.len(), 1);
        assert!(cache.find(&moved, &main).is_none());
    }

    #[test]
    fn preview_ttl_is_bounded() {
        let mut preview = Preview {
            token: "t".into(),
            issued: Instant::now(),
            kind: Kind::Sync,
            observed: None,
            target: None,
            plan: None,
            paths: None,
            expired_ids: vec![],
        };
        assert!(!preview.expired());
        preview.issued = Instant::now() - PREVIEW_TTL;
        assert!(preview.expired());
        assert_eq!(PREVIEW_TTL, Duration::from_secs(300));
    }

    #[test]
    fn trust_scope_includes_paths_identity_rule_and_endpoint() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("a");
        let cc = root.path().join("cc");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&cc).unwrap();
        let base_paths = Paths {
            home: home.clone(),
            sqlite: home.clone(),
            cc: cc.clone(),
        };
        let make = |endpoint: &str, user: &str, follow: bool| {
            let env = Environment {
                paths: base_paths.clone(),
                provider: "custom".into(),
                provider_id: "provider-1".into(),
                provider_name: Some("Relay A".into()),
                endpoint: endpoint.into(),
                api_revision: "synthetic".into(),
                endpoint_display: environment::safe_endpoint_url(endpoint, &[]),
                managed_account_id: None,
                login: Some(identity("user-x", "acct-x")),
                email: Some("private@example.invalid".into()),
                name: Some("Private Person".into()),
            };
            let target = Target {
                provider: "custom".into(),
                primary: identity("user-main", "acct-main"),
                active: identity(user, "acct-x"),
                follow_archived: follow,
            };
            trust_id(&env, &target).unwrap()
        };
        let id = make("https://relay.invalid/v1", "user-x", false);
        assert!(!id.contains("user") && !id.contains("relay") && id.len() <= 128);
        assert_eq!(id, make("https://relay.invalid/v1", "user-x", false));
        assert_ne!(id, make("https://relay.invalid/v2", "user-x", false));
        assert_ne!(
            id,
            make("https://relay.invalid/v1?api_key=secret", "user-x", false)
        );
        assert_ne!(id, make("https://relay.invalid/v1", "user-y", false));
        assert_ne!(id, make("https://relay.invalid/v1", "user-x", true));
        let other = root.path().join("other");
        fs::create_dir_all(&other).unwrap();
        let other_env = Environment {
            paths: Paths {
                home: other.clone(),
                sqlite: other.clone(),
                cc,
            },
            provider: "custom".into(),
            provider_id: "provider-1".into(),
            provider_name: Some("Relay B".into()),
            endpoint: "https://relay.invalid/v1".into(),
            api_revision: "synthetic".into(),
            endpoint_display: "https://relay.invalid/v1".into(),
            managed_account_id: None,
            login: Some(identity("user-x", "acct-x")),
            email: Some("private@example.invalid".into()),
            name: Some("Private Person".into()),
        };
        let target = Target {
            provider: "custom".into(),
            primary: identity("user-main", "acct-main"),
            active: identity("user-x", "acct-x"),
            follow_archived: false,
        };
        assert_ne!(id, trust_id(&other_env, &target).unwrap());
    }

    #[test]
    fn display_never_reveals_endpoint_parameters_or_errors() {
        let raw = "https://user:key@relay.invalid:8443/very/private?api_key=secret#token";
        assert_eq!(endpoint_authority(raw), "relay.invalid:8443");
        let label = account_label(&identity("user-private", "acct-private"));
        assert!(!label.contains("private"));
        assert!(label.starts_with("user-") && label.contains(" · ws-"));
        assert_eq!(
            safe_error(&anyhow!("path unavailable: C:\\private\\file")),
            "operation_failed"
        );
        assert_eq!(safe_error(&anyhow!("preview_changed")), "preview_changed");
        assert_eq!(
            safe_error(&anyhow!("error.cc.pending-write")),
            "error.cc.pending-write"
        );
    }

    #[test]
    fn safe_endpoint_url_keeps_path_and_redacts_secrets() {
        let safe = |raw: &str| environment::safe_endpoint_url(raw, &[]);
        assert_eq!(
            safe("https://relay.example.test/v1"),
            "https://relay.example.test/v1"
        );
        assert_eq!(
            safe("https://relay.example.test:443/team-a/v1/"),
            "https://relay.example.test/team-a/v1"
        );
        assert_eq!(
            safe("https://relay.example.test:8443/openai/responses"),
            "https://relay.example.test:8443/openai/responses"
        );
        assert_eq!(
            safe("http://gateway.example.test:80"),
            "http://gateway.example.test"
        );
        assert_eq!(
            safe("https://user:pass@relay.example.test:8443/v1?api_key=secret#frag"),
            "https://relay.example.test:8443/v1"
        );
        assert_eq!(
            safe("https://relay.example.test/sk-1234567890abcdef/v1"),
            "https://relay.example.test/•••/v1"
        );
        assert_eq!(
            safe("https://relay.example.test/api-key/abcdef123456/v1"),
            "https://relay.example.test/api-key/•••/v1"
        );
        assert_eq!(
            safe("https://relay.example.test/0123456789abcdef0123456789abcdef/v1"),
            "https://relay.example.test/•••/v1"
        );
        assert_eq!(
            safe("https://relay.example.test/v1/550e8400-e29b-41d4-a716-446655440000"),
            "https://relay.example.test/v1/550e8400-e29b-41d4-a716-446655440000"
        );
        assert_eq!(
            safe("https://relay.example.test/team//a/v1"),
            "https://relay.example.test/team//a/v1"
        );
        assert_eq!(safe("ftp://relay.example.test/v1"), "");
        assert_eq!(safe("not-a-url"), "");
    }

    #[test]
    fn legacy_trust_title_parser_handles_saved_format() {
        let primary = account_label(&identity("user-main", "acct-main"));
        let active = account_label(&identity("user-work", "acct-work"));
        let title =
            format!("custom · #abcd1234 · relay.example.test:443 · {primary} → {active} · follow");
        let parsed = parse_legacy_trust_title(&title).unwrap();
        assert_eq!(parsed.0, "custom");
        assert_eq!(parsed.1, "relay.example.test");
        assert_eq!(parsed.2, primary);
        assert_eq!(parsed.3, active);
        assert_eq!(parsed.4, "follow");
        assert!(parse_legacy_trust_title("My Custom Label").is_none());
    }

    #[test]
    fn renaming_provider_does_not_invalidate_trust_or_env_match() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("a");
        let cc = root.path().join("cc");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&cc).unwrap();
        let paths = Paths {
            home: home.clone(),
            sqlite: home,
            cc,
        };
        let a = Environment {
            paths: paths.clone(),
            provider: "custom".into(),
            provider_id: "p1".into(),
            provider_name: Some("Name One".into()),
            endpoint: "https://relay.example.test/v1".into(),
            api_revision: "synthetic".into(),
            endpoint_display: "https://relay.example.test/v1".into(),
            managed_account_id: None,
            login: None,
            email: None,
            name: None,
        };
        let b = Environment {
            provider_name: Some("Name Two".into()),
            ..a.clone()
        };
        let target = Target {
            provider: "custom".into(),
            primary: identity("user-main", "acct-main"),
            active: identity("user-main", "acct-main"),
            follow_archived: false,
        };
        assert!(same_verified_env(&a, &b));
        assert_eq!(
            trust_id(&a, &target).unwrap(),
            trust_id(&b, &target).unwrap()
        );
    }

    #[test]
    fn own_origin_accepts_only_local_tauri_origins() {
        assert!(diagnose::own_origin("tauri://localhost/index.html"));
        assert!(diagnose::own_origin("http://tauri.localhost/"));
        assert!(diagnose::own_origin("https://tauri.localhost/path?x=1"));
        for bad in [
            "https://example.invalid/",
            "tauri://localhost:4444/",
            "http://tauri.localhost:8080/",
            "http://user@tauri.localhost/",
            "file:///tmp/index.html",
            "http://localhost:1420/",
        ] {
            assert!(!diagnose::own_origin(bad), "{bad}");
        }
    }
}
