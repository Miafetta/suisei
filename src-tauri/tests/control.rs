use anyhow::Result;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rusqlite::{params, Connection};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};
use suisei::{environment, service::Service};

#[path = "control/directory.rs"]
mod directory;
#[path = "control/permissions.rs"]
mod permissions;

const ACCOUNT: &str = "10000000-0000-4000-8000-000000000001";
const ID: &str = "00000000-0000-4000-8000-000000000010";
const KEY: &str = "synthetic-never-send-or-persist";

struct Fixture {
    _dir: tempfile::TempDir,
    user: PathBuf,
    home: PathBuf,
    cc: PathBuf,
    state: PathBuf,
    file: PathBuf,
}

fn login(home: &Path, user: &str) -> Result<()> {
    login_as(home, user, "person@example.invalid", None)
}

fn login_as(home: &Path, user: &str, email: &str, name: Option<&str>) -> Result<()> {
    let claims = json!({"email":email,"preferred_username":name,"sub":user,
        "https://api.openai.com/auth":{"chatgpt_user_id":user,"chatgpt_account_id":ACCOUNT}});
    let token = format!(
        "eyJhbGciOiJub25lIn0.{}.x",
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    fs::write(
        home.join("auth.json"),
        json!({"auth_mode":"chatgpt","tokens":{
        "account_id":ACCOUNT,"id_token":token,"access_token":KEY}})
        .to_string(),
    )?;
    Ok(())
}

impl Fixture {
    fn backup_root(&self) -> PathBuf {
        let mut dirs = fs::read_dir(self.state.join("backups")).unwrap();
        let root = dirs.next().unwrap().unwrap().path();
        assert!(dirs.next().is_none());
        root
    }
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let user = dir.path().join("桌面 #%");
        let home = user.join(".codex");
        let cc = user.join(".cc-switch");
        let state = user.join("preferences");
        for path in [
            &cc,
            &state,
            &home.join("thread-writer-locks"),
            &home.join("sessions"),
            &home.join("archived_sessions"),
        ] {
            fs::create_dir_all(path)?;
        }
        fs::write(
            cc.join("settings.json"),
            r#"{"currentProviderCodex":"main","unifyCodexSessionHistory":false}"#,
        )?;
        fs::write(
            cc.join("live-state.json"),
            r#"{"version":1,"apps":{"codex":{"mode":"direct"}}}"#,
        )?;
        Connection::open(cc.join("cc-switch.db"))?.execute_batch(
            "CREATE TABLE providers(id TEXT PRIMARY KEY,app_type,name,category,settings_config,is_current,in_failover_queue,meta);
             INSERT INTO providers VALUES('main','codex','Official','official','{}',1,0,'{}');
             CREATE TABLE proxy_config(app_type,enabled,auto_failover_enabled,proxy_enabled);
             INSERT INTO proxy_config VALUES('codex',0,0,0);")?;
        login(&home, "user-one")?;
        fs::write(home.join("config.toml"), "model_provider='openai'")?;
        let db = Connection::open(home.join("state_5.sqlite"))?;
        db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY,archived,model_provider,creator_user_id,creator_account_id,title);")?;
        db.execute(
            "INSERT INTO threads VALUES(?1,0,'custom',NULL,NULL,'Synthetic only')",
            [ID],
        )?;
        Connection::open(home.join("thread_history_1.sqlite"))?.execute_batch(
            "CREATE TABLE thread_turns(thread_id, rollout_byte_offset, rollout_end_byte_offset);
             CREATE TABLE thread_history_projection_state(thread_id, next_rollout_byte_offset, items_revision_byte_offset);")?;
        let file = home.join(format!("sessions/rollout-{ID}.jsonl"));
        let header = json!({"type":"session_meta","payload":{"model_provider":"custom","id":ID}});
        fs::write(&file, format!("{header}\n{{\"body\":\"untouched\"}}\r\n"))?;
        Ok(Self {
            _dir: dir,
            user,
            home,
            cc,
            state,
            file,
        })
    }
    fn service(&self) -> Result<Service> {
        let mut app = Service::new(self.user.clone(), self.state.clone())?;
        app.handle("refresh", "")?;
        if cfg!(target_os = "macos") && !app.snapshot().writable {
            app.handle("enableWrites", "yes")?;
        }
        Ok(app)
    }
    fn relay(&self, host: &str) -> Result<()> {
        let config=format!("model_provider='custom'\n[model_providers.custom]\nname='custom'\nbase_url='https://{host}/v1'\nexperimental_bearer_token='{KEY}'");
        let settings = json!({"config":config,"auth":{"OPENAI_API_KEY":KEY}}).to_string();
        Connection::open(self.cc.join("cc-switch.db"))?.execute(
            "UPDATE providers SET category='third_party', settings_config=?1",
            params![settings],
        )?;
        fs::write(self.home.join("config.toml"), config)?;
        if self.home.join("auth.json").exists() {
            fs::remove_file(self.home.join("auth.json"))?
        }
        Ok(())
    }
    fn official_login(&self, user: &str, email: &str, name: &str) -> Result<()> {
        Connection::open(self.cc.join("cc-switch.db"))?.execute(
            "UPDATE providers SET category='official', settings_config='{}' WHERE id='main'",
            [],
        )?;
        fs::write(self.home.join("config.toml"), "model_provider='openai'")?;
        login_as(&self.home, user, email, Some(name))
    }
}

#[test]
fn upgrade_reopens_legacy_backups_paused_and_login_startup_is_opt_in() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;
    app.handle("autostart", "true")?;
    assert!(app.snapshot().autostart);
    assert!(Service::new(f.user.clone(), f.state.clone()).is_err());
    drop(app);
    let file = f.state.join("settings.json");
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    old.as_object_mut().unwrap().remove("format");
    old["version"] = 1.into();
    old["directory_scope"] = "legacy-scope".into();
    old["trusts"][0]["id"] = "legacy-trust".into();
    fs::write(&file, old.to_string())?;
    let dir = fs::read_dir(f.backup_root())?.next().unwrap()?.path();
    let manifest = dir.join("manifest.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    data["format"] = "codex-provider-sync/1".into();
    fs::write(&manifest, data.to_string())?;
    let original = fs::read(&f.file)?;
    let backup = dir.join(data["files"][0]["relative"].as_str().unwrap());
    let source = fs::read(&backup)?;
    // A partial copy, an unknown format and a bad payload must all leave v1
    // settings and the working session unchanged, including on repeated opens.
    for fault in ["missing", "unknown", "corrupt"] {
        match fault {
            "missing" => fs::remove_file(&manifest)?,
            "unknown" => fs::write(
                &manifest,
                data.to_string().replace("codex-provider-sync/1", "other/3"),
            )?,
            _ => fs::write(&backup, b"truncated")?,
        }
        for _ in 0..2 {
            let result = Service::new(f.user.clone(), f.state.clone());
            assert_eq!(result.err().unwrap().to_string(), "backup_invalid");
            assert_eq!(fs::read_to_string(&file)?, old.to_string());
            assert_eq!(fs::read(&f.file)?, original);
        }
        fs::write(&manifest, data.to_string())?;
        fs::write(&backup, &source)?;
    }
    for _ in 0..2 {
        let mut upgraded = Service::new(f.user.clone(), f.state.clone())?;
        let snapshot = upgraded.handle("refresh", "")?;
        assert!(snapshot.paused && snapshot.primary.is_empty() && snapshot.trusts.is_empty());
        assert!(!snapshot.autostart && !snapshot.trusted);
        assert_eq!(snapshot.backup.entries.len(), 1);
        assert_eq!(snapshot.backup.entries[0].id, data["id"]);
        assert_eq!(fs::read(&f.file)?, original);
        assert_eq!(fs::read_to_string(&manifest)?, data.to_string());
        assert!(upgraded.handle("confirm", &bind.token).is_err());
    }
    let mut upgraded = Service::new(f.user.clone(), f.state.clone())?;
    assert!(upgraded.handle("autostart", "true")?.autostart);
    drop(upgraded);
    let mut again = Service::new(f.user.clone(), f.state.clone())?;
    assert!(again.snapshot().autostart);
    assert!(!again.handle("autostart", "false")?.autostart);
    Ok(())
}

#[test]
fn preview_does_not_write_and_cannot_be_replayed_after_identity_change() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let original = fs::read(&f.file)?;
    let p = app.handle("previewBind", "")?;
    assert!(!p.token.is_empty());
    assert_eq!(fs::read(&f.file)?, original);
    assert!(!f.home.join("provider-sync-backups").exists());
    assert!(!f.state.join("backups").exists());
    login(&f.home, "user-two")?;
    assert!(app.handle("confirm", &p.token).is_err());
    assert_eq!(fs::read(&f.file)?, original);
    let p = app.handle("previewBind", "")?;
    app.handle("cancel", "")?;
    assert!(app.handle("confirm", &p.token).is_err());
    assert_eq!(fs::read(&f.file)?, original);
    Ok(())
}

#[test]
fn unbound_api_only_route_has_no_primary_source() -> Result<()> {
    let f = Fixture::new()?;
    f.relay("relay.example.test")?;
    let s = f.service()?.snapshot();
    assert_eq!(s.provider, "custom");
    assert!(s.primary.is_empty() && s.active.is_empty() && s.source.is_empty());
    Ok(())
}

#[test]
fn trust_is_scoped_to_endpoint_and_pause_survives_restart() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let p = app.handle("previewBind", "")?;
    app.handle("confirm", &p.token)?;
    assert!(fs::read_to_string(&f.file)?.contains("user-one"));
    f.relay("relay.example")?;
    approve_provider(&mut app)?;
    let p = app.handle("preview", "")?;
    assert!(!p.trusted);
    assert!(!serde_json::to_string(&p)?.contains(KEY));
    app.handle("confirm", &p.token)?;
    f.relay("other.example")?;
    let p = app.handle("preview", "")?;
    assert!(!p.trusted);
    app.handle("cancel", "")?;
    app.handle("pause", "")?;
    drop(app);
    assert!(f.service()?.snapshot().paused);
    for file in fs::read_dir(&f.state)? {
        let path = file?.path();
        if path.is_file() {
            assert!(!String::from_utf8_lossy(&fs::read(path)?).contains(KEY));
        }
    }
    Ok(())
}

#[test]
fn pending_route_or_ambiguous_identity_blocks_writes() -> Result<()> {
    let f = Fixture::new()?;
    let detect = || environment::detect(&f.user, None, None);
    assert_eq!(detect()?.provider, "openai");
    for mode in [
        json!({"mode":"proxy"}),
        json!({"mode":"direct","attached":true}),
        json!({"mode":"direct","pending":{}}),
    ] {
        fs::write(
            f.cc.join("live-state.json"),
            json!({"version":1,"apps":{"codex":mode}}).to_string(),
        )?;
        assert!(detect().is_err());
    }
    fs::write(
        f.cc.join("live-state.json"),
        r#"{"version":1,"apps":{"codex":{"mode":"direct"}}}"#,
    )?;
    f.relay("relay.example")?;
    assert!(detect()?.login.is_none());
    let file = f.home.join("config.toml");
    fs::write(
        &file,
        format!(
            "cli_auth_credentials_store='keyring'\n{}",
            fs::read_to_string(&file)?
        ),
    )?;
    assert!(detect().is_err());
    fs::write(
        &file,
        fs::read_to_string(&file)?
            .lines()
            .skip(1)
            .collect::<Vec<_>>()
            .join("\n"),
    )?;
    fs::write(
        f.home.join("auth.json"),
        r#"{"auth_mode":"chatgpt","tokens":{}}"#,
    )?;
    assert!(detect().is_err());
    Ok(())
}

#[test]
fn history_offsets_participate_in_scope_and_missing_databases_are_never_created() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let path = f.home.join("thread_history_1.sqlite");
    let history = Connection::open(&path)?;
    history.execute("INSERT INTO thread_turns VALUES(?1,0,120)", [ID])?;
    let before = fs::read(&f.file)?;
    let preview = app.handle("previewBind", "follow")?;
    assert_eq!(
        (
            preview.threads,
            preview.archives,
            preview.files,
            preview.rows
        ),
        (1, 0, 1, 2)
    );
    assert!(preview.follow_archived);
    history.execute("UPDATE thread_turns SET rollout_end_byte_offset=121", [])?;
    assert!(app.handle("confirm", &preview.token).is_err());
    assert_eq!(fs::read(&f.file)?, before);
    assert!(app.snapshot().trusts.is_empty());
    drop(history);
    for path in [path, f.home.join("state_5.sqlite")] {
        fs::remove_file(&path)?;
        assert!(app.handle("previewBind", "fixed").is_err());
        assert!(!path.exists());
    }
    Ok(())
}

#[test]
fn changed_binding_rule_invalidates_the_first_token_and_revocation_stops_writes() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let fixed = app.handle("previewBind", "fixed")?;
    let follow = app.handle("previewBind", "follow")?;
    assert_ne!(fixed.token, follow.token);
    assert!(app.handle("confirm", &fixed.token).is_err());
    assert!(app.handle("cancel", "")?.primary.is_empty());
    let follow = app.handle("previewBind", "follow")?;
    let synced = app.handle("confirm", &follow.token)?;
    assert!(synced.trusted && synced.follow_archived && !synced.paused);
    let backup = serde_json::to_value(&synced.backup)?;
    assert_eq!(backup["completedCount"], 1);
    let entry = &backup["entries"][0];
    assert_eq!(entry["files"], follow.files);
    assert_eq!(entry["rows"], follow.rows);
    assert_eq!(entry["bytes"], backup["bytes"]);
    assert!(entry["completed"].as_i64().unwrap() > 0);
    assert_eq!(entry["id"].as_str().unwrap().len(), 32);
    assert_eq!(entry.as_object().unwrap().len(), 5);
    let id = &synced.trusts[0].id;
    let revoked = app.handle("revoke", id)?;
    assert!(!revoked.trusted && revoked.paused && revoked.trusts.is_empty());
    let still_paused = app.handle("resume", "")?;
    assert!(!still_paused.trusted && still_paused.paused);
    assert!(Service::new(f.user.clone(), f.state.clone()).is_err());
    Ok(())
}

#[test]
fn dormant_relay_queue_is_direct_but_proxy_takeover_clears_the_old_destination() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;
    let original = fs::read(&f.file)?;
    f.relay("relay.example.test")?;
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    db.execute_batch(
        "UPDATE providers SET in_failover_queue=1,category=NULL;
        UPDATE proxy_config SET auto_failover_enabled=1;",
    )?;
    let direct = app.handle("refresh", "")?;
    assert_eq!(direct.provider, "custom");
    assert_eq!(direct.endpoint, "https://relay.example.test/v1");
    assert!(!direct.endpoint.contains('#'));
    assert_eq!(direct.source, "last");
    assert!(!direct.trusted);
    approve_provider(&mut app)?;
    let relay = app.handle("preview", "")?;
    db.execute("UPDATE proxy_config SET enabled=1", [])?;
    assert_eq!(
        app.handle("confirm", &relay.token).unwrap_err().to_string(),
        "error.routing.takeover"
    );
    let blocked = app.snapshot();
    assert_eq!(blocked.status, "error");
    assert!(
        blocked.provider.is_empty()
            && blocked.provider_name.is_empty()
            && blocked.endpoint.is_empty()
            && blocked.active.is_empty()
    );
    assert!(blocked.source.is_empty() && !blocked.trusted && blocked.current_trust.is_empty());
    assert_eq!(fs::read(&f.file)?, original);
    db.execute("UPDATE proxy_config SET enabled=0", [])?;
    let fresh = app.handle("preview", "")?;
    assert_ne!(relay.token, fresh.token);
    let synced = app.handle("confirm", &fresh.token)?;
    assert!(synced.trusted && synced.provider == "custom");
    assert_ne!(fs::read(&f.file)?, original);
    Ok(())
}

#[test]
fn sync_reports_real_sessions_and_retries_on_unlock_even_if_lock_file_remains() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let other = "00000000-0000-4000-8000-000000000011";
    Connection::open(f.home.join("state_5.sqlite"))?.execute(
        "INSERT INTO threads VALUES(?1,0,'custom',NULL,NULL,'Independent session')",
        [other],
    )?;
    let header = json!({"type":"session_meta","payload":{"model_provider":"custom","id":other}});
    let other_file = f.home.join(format!("sessions/rollout-{other}.jsonl"));
    fs::write(&other_file, format!("{header}\n"))?;
    let original = fs::read(&f.file)?;
    let lock = f.home.join(format!("thread-writer-locks/{ID}.lock"));
    let held = fs::File::create(&lock)?;
    held.try_lock()?;
    let events = std::cell::RefCell::new(Vec::new());
    let report = |n, total| events.borrow_mut().push((n, total));
    let bind = app.handle_with_progress("previewBind", "", &report)?;
    assert_eq!(events.take(), [(0, 2), (1, 2), (2, 2)]);
    assert_eq!((bind.threads, bind.busy), (2, 1));
    assert_eq!(bind.busy_titles, ["Synthetic only"]);
    let waiting = app.handle_with_progress("confirm", &bind.token, &report)?;
    assert_eq!(events.take(), [(0, 1), (1, 1)]);
    assert_eq!((waiting.threads, waiting.busy), (1, 1));
    assert_eq!(fs::read(&f.file)?, original);
    assert!(fs::read_to_string(&other_file)?.contains("openai"));
    let scan = app.handle("sessions", "")?;
    assert_eq!(
        (scan.scan_checked, scan.scan_busy, scan.scan_failed),
        (2, 0, 0)
    );
    drop(held);
    assert!(lock.is_file());
    app.tick_with_progress(&report);
    std::thread::sleep(std::time::Duration::from_millis(420));
    app.tick_with_progress(&report);
    assert_eq!(events.take(), [(0, 1), (1, 1)]);
    assert_eq!(app.snapshot().status, "synced");
    assert!(app.snapshot().busy_titles.is_empty());
    assert_ne!(fs::read(&f.file)?, original);
    Ok(())
}

#[test]
fn temporary_index_writer_does_not_permanently_pause_a_trusted_sync() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute("UPDATE threads SET model_provider='custom'", [])?;
    let preview = app.handle("preview", "")?;
    assert!(preview.trusted);
    db.execute_batch("BEGIN IMMEDIATE")?;
    assert_eq!(
        app.handle("confirm", &preview.token)
            .unwrap_err()
            .to_string(),
        "index_busy"
    );
    assert!(!app.snapshot().paused);
    db.execute_batch("ROLLBACK")?;
    app.tick();
    std::thread::sleep(std::time::Duration::from_millis(420));
    app.tick();
    assert_eq!(app.snapshot().status, "synced");
    let provider: String =
        db.query_row("SELECT model_provider FROM threads", [], |row| row.get(0))?;
    assert_eq!(provider, "openai");
    Ok(())
}

#[test]
fn backup_actions_confirm_one_id_and_apply_only_the_previewed_count() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;
    f.relay("relay.example.test")?;
    approve_provider(&mut app)?;
    let relay = app.handle("preview", "")?;
    app.handle("confirm", &relay.token)?;
    f.official_login("user-one", "lin@example.invalid", "Lin")?;
    let official = app.handle("preview", "")?;
    let s = app.handle("confirm", &official.token)?;
    let entries = s.backup.entries;
    assert_eq!(entries.len(), 3);
    assert!(f
        .backup_root()
        .join(&entries[0].id)
        .join("manifest.json")
        .is_file());
    assert!(!f.home.join("provider-sync-backups").exists());
    assert_eq!(s.retention_count, 0);
    assert!(app.handle("previewRetentionCount", "2").is_err());
    assert!(app.handle("previewDeleteBackup", &entries[0].id).is_err());
    assert!(app.handle("previewDeleteBackup", "../unsafe").is_err());
    let old = &entries[1].id;
    let first = app.handle("previewDeleteBackup", old)?;
    assert_eq!(app.handle("cancel", "")?.backup.entries.len(), 3);
    assert!(app.handle("deleteBackup", &first.token).is_err());
    let fresh = app.handle("previewDeleteBackup", old)?;
    let remaining = app.handle("deleteBackup", &fresh.token)?;
    assert_eq!(
        remaining.backup.entries,
        [entries[0].clone(), entries[2].clone()]
    );
    assert!(app.handle("deleteBackup", &fresh.token).is_err());
    let limit = app.handle("previewRetentionCount", "1")?;
    assert_eq!(limit.backup.expired, 1);
    assert_eq!(limit.backup.entries.len(), 2);
    let applied = app.handle("retention", &limit.token)?;
    assert_eq!(applied.backup.entries, [entries[0].clone()]);
    assert_eq!(applied.retention_count, 1);
    drop(app);
    let mut restarted = f.service()?;
    assert_eq!(restarted.snapshot().retention_count, 1);
    f.relay("relay.example.test")?;
    assert!(restarted.handle("refresh", "")?.provider_trusted);
    let relay = restarted.handle("preview", "")?;
    let next = restarted.handle("confirm", &relay.token)?;
    assert_eq!(next.backup.entries.len(), 1);
    assert_ne!(next.backup.entries[0].id, entries[0].id);
    Ok(())
}

#[test]
fn automatic_sync_waits_for_stability_and_never_authorizes_a_new_endpoint() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let p = app.handle("previewBind", "")?;
    app.handle("confirm", &p.token)?;
    let original = fs::read(&f.file)?;
    f.relay("relay.example")?;
    let settle = |app: &mut Service| {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(400));
        app.tick();
    };
    settle(&mut app);
    assert_eq!(app.snapshot().status, "waiting");
    assert_eq!(fs::read(&f.file)?, original);
    approve_provider(&mut app)?;
    let p = app.handle("preview", "")?;
    assert_eq!(p.source, "last");
    app.handle("confirm", &p.token)?;
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute("UPDATE threads SET model_provider='openai'", [])?;
    let provider = || {
        db.query_row("SELECT model_provider FROM threads", [], |r| {
            r.get::<_, String>(0)
        })
    };
    app.tick();
    assert_eq!(provider()?, "openai");
    std::thread::sleep(std::time::Duration::from_millis(400));
    app.tick();
    assert_eq!(provider()?, "custom");
    f.relay("other.example")?;
    settle(&mut app);
    assert_eq!(app.snapshot().status, "waiting");
    assert!(!app.snapshot().trusted);
    Ok(())
}

#[test]
fn mac_preview_needs_explicit_consent_separate_from_target_authorization() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = Service::new(f.user.clone(), f.state.clone())?;
    let initial = app.handle("refresh", "")?;
    assert_eq!(initial.writable, !cfg!(target_os = "macos"));
    assert!(initial.paused && initial.trusts.is_empty());
    if initial.mac {
        let p = app.handle("previewBind", "")?;
        assert!(app.handle("confirm", &p.token).is_err());
        let s = app.handle("enableWrites", "yes")?;
        assert!(s.writable && s.trusts.is_empty() && s.paused);
    } else {
        assert!(app.handle("enableWrites", "yes").is_err());
    }
    Ok(())
}

#[test]
fn repair_scan_is_read_only_and_rechecks_the_selected_session_before_writing() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let binding = app.handle("previewBind", "")?;
    app.handle("confirm", &binding.token)?;
    app.handle("pause", "")?;
    let original = fs::read(&f.file)?;
    fs::write(
        f.home.join("session_index.jsonl"),
        json!({"id":ID,"thread_name":"整理发布说明"}).to_string(),
    )?;
    let clean = app.handle("sessions", "")?;
    assert_eq!(
        (clean.scan_checked, clean.scan_busy, clean.scan_failed),
        (1, 0, 0)
    );
    assert!(clean.sessions.is_empty() && clean.token.is_empty());
    let hit = json!({"type":"response_item","payload":{"type":"reasoning","id":"rs_gw_0","summary":[{"type":"summary_text","text":"Thinking..."}]}});
    let with_hits = [original.as_slice(), format!("{hit}\r\n{hit}\n").as_bytes()].concat();
    fs::write(&f.file, &with_hits)?;
    let list = app.handle("sessions", "")?;
    assert_eq!(list.scan_checked, 1);
    assert_eq!(list.sessions.len(), 1);
    assert_eq!(list.sessions[0].title, "整理发布说明");
    assert_eq!(list.sessions[0].hits, 2);
    assert_eq!(fs::read(&f.file)?, with_hits);
    assert_eq!(list.backup.completed_count, clean.backup.completed_count);
    // The session may have changed between the scan and the click.
    fs::write(&f.file, &original)?;
    let selection = json!([list.sessions[0].id]).to_string();
    let preview = app.handle("previewRepair", &selection)?;
    assert_eq!(preview.repairs, 0);
    assert!(preview.sessions.is_empty());
    let after = app.handle("cancel", "")?;
    assert_eq!(after.status, "paused");
    assert!(after.trusted);
    assert!(app.handle("previewRepair", &selection).is_err());
    assert!(app.handle("repair", &preview.token).is_err());
    assert_eq!(fs::read(&f.file)?, original);
    assert_eq!(
        app.snapshot().backup.completed_count,
        list.backup.completed_count
    );
    fs::write(&f.file, &with_hits)?;
    app.handle("sessions", "")?;
    let preview = app.handle("previewRepair", &selection)?;
    assert_eq!(preview.repairs, 2);
    assert!(preview.sessions.is_empty() && preview.scan_checked == 0);
    app.handle("cancel", "")?;
    assert_eq!(fs::read(&f.file)?, with_hits);
    app.handle("sessions", "")?;
    let preview = app.handle("previewRepair", &selection)?;
    let repaired = app.handle("repair", &preview.token)?;
    assert!(repaired.paused);
    let after = fs::read(&f.file)?;
    assert_eq!(after.len(), with_hits.len());
    assert!(after.starts_with(&original));
    assert!(!String::from_utf8(after)?.contains("rs_gw_0"));
    let clean = app.handle("sessions", "")?;
    assert!(clean.sessions.is_empty() && clean.scan_checked == 1);
    Ok(())
}

#[test]
fn auto_scan_includes_archives_and_repair_changes_only_the_chosen_match() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let binding = app.handle("previewBind", "")?;
    app.handle("confirm", &binding.token)?;
    app.handle("pause", "")?;
    let archived = "00000000-0000-4000-8000-000000000011";
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute(
        "INSERT INTO threads VALUES(?1,1,'openai',NULL,NULL,'Archive')",
        [archived],
    )?;
    let file = f
        .home
        .join(format!("archived_sessions/rollout-{archived}.jsonl.zst"));
    let header = json!({"type":"session_meta","payload":{"model_provider":"openai","id":archived}});
    let hit = json!({"type":"response_item","payload":{"type":"reasoning","id":"rs_gw_0","summary":[{"type":"summary_text","text":"Thinking..."}]}});
    fs::write(
        &file,
        zstd::encode_all(format!("{header}\n{hit}\n").as_bytes(), 1)?,
    )?;
    let active = format!("{}{hit}\n", fs::read_to_string(&f.file)?);
    fs::write(&f.file, &active)?;
    let held = fs::File::create(f.home.join(format!("thread-writer-locks/{ID}.lock")))?;
    held.try_lock()?;
    let partial = app.handle("sessions", "")?;
    assert_eq!(
        (
            partial.scan_checked,
            partial.scan_busy,
            partial.sessions.len()
        ),
        (1, 1, 1)
    );
    assert!(partial.sessions[0].archived && partial.sessions[0].id == archived);
    drop(held);
    let list = app.handle("sessions", "")?;
    assert_eq!(
        (list.scan_checked, list.scan_busy, list.sessions.len()),
        (2, 0, 2)
    );
    let preview = app.handle("previewRepair", &json!([archived]).to_string())?;
    assert_eq!(preview.repairs, 1);
    app.handle("repair", &preview.token)?;
    assert_eq!(fs::read_to_string(&f.file)?, active);
    let remaining = app.handle("sessions", "")?;
    assert_eq!((remaining.scan_checked, remaining.sessions.len()), (2, 1));
    assert_eq!(remaining.sessions[0].id, ID);
    fs::write(&f.file, format!("{active}{{\"id\":\"rs_gw_0\""))?;
    let skipped = app.handle("sessions", "")?;
    assert_eq!((skipped.scan_checked, skipped.scan_failed), (1, 1));
    assert!(skipped.sessions.is_empty());
    Ok(())
}

#[test]
fn one_confirmation_repairs_only_the_selected_batch_and_creates_one_backup() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let binding = app.handle("previewBind", "")?;
    app.handle("confirm", &binding.token)?;
    app.handle("pause", "")?;
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    let archive = "00000000-0000-4000-8000-000000000021";
    let other = "00000000-0000-4000-8000-000000000022";
    let hit = json!({"type":"response_item","payload":{"type":"reasoning","id":"rs_gw_0","summary":[{"type":"summary_text","text":"Thinking..."}]}});
    let active = format!("{}{hit}\n{hit}\r\n", fs::read_to_string(&f.file)?);
    fs::write(&f.file, &active)?;
    let header =
        |id: &str| json!({"type":"session_meta","payload":{"model_provider":"openai","id":id}});
    let archived_path = f
        .home
        .join(format!("archived_sessions/rollout-{archive}.jsonl.zst"));
    let archived = zstd::encode_all(format!("{}\n{hit}\n", header(archive)).as_bytes(), 1)?;
    fs::write(&archived_path, &archived)?;
    let other_path = f.home.join(format!("sessions/rollout-{other}.jsonl"));
    let unselected = format!("{}\n{hit}\n", header(other));
    fs::write(&other_path, &unselected)?;
    for (id, flag) in [(archive, 1), (other, 0)] {
        db.execute(
            "INSERT INTO threads VALUES(?1,?2,'openai',NULL,NULL,'Duplicate title')",
            params![id, flag],
        )?;
    }
    let selection = json!([archive, ID]).to_string();
    let progress = std::cell::RefCell::new(Vec::new());
    let report = |done, total| progress.borrow_mut().push((done, total));
    let scan = app.handle_with_progress("sessions", "", &report)?;
    assert_eq!(progress.take(), [(0, 3), (1, 3), (2, 3), (3, 3)]);
    assert_eq!(scan.sessions.len(), 3);
    let before_count = scan.backup.completed_count;
    let untouched = || -> Result<()> {
        assert_eq!(fs::read_to_string(&f.file)?, active);
        assert_eq!(fs::read(&archived_path)?, archived);
        assert_eq!(fs::read_to_string(&other_path)?, unselected);
        Ok(())
    };
    for invalid in [
        json!([]),
        json!([ID, ID]),
        json!([ID, "unknown"]),
        json!(ID),
        json!([""]),
        json!(["*"]),
        json!([ID, 1]),
    ] {
        assert!(app.handle("previewRepair", &invalid.to_string()).is_err());
        assert!(app.snapshot().token.is_empty());
    }
    app.handle("sessions", "")?;
    let preview = app.handle("previewRepair", &selection)?;
    assert_eq!(
        (
            preview.threads,
            preview.archives,
            preview.files,
            preview.repairs,
            preview.rows
        ),
        (2, 1, 2, 3, 0)
    );
    assert!(!preview.token.is_empty());
    untouched()?;
    let cancelled = app.handle("cancel", "")?;
    assert_eq!(cancelled.backup.completed_count, before_count);
    assert!(app.handle("repair", &preview.token).is_err());
    untouched()?;

    // Losing one target between scan and preview must not silently shrink the batch.
    app.handle("sessions", "")?;
    fs::write(
        &archived_path,
        zstd::encode_all(format!("{}\n", header(archive)).as_bytes(), 1)?,
    )?;
    assert!(app.handle("previewRepair", &selection).is_err());
    fs::write(&archived_path, &archived)?;
    untouched()?;

    // Equal aggregate counts must not hide a per-session change.
    app.handle("sessions", "")?;
    fs::write(&f.file, active.strip_suffix(&format!("{hit}\r\n")).unwrap())?;
    fs::write(
        &archived_path,
        zstd::encode_all(format!("{}\n{hit}\n{hit}\n", header(archive)).as_bytes(), 1)?,
    )?;
    assert!(app.handle("previewRepair", &selection).is_err());
    fs::write(&f.file, &active)?;
    fs::write(&archived_path, &archived)?;

    // A newly acquired writer lock must leave even the other selected file intact.
    app.handle("sessions", "")?;
    let preview = app.handle("previewRepair", &selection)?;
    let held = fs::File::create(f.home.join(format!("thread-writer-locks/{archive}.lock")))?;
    held.try_lock()?;
    assert!(app
        .handle_with_progress("repair", &preview.token, &report)
        .is_err());
    assert_eq!(progress.take(), [(0, 2)]);
    drop(held);
    untouched()?;
    assert_eq!(app.snapshot().backup.completed_count, before_count);

    app.handle("sessions", "")?;
    let preview = app.handle("previewRepair", &selection)?;
    let appended = format!("{active}{{\"type\":\"event_msg\",\"text\":\"new message\"}}\n");
    fs::write(&f.file, &appended)?;
    assert!(app.handle("repair", &preview.token).is_err());
    assert_eq!(fs::read_to_string(&f.file)?, appended);
    assert_eq!(fs::read(&archived_path)?, archived);
    assert_eq!(app.snapshot().backup.completed_count, before_count);
    fs::write(&f.file, &active)?;

    app.handle("sessions", "")?;
    let preview = app.handle("previewRepair", &selection)?;
    let written = app.handle_with_progress("repair", &preview.token, &report)?;
    assert_eq!(progress.take(), [(0, 2), (1, 2), (2, 2)]);
    assert!(written.paused);
    assert_eq!(written.backup.completed_count, before_count + 1);
    assert_eq!(fs::read_to_string(&other_path)?, unselected);
    let after = fs::read_to_string(&f.file)?;
    assert_eq!(after.len(), active.len());
    assert!(!after.contains("rs_gw_0"));
    let archive_after = String::from_utf8(zstd::decode_all(fs::File::open(&archived_path)?)?)?;
    assert!(!archive_after.contains("rs_gw_0"));
    assert_eq!(
        archive_after.len(),
        zstd::decode_all(archived.as_slice())?.len()
    );
    assert!(app.handle("repair", &preview.token).is_err());
    let remaining = app.handle("sessions", "")?;
    assert_eq!(remaining.sessions.len(), 1);
    assert_eq!(remaining.sessions[0].id, other);
    Ok(())
}

#[test]
fn repair_selection_is_scoped_to_the_scan_even_when_both_targets_are_trusted() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let binding = app.handle("previewBind", "")?;
    app.handle("confirm", &binding.token)?;
    f.relay("relay.example")?;
    approve_provider(&mut app)?;
    let relay = app.handle("preview", "")?;
    app.handle("confirm", &relay.token)?;
    app.handle("pause", "")?;
    let hit = json!({"type":"response_item","payload":{"type":"reasoning","id":"rs_gw_0","summary":[{"type":"summary_text","text":"Thinking..."}]}});
    let contents = format!("{}{hit}\n", fs::read_to_string(&f.file)?);
    fs::write(&f.file, &contents)?;
    let list = app.handle("sessions", "")?;
    assert_eq!(list.sessions.len(), 1);
    f.official_login("user-one", "person@example.invalid", "Test")?;
    let ids = json!([ID]).to_string();
    assert!(app.handle("previewRepair", &ids).is_err());
    assert!(app.snapshot().token.is_empty());
    assert_eq!(fs::read_to_string(&f.file)?, contents);
    let next = app.handle("sessions", "")?;
    assert!(next.trusted);
    assert_eq!(app.handle("previewRepair", &ids)?.repairs, 1);
    Ok(())
}

#[test]
fn path_previews_require_explicit_confirmation_and_preserve_sessions() -> Result<()> {
    let f = Fixture::new()?;
    let other = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    let original = app.handle("confirm", &bind.token)?;
    let settings = f.state.join("settings.json");
    let saved = fs::read(&settings)?;
    let sessions = (fs::read(&f.file)?, fs::read(&other.file)?);
    for (action, target) in [("setHome", &other.home), ("setCc", &other.cc)] {
        let preview = app.handle(action, target.to_str().unwrap())?;
        let proposed = preview.path_change.as_ref().unwrap();
        assert!(!preview.token.is_empty());
        assert_eq!(preview.primary, original.primary);
        assert_eq!(preview.home, original.home);
        assert_eq!(preview.cc, original.cc);
        assert_eq!(proposed.home != original.home, action == "setHome");
        assert_eq!(proposed.cc != original.cc, action == "setCc");
        assert_eq!(fs::read(&settings)?, saved);
        let cancelled = app.handle("cancel", "")?;
        assert_eq!(cancelled.trusts, original.trusts);
        assert!(cancelled.path_change.is_none());
        assert!(app.handle("confirmPaths", &preview.token).is_err());
        assert_eq!(fs::read(&settings)?, saved);
    }

    let preview = app.handle("setHome", other.home.to_str().unwrap())?;
    assert!(app.handle("confirm", &preview.token).is_err());
    let switched = app.handle("confirmPaths", &preview.token)?;
    assert_eq!(switched.home, preview.path_change.unwrap().home);
    assert!(switched.primary.is_empty() && switched.trusts.is_empty() && switched.paused);
    assert!(app.handle("confirmPaths", &preview.token).is_err());
    let reset = app.handle("resetPaths", "")?;
    assert_eq!(reset.path_change.as_ref().unwrap().home, original.home);
    assert_eq!(reset.home, switched.home);
    let after = app.handle("confirmPaths", &reset.token)?;
    assert_eq!(after.home, original.home);
    assert_eq!(sessions, (fs::read(&f.file)?, fs::read(&other.file)?));
    Ok(())
}

#[test]
fn path_preview_rejects_a_removed_folder_during_initial_setup() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let other = Fixture::new()?;
    let preview = app.handle("setHome", other.home.to_str().unwrap())?;
    assert!(preview.path_change.is_some());
    drop(other);
    assert_eq!(
        app.handle("confirmPaths", &preview.token)
            .unwrap_err()
            .to_string(),
        "path_invalid"
    );
    assert!(app.snapshot().path_change.is_none());
    assert_eq!(app.snapshot().home, preview.home);
    Ok(())
}

#[test]
fn path_preview_rechecks_resolved_directories_before_reset() -> Result<()> {
    let f = Fixture::new()?;
    let other = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    let original = app.handle("confirm", &bind.token)?;
    let preview = app.handle("setCc", other.cc.to_str().unwrap())?;
    let saved = fs::read(f.state.join("settings.json"))?;
    fs::write(
        f.cc.join("settings.json"),
        serde_json::to_vec(&json!({
            "currentProviderCodex": "main", "codexConfigDir": other.home
        }))?,
    )?;
    assert_eq!(
        app.handle("confirmPaths", &preview.token)
            .unwrap_err()
            .to_string(),
        "preview_changed"
    );
    assert_eq!(app.snapshot().primary, original.primary);
    assert_eq!(fs::read(f.state.join("settings.json"))?, saved);
    Ok(())
}

#[test]
fn invalid_directory_or_reselecting_current_directory_preserves_the_binding() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let p = app.handle("previewBind", "")?;
    let s = app.handle("confirm", &p.token)?;
    assert_eq!(
        app.handle("setHome", f.state.to_str().unwrap())
            .unwrap_err()
            .to_string(),
        "codex_path_invalid"
    );
    assert_eq!(
        app.handle("setCc", f.state.to_str().unwrap())
            .unwrap_err()
            .to_string(),
        "cc_path_invalid"
    );
    let unchanged = app.handle("setHome", f.home.to_str().unwrap())?;
    assert_eq!(unchanged.primary, s.primary);
    assert_eq!(unchanged.trusts, s.trusts);
    assert!(unchanged.path_change.is_none() && unchanged.token.is_empty());
    assert_ne!(unchanged.message, "paths_changed");
    assert_ne!(unchanged.message, "paths_reset");
    Ok(())
}

#[test]
fn trusts_match_exact_provider_records_handle_rename_and_revoke_scope() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    let bound = app.handle("confirm", &bind.token)?;
    let official_trust_id = bound.trusts[0].id.clone();

    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    let set_relay = |id: &str, name: &str, url: &str| -> Result<()> {
        let config = format!(
            "model_provider='custom'\n[model_providers.custom]\nname='custom'\nbase_url='{url}'\nexperimental_bearer_token='{KEY}'"
        );
        let settings = json!({"config": config, "auth": {"OPENAI_API_KEY": KEY}}).to_string();
        db.execute(
            "UPDATE providers SET is_current=0 WHERE app_type='codex'",
            [],
        )?;
        db.execute(
            "INSERT OR REPLACE INTO providers VALUES(?1,'codex',?2,'third_party',?3,1,0,'{}')",
            params![id, name, settings],
        )?;
        fs::write(
            f.cc.join("settings.json"),
            json!({"currentProviderCodex": id, "unifyCodexSessionHistory": false}).to_string(),
        )?;
        fs::write(f.home.join("config.toml"), config)?;
        if f.home.join("auth.json").exists() {
            fs::remove_file(f.home.join("auth.json"))?;
        }
        Ok(())
    };

    // Same display name, different API paths on the same host.
    set_relay(
        "relay-a",
        "Shared Gateway",
        "https://gw.example.test:8443/team-a/v1",
    )?;
    approve_provider(&mut app)?;
    let snap_a = app.handle("preview", "")?;
    assert_eq!(snap_a.provider_name, "Shared Gateway");
    assert_eq!(snap_a.endpoint, "https://gw.example.test:8443/team-a/v1");
    let confirmed_a = app.handle("confirm", &snap_a.token)?;
    let trust_a = confirmed_a.current_trust.clone();

    // Renaming in CC Switch does not break trust or preview confirmation.
    db.execute(
        "UPDATE providers SET name='Renamed Gateway' WHERE id='relay-a'",
        [],
    )?;
    let renamed = app.handle("refresh", "")?;
    assert!(renamed.trusted);
    assert_eq!(renamed.current_trust, trust_a);
    assert_eq!(renamed.provider_name, "Renamed Gateway");

    // Second relay: same name & same host, different path.
    set_relay(
        "relay-b",
        "Renamed Gateway",
        "https://gw.example.test:8443/team-b/v1",
    )?;
    approve_provider(&mut app)?;
    let snap_b = app.handle("preview", "")?;
    assert!(!snap_b.trusted);
    assert_eq!(snap_b.endpoint, "https://gw.example.test:8443/team-b/v1");
    let confirmed_b = app.handle("confirm", &snap_b.token)?;
    let trust_b = confirmed_b.current_trust.clone();
    assert_ne!(trust_a, trust_b);
    assert_eq!(confirmed_b.trusts.len(), 3);
    let item_a = confirmed_b.trusts.iter().find(|t| t.id == trust_a).unwrap();
    let item_b = confirmed_b.trusts.iter().find(|t| t.id == trust_b).unwrap();
    assert_eq!(item_a.endpoint, "https://gw.example.test:8443/team-a/v1");
    assert_eq!(item_b.endpoint, "https://gw.example.test:8443/team-b/v1");
    assert!(!item_a.current && item_b.current);

    // Revoking a non-current trust must NOT pause auto-sync for the current target.
    let after_other = app.handle("revoke", &official_trust_id)?;
    assert!(!after_other.paused && after_other.trusted && after_other.current_trust == trust_b);

    // Removing relay-a from CC Switch falls back to host-only without borrowing relay-b's path.
    db.execute("DELETE FROM providers WHERE id='relay-a'", [])?;
    let refreshed = app.handle("refresh", "")?;
    let removed_a = refreshed.trusts.iter().find(|t| t.id == trust_a).unwrap();
    assert!(removed_a.endpoint.is_empty());
    assert!(removed_a.provider_name.is_empty());
    assert_eq!(removed_a.host, "gw.example.test:8443");

    // Revoking the current trust pauses auto-sync immediately.
    let after_current = app.handle("revoke", &trust_b)?;
    assert!(after_current.paused && !after_current.trusted);

    // Verify no URL or provider display name was persisted in settings.json.
    drop(app);
    for entry in fs::read_dir(&f.state)? {
        let path = entry?.path();
        if path.is_file() {
            let text = String::from_utf8_lossy(&fs::read(path)?).into_owned();
            for secret in [
                "Renamed Gateway",
                "Shared Gateway",
                "/team-a/v1",
                "/team-b/v1",
            ] {
                assert!(!text.contains(secret), "unexpectedly persisted {secret}");
            }
        }
    }
    Ok(())
}

#[test]
fn display_profiles_are_complete_and_only_trusted_identities_persist() -> Result<()> {
    let f = Fixture::new()?;
    login_as(
        &f.home,
        "user-one",
        "person@example.invalid",
        Some("林\u{202e}小明"),
    )?;
    let mut app = f.service()?;
    let first = app.snapshot();
    assert!(first.login.starts_with("user-") && first.login.contains(" · ws-"));
    assert!(!first.login.contains('@') && !first.login.contains("林"));
    assert_eq!(first.profiles.len(), 1);
    assert_eq!(first.profiles[0].id, first.login);
    assert_eq!(first.profiles[0].name, "林小明");
    assert_eq!(first.profiles[0].email, "person@example.invalid");

    let bind = app.handle("previewBind", "")?;
    assert_eq!(bind.primary, first.login);
    let bound = app.handle("confirm", &bind.token)?;
    assert_eq!(bound.primary, first.login);
    assert_eq!(bound.login, first.login);
    assert_eq!(bound.current_trust, bound.trusts[0].id);

    f.relay("relay.example")?;
    let relay = app.handle("refresh", "")?;
    assert!(relay.login.is_empty());
    assert!(relay.current_trust.is_empty());
    assert_eq!(relay.primary, first.login);
    assert_eq!(relay.active, first.login);
    assert_eq!(relay.profiles.len(), 1);
    assert_eq!(relay.profiles[0].name, "林小明");
    assert_eq!(relay.profiles[0].email, "person@example.invalid");
    let serialized = serde_json::to_value(&relay)?;
    assert_eq!(serialized["profiles"][0]["id"], serialized["active"]);
    assert_eq!(serialized["profiles"][0]["email"], "person@example.invalid");

    f.official_login("user-two", "second@example.invalid", "Second User")?;
    let second = app.handle("refresh", "")?;
    assert!(second.login.starts_with("user-") && second.login != first.login);
    assert_eq!(second.primary, first.login);
    assert_eq!(second.login, second.active);
    assert_eq!(second.profiles.len(), 2);
    let related = [&second.primary, &second.login, &second.active];
    assert!(second
        .profiles
        .iter()
        .all(|profile| related.iter().any(|id| id.as_str() == profile.id.as_str())));
    let old_primary = second
        .profiles
        .iter()
        .find(|profile| profile.id == first.login)
        .ok_or_else(|| anyhow::anyhow!("missing_primary_profile"))?;
    assert_eq!(old_primary.name, "林小明");
    assert_eq!(old_primary.email, "person@example.invalid");
    let new_login = second
        .profiles
        .iter()
        .find(|profile| profile.id == second.login)
        .ok_or_else(|| anyhow::anyhow!("missing_login_profile"))?;
    assert_eq!(new_login.name, "Second User");
    assert_eq!(new_login.email, "second@example.invalid");

    // A previously returned snapshot still belongs to its old account.
    assert_eq!(first.login, first.profiles[0].id);
    assert_eq!(first.profiles[0].email, "person@example.invalid");
    assert_ne!(first.profiles[0].id, new_login.id);
    drop(app); // Windows denies reads of the live instance lock.
    for entry in fs::read_dir(&f.state)? {
        let path = entry?.path();
        if path.is_file() {
            let persisted = String::from_utf8_lossy(&fs::read(path)?).into_owned();
            #[cfg(windows)]
            assert!(!persisted.contains("林小明") && !persisted.contains("person@example.invalid"));
            for private in ["Second User", "second@example.invalid", KEY] {
                assert!(!persisted.contains(private), "profile data was persisted");
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(f.state.join("settings.json"))?
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    let restored = f.service()?.snapshot();
    assert!(restored
        .profiles
        .iter()
        .any(|p| p.name == "林小明" && p.id == first.login));
    Ok(())
}

#[test]
fn trusted_display_survives_rotation_restart_and_partial_claims_until_last_revoke() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    f.official_login("user-two", "two@example.invalid", "Two")?;
    let p = app.handle("preview", "")?;
    let two = approve_new_owner(&mut app, &p)?;
    let p = app.handle("previewRule", "follow")?;
    let follow = app.handle("confirm", &p.token)?;
    login_as(&f.home, "user-two", "two@example.invalid", None)?;
    app.handle("refresh", "")?;
    f.official_login("user-three", "three@example.invalid", "Three")?;
    let switched = app.handle("refresh", "")?;
    assert!(switched
        .profiles
        .iter()
        .any(|p| p.name == "Two" && p.id == two.login));
    drop(app);
    let mut app = f.service()?;
    assert!(app
        .snapshot()
        .profiles
        .iter()
        .any(|p| p.name == "Two" && p.id == two.login));
    let kept = app.handle("revoke", &two.current_trust)?;
    assert!(kept.profiles.iter().any(|p| p.name == "Two"));
    app.handle("revoke", &follow.current_trust)?;
    drop(app);
    assert!(!f
        .service()?
        .snapshot()
        .profiles
        .iter()
        .any(|p| p.name == "Two"));
    Ok(())
}

fn managed_account(user: &str, workspace: &str, name: &str) -> serde_json::Value {
    let claims = json!({"name": name, "email": "first@example.invalid",
        "https://api.openai.com/auth": {"chatgpt_user_id":user, "chatgpt_account_id":workspace}});
    json!({"account_id":"managed-first", "chatgpt_account_id":workspace,
        "email":"first@example.invalid", "refresh_token": KEY,
        "id_token":format!("eyJhbGciOiJub25lIn0.{}.x",URL_SAFE_NO_PAD.encode(claims.to_string()))})
}

fn write_managed(f: &Fixture, account: serde_json::Value) -> Result<()> {
    fs::write(f.cc.join("codex_oauth_auth.json"), json!({
        "version":2,"accounts":{"managed-first":account, "unrelated":{"email":"other@example.invalid"}}
    }).to_string())?;
    Ok(())
}

fn clear_display_cache(f: &Fixture) -> Result<()> {
    let path = f.state.join("settings.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    value.as_object_mut().unwrap().remove("display_profiles");
    fs::write(path, serde_json::to_vec(&value)?)?;
    Ok(())
}

fn historical_fixture() -> Result<Fixture> {
    let f = Fixture::new()?;
    bound_service(&f)?.handle("pause", "")?;
    clear_display_cache(&f)?;
    Connection::open(f.cc.join("cc-switch.db"))?.execute_batch(
        r#"UPDATE providers SET is_current=0, meta='{"authBinding":{"source":"managed_account","authProvider":"codex_oauth","accountId":"managed-first"}}';
        INSERT INTO providers VALUES('now','codex','Official','official','{}',1,0,'{}');"#)?;
    fs::write(
        f.cc.join("settings.json"),
        r#"{"currentProviderCodex":"now","unifyCodexSessionHistory":false}"#,
    )?;
    login_as(
        &f.home,
        "user-two",
        "second@example.invalid",
        Some("Second"),
    )?;
    Ok(f)
}

#[test]
fn managed_profiles_fill_old_trust_on_start_and_refresh_without_switching_or_syncing() -> Result<()>
{
    let f = historical_fixture()?;
    let index = f.home.join("state_5.sqlite");
    let auth = f.home.join("auth.json");
    let files = [&f.file, &index, &auth];
    let before = files.map(|p| fs::read(p).unwrap());
    let first = managed_account("user-one", ACCOUNT, "First");
    write_managed(&f, first.clone())?;
    let mut app = f.service()?;
    let old = app.snapshot();
    assert!(old.paused && !old.trusted && old.active == old.login && old.primary != old.login);
    assert_eq!(old.profiles.len(), 2);
    assert!(old
        .profiles
        .iter()
        .any(|p| p.id == old.primary && p.name == "First" && p.email == "first@example.invalid"));
    assert!(old
        .profiles
        .iter()
        .any(|p| p.id == old.login && p.name == "Second" && p.email == "second@example.invalid"));
    let path = f.state.join("settings.json");
    let saved = fs::read_to_string(&path)?;
    let public = serde_json::to_string(&old)?;
    for private in [
        KEY,
        first["id_token"].as_str().unwrap(),
        "managed-first",
        "other@example.invalid",
    ] {
        assert!(!saved.contains(private) && !public.contains(private));
    }
    #[cfg(windows)]
    assert!(!saved.contains("first@example.invalid"));
    let mut expected: serde_json::Value = serde_json::from_str(&saved)?;
    expected.as_object_mut().unwrap().remove("display_profiles");

    write_managed(&f, managed_account("user-one", ACCOUNT, "New Name"))?;
    let updated = app.tick().expect("profile change should reach the window");
    assert!(updated
        .profiles
        .iter()
        .any(|p| p.id == old.primary && p.name == "New Name"));
    assert_eq!(updated.trusts, old.trusts);
    assert_eq!(updated.last_sync, old.last_sync);
    assert_eq!(updated.active, old.login);
    let mut after: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    after.as_object_mut().unwrap().remove("display_profiles");
    assert_eq!(expected, after);
    assert_eq!(before, files.map(|p| fs::read(p).unwrap()));
    let saved = fs::read(&path)?;
    app.handle("refresh", "")?;
    assert_eq!(fs::read(&path)?, saved);
    drop(app);
    fs::write(f.cc.join("codex_oauth_auth.json"), "{")?;
    assert_eq!(f.service()?.snapshot().profiles, updated.profiles);
    fs::remove_file(f.cc.join("codex_oauth_auth.json"))?;
    let mut fallback = f.service()?;
    assert_eq!(fallback.snapshot().profiles, updated.profiles);
    write_managed(&f, first)?;
    fallback.handle("revoke", &old.trusts[0].id)?;
    fallback.tick();
    assert!(!fallback
        .snapshot()
        .profiles
        .iter()
        .any(|p| p.id == old.primary));
    drop(fallback);
    assert!(!f
        .service()?
        .snapshot()
        .profiles
        .iter()
        .any(|p| p.id == old.primary));
    Ok(())
}

#[test]
fn managed_profiles_reject_conflicts_and_do_not_trust_short_labels() -> Result<()> {
    let f = historical_fixture()?;
    let valid = managed_account("user-one", ACCOUNT, "First");
    let mut app = f.service()?;
    let mut bad_mail = valid.clone();
    bad_mail["email"] = json!("different@example.invalid");
    let mut bad_id = valid.clone();
    bad_id["account_id"] = json!("different-account");
    let mut bad_workspace = valid.clone();
    bad_workspace["chatgpt_account_id"] = json!(ID);
    for invalid in [
        bad_mail,
        bad_id,
        bad_workspace,
        managed_account("user-two", ACCOUNT, "Other"),
        managed_account("user-one", ID, "Other"),
    ] {
        write_managed(&f, invalid)?;
        let snapshot = app.handle("refresh", "")?;
        assert!(snapshot.paused && !snapshot.trusted && snapshot.profiles.len() == 1);
        assert_eq!(snapshot.profiles[0].name, "Second");
    }
    drop(app);
    write_managed(&f, valid)?;
    let path = f.state.join("settings.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    value["trusts"][0]["id"] = json!("0".repeat(64));
    fs::write(&path, serde_json::to_vec(&value)?)?;
    assert_eq!(f.service()?.snapshot().profiles.len(), 1);
    Ok(())
}

#[test]
fn managed_profiles_fill_multiple_trusts_even_with_shared_email_and_workspace() -> Result<()> {
    let f = historical_fixture()?;
    let mut app = f.service()?;
    let preview = app.handle("preview", "")?;
    let second = approve_new_owner(&mut app, &preview)?;
    app.handle("pause", "")?;
    drop(app);
    clear_display_cache(&f)?;
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    db.execute_batch(r#"UPDATE providers SET is_current=0,meta='{"authBinding":{"source":"managed_account","authProvider":"codex_oauth","accountId":"managed-second"}}' WHERE id='now';
        INSERT INTO providers VALUES('current','codex','Other','official','{}',1,0,'{}');"#)?;
    fs::write(
        f.cc.join("settings.json"),
        r#"{"currentProviderCodex":"current","unifyCodexSessionHistory":false}"#,
    )?;
    login_as(
        &f.home,
        "user-three",
        "third@example.invalid",
        Some("Current"),
    )?;
    let mut other = managed_account("user-two", ACCOUNT, "Other");
    other["account_id"] = json!("managed-second");
    let mut data = json!({"version":2,"accounts":{
        "managed-first":managed_account("user-one",ACCOUNT,"First"),
        "managed-second":other
    }});
    let source = f.cc.join("codex_oauth_auth.json");
    fs::write(&source, data.to_string())?;
    let mut app = f.service()?;
    let now = app.snapshot();
    assert_eq!(now.profiles.len(), 3);
    for (id, name) in [
        (&second.primary, "First"),
        (&second.login, "Other"),
        (&now.login, "Current"),
    ] {
        assert!(now.profiles.iter().any(|p| &p.id == id && p.name == name));
    }
    // A missing field must not displace a cached name for the same address.
    data["accounts"]["managed-first"] = managed_account("user-one", ACCOUNT, "");
    fs::write(&source, data.to_string())?;
    assert_eq!(app.handle("refresh", "")?.profiles, now.profiles);
    // Two bindings now claim one identity. Keep the last unambiguous display.
    let mut duplicate = managed_account("user-one", ACCOUNT, "Bad");
    duplicate["account_id"] = json!("managed-second");
    data["accounts"]["managed-second"] = duplicate;
    data["accounts"]["managed-first"] = managed_account("user-one", ACCOUNT, "Changed");
    fs::write(&source, data.to_string())?;
    assert_eq!(app.handle("refresh", "")?.profiles, now.profiles);
    Ok(())
}

#[test]
fn managed_profiles_can_resolve_a_trusted_relay_owner_but_cannot_change_it() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    let official = app.snapshot().current_trust;
    f.relay("relay.example")?;
    approve_provider(&mut app)?;
    let preview = app.handle("preview", "")?;
    let relay = app.handle("confirm", &preview.token)?;
    app.handle("revoke", &official)?;
    drop(app);
    clear_display_cache(&f)?;
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    db.execute_batch(
        "INSERT INTO providers VALUES('history','codex','Official','official','{}',0,0,'{}');",
    )?;
    write_managed(&f, managed_account("user-one", ACCOUNT, "First"))?;
    let mut app = f.service()?;
    assert!(app.snapshot().profiles.is_empty());
    db.execute_batch(r#"UPDATE providers SET meta='{"authBinding":{"source":"managed_account","authProvider":"codex_oauth","accountId":"managed-first"}}' WHERE id='history';"#)?;
    let current = app.tick().expect("binding change should refresh the owner");
    assert_eq!(current.profiles.len(), 1);
    assert_eq!(current.profiles[0].name, "First");
    assert_eq!(current.active, relay.active);
    assert_eq!(current.current_trust, relay.current_trust);
    assert!(current.login.is_empty() && current.trusted && current.provider == "custom");
    Ok(())
}

#[test]
fn old_trust_without_managed_metadata_can_still_use_a_later_login() -> Result<()> {
    let f = Fixture::new()?;
    let original = bound_service(&f)?.snapshot();
    clear_display_cache(&f)?;
    f.official_login("user-two", "two@example.invalid", "Other")?;
    let mut app = f.service()?;
    assert!(!app
        .snapshot()
        .profiles
        .iter()
        .any(|p| p.id == original.primary));
    f.official_login("user-one", "first@example.invalid", "First")?;
    app.handle("refresh", "")?;
    drop(app);
    f.relay("relay.example")?;
    let relay = f.service()?.snapshot();
    assert!(relay
        .profiles
        .iter()
        .any(|p| p.id == original.primary && p.name == "First"));
    assert!(!relay.trusted);
    Ok(())
}

#[test]
fn display_updates_do_not_change_trust_and_revocation_clears_the_saved_profile() -> Result<()> {
    let f = Fixture::new()?;
    f.official_login("user-one", "new@example.invalid", "Original")?;
    let mut app = bound_service(&f)?;
    let trust = app.snapshot().current_trust;
    // The new, explicit name happens to equal the mailbox. It is still a real update.
    f.official_login("user-one", "new@example.invalid", "new")?;
    let changed = app.handle("refresh", "")?;
    assert_eq!(changed.current_trust, trust);
    assert_eq!(changed.profiles[0].name, "new");
    f.relay("relay.example")?;
    let relay = app.handle("refresh", "")?;
    assert!(!relay.trusted && relay.profiles[0].name == "new");
    let revoked = app.handle("revoke", &trust)?;
    assert!(revoked.profiles.is_empty());
    drop(app);
    let disk: serde_json::Value =
        serde_json::from_slice(&fs::read(f.state.join("settings.json"))?)?;
    assert!(disk.get("display_profiles").is_none());
    let after = f.service()?.snapshot();
    assert!(after.profiles.is_empty() && !after.trusted);
    Ok(())
}

#[test]
fn managed_oauth_commit_rejects_marker_account_swap_and_missing_v3_fields() -> Result<()> {
    const MANAGED_A: &str = "managed-account-alpha";
    const MANAGED_B: &str = "managed-account-beta";

    let f = Fixture::new()?;
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    let marker = f.cc.join("codex_managed_oauth_live_auth.json");
    let set_binding = |account_id: &str| -> Result<()> {
        db.execute(
            "UPDATE providers SET meta=?1 WHERE id='main'",
            [json!({
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "codex_oauth",
                    "accountId": account_id
                }
            })
            .to_string()],
        )?;
        Ok(())
    };
    let write_marker = |val: serde_json::Value| -> Result<()> {
        fs::write(&marker, val.to_string())?;
        Ok(())
    };

    // Positive case: three distinct values (managed slot ID, workspace UUID, user sub).
    set_binding(MANAGED_A)?;
    write_marker(json!({
        "version": 3,
        "account_id": MANAGED_A,
        "chatgpt_account_id": ACCOUNT,
        "user_identity": "sub:user-one"
    }))?;
    let mut app = f.service()?;
    let preview = app.handle("previewBind", "")?;
    let orig_file = fs::read(&f.file)?;
    let state_db = Connection::open(f.home.join("state_5.sqlite"))?;
    let orig_provider: String = state_db.query_row(
        "SELECT model_provider FROM threads WHERE id=?1",
        [ID],
        |r| r.get(0),
    )?;

    // Swap marker to another managed account sharing the same workspace before confirm.
    write_marker(json!({
        "version": 3,
        "account_id": MANAGED_B,
        "chatgpt_account_id": ACCOUNT,
        "user_identity": "sub:user-one"
    }))?;
    assert!(app.handle("confirm", &preview.token).is_err());
    assert_eq!(fs::read(&f.file)?, orig_file);
    assert_eq!(
        state_db.query_row::<String, _, _>(
            "SELECT model_provider FROM threads WHERE id=?1",
            [ID],
            |r| r.get(0)
        )?,
        orig_provider
    );
    assert!(app.snapshot().trusts.is_empty());

    // Even when authBinding.accountId coincidentally equals the workspace UUID,
    // a marker pointing to a different local account_id must be rejected.
    set_binding(ACCOUNT)?;
    write_marker(json!({
        "version": 3,
        "account_id": ACCOUNT,
        "chatgpt_account_id": ACCOUNT,
        "user_identity": "sub:user-one"
    }))?;
    let preview_ws = app.handle("previewBind", "")?;
    write_marker(json!({
        "version": 3,
        "account_id": MANAGED_B,
        "chatgpt_account_id": ACCOUNT,
        "user_identity": "sub:user-one"
    }))?;
    assert!(app.handle("confirm", &preview_ws.token).is_err());
    assert_eq!(fs::read(&f.file)?, orig_file);
    assert!(app.snapshot().trusts.is_empty());

    // Missing required v3 fields or legacy marker versions must be rejected.
    set_binding(MANAGED_A)?;
    for invalid_marker in [
        json!({"version": 3, "chatgpt_account_id": ACCOUNT, "user_identity": "sub:user-one"}),
        json!({"version": 3, "account_id": MANAGED_A, "chatgpt_account_id": ACCOUNT}),
        json!({"version": 3, "account_id": MANAGED_A, "user_identity": "sub:user-one"}),
        json!({"version": 2, "account_id": MANAGED_A, "chatgpt_account_id": ACCOUNT, "user_identity": "sub:user-one"}),
        json!({"version": 3, "account_id": MANAGED_A, "chatgpt_account_id": ACCOUNT, "user_identity": "sub:user-two"}),
    ] {
        write_marker(invalid_marker)?;
        assert!(environment::detect(&f.user, None, None).is_err());
    }

    // Valid commit succeeds, then swapping marker blocks both background auto-sync and repair.
    write_marker(json!({
        "version": 3,
        "account_id": MANAGED_A,
        "chatgpt_account_id": ACCOUNT,
        "user_identity": "sub:user-one"
    }))?;
    let valid_preview = app.handle("previewBind", "")?;
    let bound = app.handle("confirm", &valid_preview.token)?;
    assert!(bound.trusted && !bound.paused);

    let hit = json!({"type":"response_item","payload":{"type":"reasoning","id":"rs_gw_0","summary":[{"type":"summary_text","text":"Thinking..."}]}});
    let with_hit = format!("{}{hit}\n", fs::read_to_string(&f.file)?);
    fs::write(&f.file, &with_hit)?;
    let scan = app.handle("sessions", "")?;
    assert_eq!(scan.sessions.len(), 1);
    let repair_preview = app.handle("previewRepair", &json!([ID]).to_string())?;
    write_marker(json!({
        "version": 3,
        "account_id": MANAGED_B,
        "chatgpt_account_id": ACCOUNT,
        "user_identity": "sub:user-one"
    }))?;
    assert!(app.handle("repair", &repair_preview.token).is_err());
    assert_eq!(fs::read_to_string(&f.file)?, with_hit);

    state_db.execute("UPDATE threads SET model_provider='custom'", [])?;
    app.tick();
    std::thread::sleep(std::time::Duration::from_millis(400));
    app.tick();
    assert_eq!(
        state_db.query_row::<String, _, _>(
            "SELECT model_provider FROM threads WHERE id=?1",
            [ID],
            |r| r.get(0)
        )?,
        "custom"
    );
    Ok(())
}

#[test]
fn recovery_confirmation_rejects_classification_change_without_mutating_targets() -> Result<()> {
    let f = Fixture::new()?;
    let before_bytes = fs::read(&f.file)?;
    let mut app = f.service()?;
    let p = app.handle("previewBind", "")?;
    let synced = app.handle("confirm", &p.token)?;
    let after_bytes = fs::read(&f.file)?;
    assert_ne!(after_bytes, before_bytes);

    let backup_id = synced.backup.entries[0].id.clone();
    let manifest_path = f.backup_root().join(&backup_id).join("manifest.json");
    let raw_token = {
        let mut obj: serde_json::Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
        obj["phase"] = json!("Pending");
        obj["completed"] = json!(null);
        let raw_token = obj["token"].as_str().unwrap().to_owned();
        fs::write(&manifest_path, serde_json::to_vec(&obj)?)?;
        raw_token
    };

    // 1. Inspect as `after`, mutate index back to before (now `mixed`), try old `after` token.
    let inspected_after = app.handle("refresh", "")?;
    assert_eq!(inspected_after.backup.recovery, "after");
    let after_token = inspected_after.backup.token.clone();
    assert_ne!(after_token, raw_token);

    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute(
        "UPDATE threads SET model_provider='custom',creator_user_id=NULL,creator_account_id=NULL WHERE id=?1",
        [ID],
    )?;
    assert!(app.handle("recover", &after_token).is_err());
    // Must NOT have rolled back the file or finalized the manifest.
    assert_eq!(fs::read(&f.file)?, after_bytes);
    let m: serde_json::Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
    assert_eq!(m["phase"], json!("Pending"));

    // Raw manifest token must also be rejected (no downgrade bypass).
    assert!(app.handle("recover", &raw_token).is_err());
    assert_eq!(fs::read(&f.file)?, after_bytes);

    // 2. Inspect as `mixed`, mutate index back to after (now `after`), try old `mixed` token.
    let inspected_mixed = app.handle("refresh", "")?;
    assert_eq!(inspected_mixed.backup.recovery, "mixed");
    let mixed_token = inspected_mixed.backup.token.clone();
    assert_ne!(mixed_token, after_token);
    db.execute(
        "UPDATE threads SET model_provider='openai',creator_user_id='user-one',creator_account_id=?1 WHERE id=?2",
        params![ACCOUNT, ID],
    )?;
    assert!(app.handle("recover", &mixed_token).is_err());
    assert_eq!(fs::read(&f.file)?, after_bytes);
    let m: serde_json::Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
    assert_eq!(m["phase"], json!("Pending"));

    // 3. `before` -> `mixed`: put both file and index at before, inspect `before`, change file to after, try `before` token.
    fs::write(&f.file, &before_bytes)?;
    db.execute(
        "UPDATE threads SET model_provider='custom',creator_user_id=NULL,creator_account_id=NULL WHERE id=?1",
        [ID],
    )?;
    let inspected_before = app.handle("refresh", "")?;
    assert_eq!(inspected_before.backup.recovery, "before");
    let before_token = inspected_before.backup.token.clone();
    assert_ne!(before_token, mixed_token);
    fs::write(&f.file, &after_bytes)?;
    assert!(app.handle("recover", &before_token).is_err());
    assert_eq!(fs::read(&f.file)?, after_bytes);
    let m: serde_json::Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
    assert_eq!(m["phase"], json!("Pending"));

    // 4. `mixed` -> `conflict` (new message appended before confirmation): must reject and keep new message.
    let inspected_mixed2 = app.handle("refresh", "")?;
    assert_eq!(inspected_mixed2.backup.recovery, "mixed");
    let mixed_token2 = inspected_mixed2.backup.token.clone();
    let mut with_new_msg = after_bytes.clone();
    with_new_msg.extend_from_slice(b"{\"type\":\"message\",\"text\":\"fresh\"}\n");
    fs::write(&f.file, &with_new_msg)?;
    assert!(app.handle("recover", &mixed_token2).is_err());
    assert_eq!(fs::read(&f.file)?, with_new_msg);
    assert_eq!(app.snapshot().backup.recovery, "conflict");
    assert!(app.snapshot().backup.token.is_empty());

    // 5. Restore mixed state, confirm with valid mixed token -> rolls back, stays paused, replay rejected.
    fs::write(&f.file, &after_bytes)?;
    let inspected_mixed3 = app.handle("refresh", "")?;
    assert_eq!(inspected_mixed3.backup.recovery, "mixed");
    let recovered = app.handle("recover", &inspected_mixed3.backup.token)?;
    assert!(recovered.paused);
    assert_eq!(recovered.backup.recovery, "none");
    assert_eq!(fs::read(&f.file)?, before_bytes);
    assert!(app
        .handle("recover", &inspected_mixed3.backup.token)
        .is_err());
    Ok(())
}

#[test]
fn relay_display_redacts_known_credentials_encoded_segments_and_preserves_double_slash(
) -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;

    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    let set_relay = |id: &str, name: &str, url: &str| -> Result<()> {
        let config = format!(
            "model_provider='custom'\n[model_providers.custom]\nname='custom'\nbase_url='{url}'\nexperimental_bearer_token='{KEY}'"
        );
        let settings = json!({"config": config, "auth": {"OPENAI_API_KEY": KEY}}).to_string();
        db.execute(
            "UPDATE providers SET is_current=0 WHERE app_type='codex'",
            [],
        )?;
        db.execute(
            "INSERT OR REPLACE INTO providers VALUES(?1,'codex',?2,'third_party',?3,1,0,'{}')",
            params![id, name, settings],
        )?;
        fs::write(
            f.cc.join("settings.json"),
            json!({"currentProviderCodex": id, "unifyCodexSessionHistory": false}).to_string(),
        )?;
        fs::write(f.home.join("config.toml"), config)?;
        if f.home.join("auth.json").exists() {
            fs::remove_file(f.home.join("auth.json"))?;
        }
        Ok(())
    };

    // Known credential inside both provider name note and raw URL path.
    set_relay(
        "relay-secret-raw",
        &format!("QA - code:{KEY}"),
        &format!("https://relay.example/api/{KEY}/v1"),
    )?;
    approve_provider(&mut app)?;
    let snap_raw = app.handle("preview", "")?;
    let serialized_raw = serde_json::to_string(&snap_raw)?;
    assert!(!snap_raw.provider_name.contains(KEY));
    assert!(!snap_raw.endpoint.contains(KEY));
    assert!(snap_raw.endpoint.contains("•••"));
    assert!(!serialized_raw.contains(KEY));
    let confirmed_raw = app.handle("confirm", &snap_raw.token)?;
    assert!(!serde_json::to_string(&confirmed_raw)?.contains(KEY));

    // Percent-encoded credential in path must also be redacted.
    let encoded_key = KEY.replace('-', "%2D");
    set_relay(
        "relay-secret-encoded",
        "Clean Relay",
        &format!("https://relay.example/api/{encoded_key}/v1"),
    )?;
    let snap_enc = app.handle("preview", "")?;
    assert!(!snap_enc.endpoint.contains(KEY));
    assert!(!snap_enc.endpoint.contains(&encoded_key));
    assert!(snap_enc.endpoint.contains("•••"));
    assert!(!serde_json::to_string(&snap_enc)?.contains(KEY));
    assert!(!serde_json::to_string(&snap_enc)?.contains(&encoded_key));
    app.handle("cancel", "")?;

    // Internal consecutive slashes must stay distinct in both display and trust scope.
    set_relay(
        "relay-double",
        "Slash Relay",
        "https://relay.example/team//a/v1",
    )?;
    approve_provider(&mut app)?;
    let snap_double = app.handle("preview", "")?;
    assert_eq!(snap_double.endpoint, "https://relay.example/team//a/v1");
    let confirmed_double = app.handle("confirm", &snap_double.token)?;
    // Historical trust for relay-secret-raw must STILL never leak KEY!
    assert!(!serde_json::to_string(&confirmed_double)?.contains(KEY));

    set_relay(
        "relay-single",
        "Slash Relay",
        "https://relay.example/team/a/v1",
    )?;
    let snap_single = app.handle("preview", "")?;
    assert!(!snap_single.trusted);
    assert_eq!(snap_single.endpoint, "https://relay.example/team/a/v1");
    assert_ne!(snap_double.endpoint, snap_single.endpoint);

    // Disk persistence check: no full URL, display name, or credential saved.
    drop(app);
    for entry in fs::read_dir(&f.state)? {
        let path = entry?.path();
        if path.is_file() {
            let text = String::from_utf8_lossy(&fs::read(path)?).into_owned();
            assert!(!text.contains(KEY));
            assert!(!text.contains("Slash Relay"));
            assert!(!text.contains("/team//a/v1"));
        }
    }
    Ok(())
}

#[test]
fn cancel_after_untrusted_switch_emits_only_referenced_profiles_and_stale_preview_clears_old_target(
) -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;
    let paused = app.handle("pause", "")?;

    // Item 4: switch to untrusted B while paused, preview, then cancel.
    f.official_login("user-two", "second@example.invalid", "Second")?;
    let preview_b = app.handle("preview", "")?;
    assert_ne!(preview_b.active, paused.active);
    let cancelled = app.handle("cancel", "")?;
    let mut referenced = std::collections::BTreeSet::new();
    for id in [&cancelled.primary, &cancelled.login, &cancelled.active] {
        if !id.is_empty() {
            referenced.insert(id.as_str());
        }
    }
    for trust in &cancelled.trusts {
        if !trust.primary.is_empty() {
            referenced.insert(trust.primary.as_str());
        }
        if !trust.active.is_empty() {
            referenced.insert(trust.active.as_str());
        }
    }
    assert!(
        cancelled
            .profiles
            .iter()
            .all(|p| referenced.contains(p.id.as_str())),
        "cancelled snapshot included unreferenced profiles"
    );

    // Item 5: switch back to official A while paused, preview A, switch to relay, confirm -> must fail
    // and NEVER keep old official A marked as current/trusted on error, cancel, or next tick.
    f.official_login("user-one", "person@example.invalid", "One")?;
    app.handle("refresh", "")?;
    let preview_a = app.handle("preview", "")?;
    assert_eq!(preview_a.provider, "openai");
    f.relay("relay.example")?;
    assert!(app.handle("confirm", &preview_a.token).is_err());
    let after_err = app.snapshot();
    assert_ne!(after_err.provider, "openai");
    assert!(!after_err.trusted);
    assert!(after_err.current_trust.is_empty());
    assert!(after_err.paused);
    assert!(!after_err.trusts.is_empty());

    let after_cancel = app.handle("cancel", "")?;
    assert_ne!(after_cancel.provider, "openai");
    assert!(!after_cancel.trusted);
    assert!(after_cancel.current_trust.is_empty());
    assert!(after_cancel.paused);

    app.tick();
    let after_tick = app.snapshot();
    assert_ne!(after_tick.provider, "openai");
    assert!(!after_tick.trusted);
    assert!(after_tick.current_trust.is_empty());
    assert!(after_tick.paused);
    Ok(())
}

#[test]
fn index_verification_failure_surfaces_index_verify_failed() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    Connection::open(f.home.join("state_5.sqlite"))?.execute_batch(
        "CREATE TRIGGER fixture_inconsistent_after_update AFTER UPDATE OF model_provider ON threads BEGIN UPDATE threads SET model_provider = 'custom' WHERE id=NEW.id; END",
    )?;
    let p = app.handle("previewBind", "")?;
    let err = app.handle("confirm", &p.token).unwrap_err().to_string();
    assert_eq!(err, "index_verify_failed");
    assert_eq!(app.snapshot().message, "index_verify_failed");
    Ok(())
}

#[test]
fn paused_trust_matching_benchmark_consistency() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    let bound = app.handle("confirm", &bind.token)?;
    let official_trust_id = bound.trusts[0].id.clone();
    app.handle("pause", "")?;
    drop(app);

    let settings_path = f.state.join("settings.json");
    let mut settings: serde_json::Value = serde_json::from_slice(&fs::read(&settings_path)?)?;
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    for i in 1..=20 {
        let url = format!("https://bench-{i}.example.test/v1");
        let cfg = format!("model_provider='custom'\n[model_providers.custom]\nbase_url='{url}'\n");
        let stored = json!({"config": cfg, "auth": {"OPENAI_API_KEY": KEY}}).to_string();
        db.execute(
            "INSERT INTO providers VALUES(?1,'codex',?2,'third_party',?3,0,0,'{}')",
            params![format!("id-{i}"), format!("Bench {i}"), stored],
        )?;
    }

    let mut avgs_us = Vec::new();
    for n in [0usize, 10, 20] {
        let mut trusts = vec![json!({
            "id": official_trust_id,
            "title": bound.trusts[0].title
        })];
        for i in 0..n {
            trusts.push(json!({"id": format!("old-{i}"), "title": "old"}));
        }
        settings["trusts"] = json!(trusts);
        fs::write(&settings_path, serde_json::to_vec(&settings)?)?;
        let mut app = f.service()?;
        let rounds = 5u128;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            app.tick();
        }
        let elapsed_us = start.elapsed().as_micros() / rounds;
        avgs_us.push(elapsed_us);
        let snap = app.snapshot();
        assert_eq!(snap.trusts.len(), n + 1);
        assert!(snap.trusts[0].current);
        assert_eq!(snap.trusts[0].provider, "openai");
    }
    println!("BENCH_PAUSED_TICK_US={avgs_us:?}");
    Ok(())
}

#[test]
fn backup_root_obstruction_sets_backup_error_while_unrelated_provider_error_preserves_backups(
) -> Result<()> {
    // 1. Obstructed backup root path -> backup.error is set and entries are empty.
    let f = Fixture::new()?;
    fs::write(f.state.join("backups"), b"fixture")?;
    let mut app = Service::new(f.user.clone(), f.state.clone())?;
    assert!(app.handle("refresh", "").is_err());
    let snap = app.snapshot();
    assert_eq!(snap.status, "error");
    assert_eq!(snap.backup.error, "path_redirected");
    assert_eq!(snap.backup.completed_count, 0);
    assert!(snap.backup.entries.is_empty());

    // 2. Unrelated CC Switch proxy takeover error must NOT mark valid backups as unreadable.
    let f2 = Fixture::new()?;
    let mut app2 = f2.service()?;
    let bind = app2.handle("previewBind", "")?;
    app2.handle("confirm", &bind.token)?;
    assert_eq!(app2.snapshot().backup.completed_count, 1);
    Connection::open(f2.cc.join("cc-switch.db"))?.execute(
        "UPDATE proxy_config SET enabled=1 WHERE app_type='codex'",
        [],
    )?;
    assert_eq!(
        app2.handle("refresh", "").unwrap_err().to_string(),
        "error.routing.takeover"
    );
    let provider_err = app2.snapshot();
    assert_eq!(provider_err.status, "error");
    assert!(provider_err.backup.error.is_empty());
    assert_eq!(provider_err.backup.completed_count, 1);
    assert_eq!(provider_err.backup.entries.len(), 1);
    Ok(())
}

#[cfg(windows)]
#[test]
fn settings_failure_after_session_writes_has_distinct_sync_and_repair_receipts() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    let lock_settings = || {
        fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(f.state.join("settings.json"))
    };
    app.handle("pause", "")?;
    let original = fs::read(&f.file)?;
    let hit = json!({"type":"response_item","payload":{"type":"reasoning","id":"rs_gw_0","summary":[{"type":"summary_text","text":"Thinking..."}]}});
    let with_hit = [original.as_slice(), format!("{hit}\n").as_bytes()].concat();
    fs::write(&f.file, &with_hit)?;
    let scan = app.handle("sessions", "")?;
    let selection = json!([scan.sessions[0].id]).to_string();
    let p = app.handle("previewRepair", &selection)?;
    let lock = lock_settings()?;
    let err = app.handle("repair", &p.token).unwrap_err();
    assert_eq!(err.to_string(), "settings_after_repair");
    assert_ne!(fs::read(&f.file)?, with_hit);
    drop(lock);
    app.handle("cancel", "")?;
    f.relay("relay.example.test")?;
    approve_provider(&mut app)?;
    let p = app.handle("preview", "")?;
    let _lock = lock_settings()?;
    let err = app.handle("confirm", &p.token).unwrap_err();
    assert_eq!(err.to_string(), "settings_after_sync");
    assert!(app.snapshot().paused);
    assert!(fs::read_to_string(&f.file)?.contains("custom"));
    Ok(())
}

#[cfg(windows)]
#[test]
fn failed_retention_save_reports_completed_deletions_and_refreshes_list() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    f.relay("relay.example.test")?;
    approve_provider(&mut app)?;
    let relay = app.handle("preview", "")?;
    app.handle("confirm", &relay.token)?;
    let preview = app.handle("previewRetentionCount", "1")?;
    assert_eq!(preview.backup.expired, 1);
    let _lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(f.state.join("settings.json"))?;
    let err = app.handle("retention", &preview.token).unwrap_err();
    assert_eq!(err.to_string(), "retention_save_after_delete");
    let after = app.handle("cancel", "")?;
    assert_eq!(after.retention_count, 0);
    assert_eq!(after.backup.completed_count, 1);
    let none = app.handle("previewRetentionCount", "1")?;
    assert_eq!(none.backup.expired, 0);
    let err = app.handle("retention", &none.token).unwrap_err();
    assert_eq!(err.to_string(), "settings_write_failed");
    Ok(())
}

#[test]
fn retention_cleanup_reports_exact_deleted_count_and_handles_candidate_drift() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;
    f.relay("relay.example.test")?;
    approve_provider(&mut app)?;
    let r = app.handle("preview", "")?;
    app.handle("confirm", &r.token)?;
    f.official_login("user-one", "person@example.invalid", "Lin")?;
    let o = app.handle("preview", "")?;
    let three = app.handle("confirm", &o.token)?;
    assert_eq!(three.backup.completed_count, 3);
    let newest_id = three.backup.entries[0].id.clone();

    // Preview keeping 1 -> 2 backups expired.
    let p_count = app.handle("previewRetentionCount", "1")?;
    assert_eq!(p_count.backup.expired, 2);
    let applied = app.handle("retention", &p_count.token)?;
    assert_eq!(applied.backup.deleted, Some(2));
    assert_eq!(applied.backup.completed_count, 1);
    assert_eq!(applied.backup.entries[0].id, newest_id);

    // Subsequent unrelated command clears one-shot backup.deleted.
    let refreshed = app.handle("refresh", "")?;
    assert_eq!(refreshed.backup.deleted, None);

    // Rule change with 0 deletions reports Some(0).
    let p_zero = app.handle("previewRetentionCount", "0")?;
    assert_eq!(p_zero.backup.expired, 0);
    let zero_done = app.handle("retention", &p_zero.token)?;
    assert_eq!(zero_done.backup.deleted, Some(0));
    assert_eq!(zero_done.backup.completed_count, 1);

    // Candidate drift before confirm must fail with preview_changed and delete nothing.
    f.relay("relay.example.test")?;
    let r2 = app.handle("preview", "")?;
    let two = app.handle("confirm", &r2.token)?;
    assert_eq!(two.backup.completed_count, 2);
    let p_drift = app.handle("previewRetentionCount", "1")?;
    assert_eq!(p_drift.backup.expired, 1);
    // Corrupt the candidate backup so candidate set changes before confirm.
    let old_id = two.backup.entries[1].id.clone();
    let old_file = f
        .backup_root()
        .join(&old_id)
        .join(format!("sessions/rollout-{ID}.jsonl"));
    fs::write(&old_file, b"corrupted")?;
    assert_eq!(
        app.handle("retention", &p_drift.token)
            .unwrap_err()
            .to_string(),
        "preview_changed"
    );
    assert_eq!(app.snapshot().retention_count, 0);
    Ok(())
}

#[test]
fn emit_synthetic_snapshots_for_ts_contract_check() -> Result<()> {
    // 1. Cancel after untrusted switch while paused (Item 4).
    let f = Fixture::new()?;
    let mut app = f.service()?;
    let bind = app.handle("previewBind", "")?;
    app.handle("confirm", &bind.token)?;
    app.handle("pause", "")?;
    f.official_login("user-two", "second@example.invalid", "Second")?;
    let _p = app.handle("preview", "")?;
    let cancelled = app.handle("cancel", "")?;
    println!(
        "SYNTHETIC_SNAPSHOT_CANCEL={}",
        serde_json::to_string(&cancelled)?
    );

    // 2. Redacted relay with credential in name & URL (Item 3).
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    f.relay(&format!("relay.example/api/{KEY}"))?;
    db.execute("UPDATE providers SET name=?1", [format!("QA - code:{KEY}")])?;
    let redacted = app.handle("preview", "")?;
    assert!(!serde_json::to_string(&redacted)?.contains(KEY));
    println!(
        "SYNTHETIC_SNAPSHOT_REDACTED={}",
        serde_json::to_string(&redacted)?
    );

    let permissions = Fixture::new()?;
    let mut target = bound_service(&permissions)?;
    permissions.relay("contract.example")?;
    approve_provider(&mut target)?;
    let p = target.handle("preview", "")?;
    target.handle("confirm", &p.token)?;
    permissions.official_login("user-two", "second@example.invalid", "Second")?;
    target.handle("refresh", "")?;
    permissions.relay("contract.example")?;
    let pending = target.handle("refresh", "")?;
    println!(
        "SYNTHETIC_SNAPSHOT_TRANSFER={}",
        serde_json::to_string(&pending)?
    );

    // 3. Obstructed backup storage (Item 6).
    let f2 = Fixture::new()?;
    fs::write(f2.state.join("backups"), b"fixture")?;
    let mut app2 = Service::new(f2.user.clone(), f2.state.clone())?;
    let _ = app2.handle("refresh", "");
    println!(
        "SYNTHETIC_SNAPSHOT_BACKUP_ERR={}",
        serde_json::to_string(&app2.snapshot())?
    );
    Ok(())
}

fn approve_new_owner(
    app: &mut Service,
    p: &suisei::service::Snapshot,
) -> Result<suisei::service::Snapshot> {
    assert!(!p.transfers.is_empty() && p.current_trust.is_empty());
    let owner = app.handle("approveOwnership", &p.token)?;
    assert!(!owner.trusted && owner.paused && !owner.current_trust.is_empty());
    let fresh = app.handle("preview", "")?;
    assert_eq!(fresh.transfers, p.transfers);
    app.handle("confirmTransfer", &fresh.token)
}

fn approve_provider(app: &mut Service) -> Result<()> {
    let snapshot = app.handle("refresh", "")?;
    let current = snapshot
        .catalog
        .providers
        .iter()
        .find(|r| r.current)
        .unwrap();
    assert!(!current.trusted);
    let approved = app.handle("trustProvider", &current.key)?;
    assert!(approved.provider_trusted && !approved.trusted);
    assert_eq!(approved.paused, snapshot.paused);
    assert_eq!(approved.trusts, snapshot.trusts);
    Ok(())
}

fn bound_service(f: &Fixture) -> Result<Service> {
    let mut app = f.service()?;
    let p = app.handle("previewBind", "")?;
    app.handle("confirm", &p.token)?;
    Ok(app)
}

#[test]
fn external_directory_switch_resets_context_before_cleanup_even_after_restart() -> Result<()> {
    for restart in [false, true] {
        let a = Fixture::new()?;
        let b = Fixture::new()?;
        let mut other = bound_service(&b)?;
        b.relay("relay.example")?;
        approve_provider(&mut other)?;
        let p = other.handle("preview", "")?;
        other.handle("confirm", &p.token)?;
        b.official_login("user-one", "person@example.invalid", "First")?;
        let p = other.handle("preview", "")?;
        let original = other.handle("confirm", &p.token)?;
        let backups = &original.backup.entries;
        assert_eq!(backups.len(), 3);
        drop(other);

        let mut app = bound_service(&a)?;
        // 同一安装在不同时间使用过 A、B 两个 Codex 目录。
        let a_root = a.backup_root();
        let b_root = b.backup_root();
        let other_scope = a.state.join("backups").join(b_root.file_name().unwrap());
        assert_ne!(a_root, other_scope);
        fs::rename(b_root, &other_scope)?;
        assert_eq!(app.handle("refresh", "")?.backup.entries.len(), 1);
        let p = app.handle("previewRetentionCount", "1")?;
        app.handle("retention", &p.token)?;
        let p = app.handle("previewRule", "follow")?;
        app.handle("confirm", &p.token)?;
        if !restart {
            app.handle("pause", "")?;
        }
        fs::write(
            a.cc.join("settings.json"),
            json!({
                "currentProviderCodex":"main","codexConfigDir":b.home
            })
            .to_string(),
        )?;
        if restart {
            drop(app);
            app = a.service()?;
        } else {
            app.tick();
        }
        let s = app.snapshot();
        assert_eq!(s.home, original.home);
        let disk: serde_json::Value =
            serde_json::from_slice(&fs::read(a.state.join("settings.json"))?)?;
        assert!(disk.get("display_profiles").is_none());
        assert_eq!(&s.backup.entries, backups);
        assert!(s.primary.is_empty() && s.paused && !s.trusted && s.trusts.is_empty());
        assert!(!s.follow_archived && s.retention_count == 0 && s.retention == 0);
        let p = app.handle("previewBind", "")?;
        assert_eq!((p.files, p.rows, p.backup.expired), (0, 0, 0));
        let done = app.handle("confirm", &p.token)?;
        assert_eq!(&done.backup.entries, backups);
        drop(app);
        let again = a.service()?.snapshot();
        assert_eq!(&again.backup.entries, backups);
        assert!(a_root.is_dir() && other_scope.is_dir());
        assert_eq!(fs::read_dir(&other_scope)?.count(), 3);
        assert!(again.trusted && again.retention_count == 0);
    }
    Ok(())
}

#[test]
fn settings_without_scope_keep_verified_binding_but_not_unchecked_old_host() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    let p = app.handle("previewRetentionCount", "5")?;
    app.handle("retention", &p.token)?;
    drop(app);
    let path = f.state.join("settings.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    data.as_object_mut().unwrap().remove("directory_scope");
    let old = format!("custom · #abcdefgh · {KEY}.example:443 · user-abcdef · ws-abcdef → user-abcdef · ws-abcdef · fixed");
    data["trusts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"legacy","title":old}));
    fs::write(&path, serde_json::to_vec(&data)?)?;
    let migrated = f.service()?.snapshot();
    assert!(migrated.trusted && migrated.retention_count == 5);
    assert_eq!(migrated.trusts.len(), 2);
    assert!(migrated.trusts[1].host.is_empty());
    assert!(!serde_json::to_string(&migrated)?.contains(KEY));
    assert!(!fs::read_to_string(&path)?.contains(KEY));

    data["trusts"] = json!([]);
    fs::write(&path, serde_json::to_vec(&data)?)?;
    let unknown = f.service()?.snapshot();
    assert!(unknown.paused && unknown.primary.is_empty() && unknown.retention_count == 0);
    Ok(())
}

#[test]
fn paused_route_uses_the_last_verified_login_and_requires_its_own_consent() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    f.relay("relay.example")?;
    approve_provider(&mut app)?;
    let p = app.handle("preview", "")?;
    let trusted = app.handle("confirm", &p.token)?;
    app.handle("pause", "")?;
    let original = fs::read(&f.file)?;
    f.official_login("user-two", "second@example.invalid", "Second")?;
    app.tick();
    let b = app.snapshot();
    assert!(!b.login.is_empty() && b.login != trusted.active);
    f.relay("relay.example")?;
    app.tick();
    let r = app.snapshot();
    assert!(r.active == b.login && r.source == "last" && !r.trusted && r.paused);
    drop(app);
    let mut app = f.service()?;
    let resumed = app.handle("resume", "")?;
    assert!(resumed.active == b.login && resumed.paused && !resumed.trusted);
    app.tick();
    assert_eq!(fs::read(&f.file)?, original);
    Ok(())
}

#[test]
fn paused_cancel_and_unbound_error_recovery_follow_current_files() -> Result<()> {
    let f = Fixture::new()?;
    let config = f.home.join("config.toml");
    let valid = fs::read(&config)?;
    fs::write(&config, "invalid [")?;
    let mut app = Service::new(f.user.clone(), f.state.clone())?;
    assert!(app.handle("refresh", "").is_err());
    app.tick();
    fs::write(&config, valid)?;
    app.tick();
    let fixed = app.snapshot();
    assert!(
        !fixed.login.is_empty() && fixed.status == "setup" && fixed.message == "primary_required"
    );
    drop(app);
    let mut app = bound_service(&f)?;
    let a = app.handle("pause", "")?;
    app.tick();
    app.handle("preview", "")?;
    login(&f.home, "user-two")?;
    let b = app.handle("cancel", "")?;
    assert_ne!(a.active, b.active);
    login(&f.home, "user-one")?;
    app.tick();
    let now = app.snapshot();
    assert!(now.active == a.active && now.trusted && now.paused);
    Ok(())
}

#[test]
fn short_credential_and_private_authority_stay_out_of_snapshots_and_settings() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    let short = "z4Qte";
    f.relay(&format!("relay.example/qa/{short}"))?;
    let config = fs::read_to_string(f.home.join("config.toml"))?.replace(KEY, short);
    fs::write(f.home.join("config.toml"), &config)?;
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    let saved = json!({"config":config,"auth":{"OPENAI_API_KEY":short}}).to_string();
    db.execute(
        "UPDATE providers SET name=?1,settings_config=?2",
        [format!("QA-{short}"), saved],
    )?;
    let p = app.handle("preview", "")?;
    assert!(!serde_json::to_string(&p)?.contains(short) && p.endpoint.contains("•••"));
    app.handle("cancel", "")?;
    f.relay(&format!("{KEY}.relay.example"))?;
    db.execute("UPDATE providers SET name='Private Relay'", [])?;
    approve_provider(&mut app)?;
    let hidden = app.handle("preview", "")?;
    assert!(hidden.endpoint == "•••" && !serde_json::to_string(&hidden)?.contains(KEY));
    let confirmed = app.handle("confirm", &hidden.token)?;
    assert!(!serde_json::to_string(&confirmed)?.contains(KEY));
    f.official_login("user-one", "person@example.invalid", "First")?;
    let history = app.handle("refresh", "")?;
    assert!(!serde_json::to_string(&history)?.contains(KEY));
    assert!(!fs::read_to_string(f.state.join("settings.json"))?.contains(KEY));
    Ok(())
}

#[cfg(windows)]
#[test]
fn recovery_requires_durable_pause_before_any_rollback() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new()?;
    let before = fs::read(&f.file)?;
    let mut app = bound_service(&f)?;
    let applied = fs::read(&f.file)?;
    assert_ne!(before, applied);
    let path = f
        .backup_root()
        .join(&app.snapshot().backup.entries[0].id)
        .join("manifest.json");
    let mut obj: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    obj["phase"] = json!("Pending");
    obj["completed"] = json!(null);
    let pending = serde_json::to_vec(&obj)?;
    fs::write(&path, &pending)?;
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute(
        "UPDATE threads SET model_provider='custom',creator_user_id=NULL,creator_account_id=NULL",
        [],
    )?;
    let p = app.handle("refresh", "")?;
    assert_eq!(p.backup.recovery, "mixed");
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(f.state.join("settings.json"))?;
    assert_eq!(
        app.handle("recover", &p.backup.token)
            .unwrap_err()
            .to_string(),
        "settings_write_failed"
    );
    drop(lock);
    app.handle("cancel", "")?;
    app.tick();
    assert!(app.snapshot().paused);
    assert_eq!(fs::read(&path)?, pending);
    assert_eq!(fs::read(&f.file)?, applied);
    assert_eq!(
        db.query_row::<String, _, _>("SELECT model_provider FROM threads", [], |r| r.get(0))?,
        "custom"
    );
    drop(app);
    let mut app = f.service()?;
    let check = app.snapshot();
    assert_eq!(check.backup.recovery, "mixed");
    assert!(app.handle("recover", &check.backup.token)?.paused);
    assert_eq!(fs::read(&f.file)?, before);
    drop(app);
    let mut app = f.service()?;
    app.tick();
    assert!(app.snapshot().paused && app.snapshot().backup.token.is_empty());
    assert_eq!(fs::read(&f.file)?, before);
    Ok(())
}

#[cfg(windows)]
#[test]
fn failed_login_save_is_retried_before_reusing_an_api_only_route() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    f.relay("relay.example")?;
    approve_provider(&mut app)?;
    let p = app.handle("preview", "")?;
    let a = app.handle("confirm", &p.token)?;
    app.handle("pause", "")?;
    f.official_login("user-two", "second@example.invalid", "Second")?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(f.state.join("settings.json"))?;
    app.tick();
    assert_eq!(app.snapshot().message, "settings_write_failed");
    f.relay("relay.example")?;
    drop(lock);
    app.tick();
    let b = app.snapshot();
    assert!(!b.active.is_empty() && b.active != a.active && b.paused && !b.trusted);
    drop(app);
    let mut fresh = f.service()?;
    let r = fresh.handle("resume", "")?;
    assert!(r.active == b.active && r.paused && !r.trusted);
    Ok(())
}

#[test]
fn retention_confirmation_rejects_external_switch_and_same_folder_alias_is_silent() -> Result<()> {
    let a = Fixture::new()?;
    let b = Fixture::new()?;
    let mut app = bound_service(&a)?;
    let limit = app.handle("previewRetentionCount", "3")?;
    let original = app.handle("retention", &limit.token)?;
    let set_home = |path: &Path| {
        fs::write(
            a.cc.join("settings.json"),
            json!({"currentProviderCodex":"main","codexConfigDir":path}).to_string(),
        )
    };
    set_home(&a.home.join("."))?;
    let same = app.handle("refresh", "")?;
    assert!(same.trusted && same.retention_count == 3 && same.primary == original.primary);
    let p = app.handle("previewRetention", "30")?;
    set_home(&b.home)?;
    assert!(app.handle("retention", &p.token).is_err());
    let switched = app.handle("cancel", "")?;
    assert!(switched.paused && switched.primary.is_empty());
    assert_eq!((switched.retention, switched.retention_count), (0, 0));
    assert!(switched.backup.entries.is_empty() && !b.home.join("provider-sync-backups").exists());
    assert!(!app.handle("refresh", "")?.trusted);
    Ok(())
}
