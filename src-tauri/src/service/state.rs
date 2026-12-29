//! 本机设置持久化与摘要。这里不保存端点、令牌或会话内容。
use super::{account_label, parse_legacy_trust_title, ListItem, SeenProfile};
use crate::Identity;
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const VERSION: u32 = 3;
const FORMAT: &str = "suisei/settings";
const MAX_SETTINGS: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ApiDecision {
    Imported,
    Approved,
    Revoked,
}

pub fn sha(parts: &[&[u8]]) -> String {
    scoped_sha(b"Suisei/v2", parts)
}

pub(super) fn scoped_sha(domain: &[u8], parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    h.update(domain);
    for part in parts {
        h.update([0]);
        h.update(part);
    }
    URL_SAFE_NO_PAD.encode(h.finalize())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub format: String,
    pub version: u32,
    pub language: String,
    pub autostart: bool,
    pub mac_writes: bool,
    pub paused: bool,
    pub follow_archived: bool,
    pub retention: u32,
    #[serde(default)]
    pub retention_count: u32,
    // Effective directories can change outside the app even when overrides stay None.
    #[serde(default)]
    pub directory_scope: Option<String>,
    pub home: Option<PathBuf>,
    pub cc: Option<PathBuf>,
    pub primary: Option<Identity>,
    pub last: Option<Identity>,
    pub trusts: Vec<ListItem>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) api_providers: BTreeMap<String, ApiDecision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(windows, serde(with = "protected"))]
    pub(super) display_profiles: Vec<SeenProfile>,
    pub last_success: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            language: "system".into(),
            autostart: false,
            mac_writes: false,
            paused: true,
            follow_archived: false,
            retention: 0,
            retention_count: 0,
            directory_scope: None,
            home: None,
            cc: None,
            primary: None,
            last: None,
            trusts: Vec::new(),
            api_providers: BTreeMap::new(),
            display_profiles: Vec::new(),
            last_success: String::new(),
        }
    }
}
impl Settings {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == VERSION && self.format == FORMAT,
            "settings_invalid"
        );
        ensure!(
            matches!(self.language.as_str(), "system" | "zh" | "en"),
            "settings_invalid"
        );
        ensure!(
            matches!(self.retention, 0 | 7 | 30 | 90),
            "settings_invalid"
        );
        ensure!(
            matches!(self.retention_count, 0 | 1 | 3 | 5 | 10 | 20 | 50 | 100),
            "settings_invalid"
        );
        ensure!(
            self.home.as_ref().is_none_or(|p| p.is_absolute())
                && self.cc.as_ref().is_none_or(|p| p.is_absolute()),
            "settings_invalid"
        );
        ensure!(
            self.primary.as_ref().is_none_or(valid_identity)
                && self.last.as_ref().is_none_or(valid_identity),
            "settings_invalid"
        );
        ensure!(
            self.trusts.len() <= 1024 && self.last_success.len() <= 64,
            "settings_invalid"
        );
        let digest = |value: &String| {
            value.len() == 43
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        };
        ensure!(
            self.api_providers.len() <= 2048 && self.api_providers.keys().all(digest),
            "settings_invalid"
        );
        let mut ids = std::collections::BTreeSet::new();
        for item in &self.trusts {
            ensure!(ids.insert(&item.id), "settings_invalid");
            ensure!(
                item.transfers.len() <= 1024
                    && item.transfers.iter().all(digest)
                    && item
                        .api
                        .as_ref()
                        .is_none_or(|key| digest(key) && self.provider_allowed(key)),
                "settings_invalid"
            );
            ensure!(
                !item.id.is_empty()
                    && item.id.len() <= 128
                    && item
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    && item.title.len() <= 256
                    && !item.title.chars().any(|c| c.is_control()),
                "settings_invalid"
            );
        }
        Ok(())
    }
    pub(super) fn provider_allowed(&self, key: &str) -> bool {
        matches!(
            self.api_providers.get(key),
            Some(ApiDecision::Approved | ApiDecision::Imported)
        )
    }
    // Display data never authorizes a target. Only the active account of a
    // trusted target needs to be recognisable when it is no longer signed in.
    pub(super) fn has_display_target(&self, identity: &Identity) -> bool {
        let label = account_label(identity);
        self.trusts.iter().any(|item| {
            item.title.contains(&label)
                && parse_legacy_trust_title(&item.title).is_some_and(|row| row.3 == label)
        })
    }

    pub(super) fn prune_profiles(&mut self) {
        if self.directory_scope.is_none() {
            self.display_profiles.clear();
            return;
        }
        let mut active: std::collections::BTreeSet<_> = self
            .trusts
            .iter()
            .filter_map(|item| parse_legacy_trust_title(&item.title).map(|row| row.3))
            .collect();
        self.display_profiles.retain(|p| {
            valid_identity(&p.identity)
                && (!p.email.is_empty() || !p.name.is_empty())
                && (p.email.is_empty()
                    || crate::environment::display_email(&p.email).as_ref() == Some(&p.email))
                && (p.name.is_empty()
                    || crate::environment::display_name_value(&p.name).as_ref() == Some(&p.name))
                && active.remove(&account_label(&p.identity))
        });
    }

    pub(super) fn remember(&mut self, profile: SeenProfile) {
        self.display_profiles
            .retain(|p| p.identity != profile.identity);
        self.display_profiles.push(profile);
        self.prune_profiles();
    }

    pub fn reset_context(&mut self) {
        self.directory_scope = None;
        self.paused = true;
        self.follow_archived = false;
        self.retention = 0;
        self.retention_count = 0;
        self.primary = None;
        self.last = None;
        self.trusts.clear();
        self.api_providers.clear();
        self.display_profiles.clear();
        self.last_success.clear();
    }
}
fn valid_identity(i: &Identity) -> bool {
    !i.user.is_empty() && !i.account.is_empty() && i.user.len() <= 256 && i.account.len() <= 256
}
fn settings_path(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !crate::redirected(&meta) => Ok(Some(meta)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => anyhow::bail!("app_directory_unavailable"),
    }
}

pub fn desktop_root(current: &Path) -> Result<(PathBuf, Vec<File>)> {
    let legacy = current.with_file_name("app.codexprovidersync.desktop");
    // Keep the old controller out even on a fresh installation. Its OS instance ID differs.
    let locks = vec![lock(current)?, lock(&legacy)?];
    let occupied = |dir: &Path| -> Result<bool> {
        let settings = metadata(&settings_path(dir))?;
        let backups = metadata(&dir.join("backups"))?;
        ensure!(
            backups.as_ref().is_none_or(fs::Metadata::is_dir),
            "backup_invalid"
        );
        Ok(settings.is_some() || backups.is_some())
    };
    let old = occupied(&legacy)?;
    ensure!(!occupied(current)? || !old, "migration_conflict");
    Ok((if old { legacy } else { current.to_owned() }, locks))
}

#[cfg(test)]
fn load(dir: &Path) -> Result<(Settings, bool)> {
    load_with_home(dir, None)
}

pub(super) fn load_with_home(dir: &Path, home: Option<&Path>) -> Result<(Settings, bool)> {
    let path = settings_path(dir);
    let Some(meta) = metadata(&path)? else {
        return Ok((Settings::default(), false));
    };
    ensure!(
        meta.is_file() && meta.len() <= MAX_SETTINGS,
        "settings_invalid"
    );
    let bytes = fs::read(&path).map_err(|_| anyhow::anyhow!("settings_unreadable"))?;
    ensure!(bytes.len() as u64 <= MAX_SETTINGS, "settings_invalid");
    let mut settings: Settings =
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("settings_invalid"))?;
    let upgrade = settings.version == 1 && settings.format.is_empty();
    let v2 = settings.version == 2;
    if v2 {
        settings.version = VERSION;
    }
    if upgrade {
        settings.version = VERSION;
        settings.format = FORMAT.into();
    }
    settings.validate()?;
    if v2 {
        for item in &mut settings.trusts {
            item.transfers.clear();
        }
        // Save legacy relays together with their verified replacements in reconcile_api.
        if !settings.trusts.iter().any(ListItem::legacy_relay) {
            ensure!(
                fs::read(&path).is_ok_and(|current| current == bytes),
                "settings_invalid"
            );
            save(dir, &settings)?;
        }
    }
    if upgrade {
        crate::storage::preflight_upgrade(dir).map_err(|_| anyhow::anyhow!("backup_invalid"))?;
        let retained = home.and_then(|root| super::directory::legacy_primary(root, &settings));
        ensure!(
            fs::read(&path).is_ok_and(|current| current == bytes),
            "settings_invalid"
        );
        // Legacy trust digests cannot be re-derived from display labels. Require a fresh preview.
        settings.reset_context();
        if let Some((identity, scope)) = retained {
            settings.primary = Some(identity);
            settings.directory_scope = Some(scope);
        }
        settings.mac_writes = false;
        settings.autostart = false;
        save(dir, &settings)?;
    }
    settings.prune_profiles();
    Ok((settings, upgrade))
}

fn encode_settings(settings: &Settings) -> Result<Vec<u8>> {
    settings.validate()?;
    let encode =
        |s: &Settings| serde_json::to_vec(s).map_err(|_| anyhow::anyhow!("settings_write_failed"));
    let mut data = encode(settings)?;
    // An optional cache must never make the next launch reject the settings.
    if data.len() as u64 > MAX_SETTINGS {
        let mut compact = settings.clone();
        compact.display_profiles.clear();
        data = encode(&compact)?;
        ensure!(data.len() as u64 <= MAX_SETTINGS, "settings_write_failed");
    }
    Ok(data)
}

pub(super) fn preflight(settings: &Settings) -> Result<()> {
    encode_settings(settings).map(|_| ())
}

pub fn save(dir: &Path, settings: &Settings) -> Result<()> {
    let data = encode_settings(settings)?;
    fs::create_dir_all(dir).map_err(|_| anyhow::anyhow!("settings_write_failed"))?;
    let temp = dir.join(format!(".settings-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .map_err(|_| anyhow::anyhow!("settings_write_failed"))?;
        file.write_all(&data)
            .map_err(|_| anyhow::anyhow!("settings_write_failed"))?;
        file.sync_all()
            .map_err(|_| anyhow::anyhow!("settings_write_failed"))?;
        drop(file);
        fs::rename(&temp, settings_path(dir))
            .map_err(|_| anyhow::anyhow!("settings_write_failed"))?;
        #[cfg(unix)]
        if let Ok(parent) = File::open(dir) {
            parent
                .sync_all()
                .map_err(|_| anyhow::anyhow!("settings_write_failed"))?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// 同一应用目录只允许一个控制器占用；句柄由 `Service` 持有直到退出并完成写入。
pub fn lock(dir: &Path) -> Result<File> {
    use fs2::FileExt;
    fs::create_dir_all(dir).map_err(|_| anyhow::anyhow!("app_directory_unavailable"))?;
    ensure!(
        metadata(dir)?.is_some_and(|m| m.is_dir()),
        "app_directory_unavailable"
    );
    let path = dir.join("service.lock");
    ensure!(
        metadata(&path)?.is_none_or(|m| m.is_file()),
        "app_directory_unavailable"
    );
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|_| anyhow::anyhow!("app_directory_unavailable"))?;
    ensure!(
        fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()),
        "app_directory_unavailable"
    );
    file.try_lock_exclusive()
        .map_err(|_| anyhow::anyhow!("already_running"))?;
    Ok(file)
}

#[cfg(windows)]
mod protected {
    use super::*;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };

    fn dpapi(mut bytes: Vec<u8>, protect: bool) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into().ok()?,
            pbData: bytes.as_mut_ptr(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // The input lives for the synchronous call. DPAPI owns the result until LocalFree.
        unsafe {
            let ok = if protect {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if ok == 0 || output.pbData.is_null() {
                return None;
            }
            let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Some(result)
        }
    }

    pub(super) fn serialize<S: serde::Serializer>(
        profiles: &[SeenProfile],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let bytes = serde_json::to_vec(profiles).map_err(serde::ser::Error::custom)?;
        // If Windows cannot protect the cache, save settings without display data.
        dpapi(bytes, true)
            .map(|data| URL_SAFE_NO_PAD.encode(data))
            .serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<SeenProfile>, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(value
            .as_str()
            .and_then(|text| URL_SAFE_NO_PAD.decode(text).ok())
            .and_then(|bytes| dpapi(bytes, false))
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy(dir: &Path) -> serde_json::Value {
        let mut old = serde_json::to_value(Settings {
            language: "en".into(),
            autostart: true,
            mac_writes: true,
            paused: false,
            follow_archived: true,
            retention: 7,
            retention_count: 3,
            home: Some(dir.into()),
            directory_scope: Some("old-scope".into()),
            primary: Some(Identity {
                user: "sample".into(),
                account: "sandbox".into(),
            }),
            trusts: vec![ListItem {
                id: "old-trust".into(),
                title: "old".into(),
                ..ListItem::default()
            }],
            ..Settings::default()
        })
        .unwrap();
        old.as_object_mut().unwrap().remove("format");
        old["version"] = 1.into();
        old
    }

    #[test]
    fn v1_restart_and_repeated_upgrade_are_safe() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let path = settings_path(dir);
        let old = legacy(dir);
        fs::write(&path, old.to_string())?;
        fs::write(dir.join(".settings-interrupted.tmp"), b"{")?;
        let (mut settings, migrated) = load(dir)?;
        assert!(migrated);
        assert_eq!(
            settings,
            Settings {
                language: "en".into(),
                home: Some(dir.into()),
                ..Settings::default()
            }
        );
        let bytes = fs::read(&path)?;
        assert_eq!(load(dir)?, (settings.clone(), false));
        assert_eq!(fs::read(&path)?, bytes);
        settings.paused = false;
        settings.retention_count = 3;
        save(dir, &settings)?;
        assert_eq!(load(dir)?, (settings, false));
        Ok(())
    }

    #[test]
    fn malformed_or_future_settings_stay_byte_identical() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let path = settings_path(dir);
        for (key, value) in [
            ("version", (VERSION + 1).into()),
            ("format", "foreign".into()),
            ("retention", 6.into()),
            ("extra", true.into()),
            ("home", "relative".into()),
        ] {
            let mut old = legacy(dir);
            old[key] = value;
            let bytes = serde_json::to_vec(&old)?;
            fs::write(&path, &bytes)?;
            assert!(load(dir).is_err());
            assert_eq!(fs::read(&path)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn upgrades_hold_both_instance_locks_and_never_merge_data() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let now = temp.path().join("app.suisei.desktop");
        let old = temp.path().join("app.codexprovidersync.desktop");
        let (root, locks) = desktop_root(&now)?;
        assert_eq!(root, now);
        assert!(lock(&old).is_err() && desktop_root(&now).is_err());
        drop(locks);
        fs::create_dir(old.join("backups"))?;
        let old_guard = lock(&old)?;
        assert!(desktop_root(&now).is_err());
        drop(old_guard);
        assert_eq!(desktop_root(&now)?.0, old);
        fs::write(settings_path(&now), b"{}")?;
        assert_eq!(
            desktop_root(&now).unwrap_err().to_string(),
            "migration_conflict"
        );
        assert_eq!(fs::read(settings_path(&now))?, b"{}");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn failed_settings_replace_keeps_original_for_retry() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let path = settings_path(dir);
        let bytes = serde_json::to_vec(&legacy(dir))?;
        fs::write(&path, &bytes)?;
        let held = OpenOptions::new().read(true).share_mode(1).open(&path)?;
        assert_eq!(load(dir).unwrap_err().to_string(), "settings_write_failed");
        assert_eq!(fs::read(&path)?, bytes);
        drop(held);
        assert!(load(dir)?.1);
        Ok(())
    }

    #[test]
    fn defaults_are_read_only_and_paused() {
        let s = Settings::default();
        assert!(s.paused);
        assert!(!s.mac_writes);
        assert_eq!(s.language, "system");
        assert_eq!(s.retention, 0);
        assert_eq!(s.retention_count, 0);
        assert!(s.trusts.is_empty());
    }

    #[test]
    fn legacy_settings_default_to_zero_backup_count_and_values_are_bounded() {
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        let _ = old.as_object_mut().unwrap().remove("retention_count");
        let loaded: Settings = serde_json::from_value(old).unwrap();
        assert_eq!(loaded.retention_count, 0);
        for count in [0, 1, 3, 5, 10, 20, 50, 100] {
            let mut s = Settings {
                retention_count: count,
                ..Settings::default()
            };
            assert!(s.validate().is_ok());
            s.reset_context();
            assert_eq!(s.retention_count, 0);
        }
        for count in [2, 4, 6, 11, 21, 51, 101, u32::MAX] {
            let s = Settings {
                retention_count: count,
                ..Settings::default()
            };
            assert!(s.validate().is_err());
        }
    }

    #[test]
    fn settings_roundtrip_and_corruption_are_explicit() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings {
            paused: false,
            language: "en".into(),
            retention_count: 5,
            primary: Some(Identity {
                user: "u".into(),
                account: "a".into(),
            }),
            ..Settings::default()
        };
        s.trusts.push(ListItem {
            id: "abc".into(),
            title: "safe".into(),
            ..ListItem::default()
        });
        save(dir.path(), &s).unwrap();
        assert_eq!(load(dir.path()).unwrap(), (s, false));
        let text = fs::read_to_string(settings_path(dir.path())).unwrap();
        assert!(!text.contains("endpoint") && !text.contains("token"));
        fs::write(settings_path(dir.path()), b"{").unwrap();
        assert!(load(dir.path()).is_err());
    }

    #[test]
    fn digest_is_stable_and_private() {
        let a = sha(&[b"one", b"secret"]);
        let b = sha(&[b"one", b"secret"]);
        assert_eq!(a, b);
        assert_ne!(a, sha(&[b"one", b"secret2"]));
        assert!(!a.contains("secret"));
    }
}
