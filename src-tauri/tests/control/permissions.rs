use super::*;
use suisei::service::Snapshot;

fn relay(f: &Fixture) -> Result<Service> {
    let mut app = bound_service(f)?;
    f.relay("tide.example")?;
    approve_provider(&mut app)?;
    let p = app.handle("preview", "")?;
    assert!(p.active.is_empty() && p.source.is_empty());
    app.handle("confirm", &p.token)?;
    Ok(app)
}

fn provider(s: &Snapshot) -> &suisei::service::ApiChoice {
    s.catalog.providers.iter().find(|r| r.current).unwrap()
}

fn settle(app: &mut Service) {
    app.tick();
    std::thread::sleep(std::time::Duration::from_millis(460));
    app.tick();
}

fn owner(f: &Fixture) -> Result<(String, String)> {
    Ok(Connection::open(f.home.join("state_5.sqlite"))?.query_row(
        "SELECT creator_user_id,creator_account_id FROM threads",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

fn move_index(f: &Fixture, user: &str, ws: &str) -> Result<()> {
    Connection::open(f.home.join("state_5.sqlite"))?.execute(
        "UPDATE threads SET creator_user_id=?1,creator_account_id=?2",
        params![user, ws],
    )?;
    Ok(())
}

fn switch_user(f: &Fixture, app: &mut Service) -> Result<Snapshot> {
    f.official_login("user-two", "second@example.invalid", "Second")?;
    let second = app.handle("refresh", "")?;
    assert_ne!(second.active, second.primary);
    f.relay("tide.example")?;
    app.handle("refresh", "")
}

#[test]
fn provider_trust_alone_never_authorizes_sync() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    app.handle("pause", "")?;
    f.relay("tide.example")?;
    let old = fs::read(&f.file)?;
    let initial = app.handle("refresh", "")?;
    let p = app.handle("preview", "")?;
    assert_eq!(
        app.handle("confirm", &p.token).unwrap_err().to_string(),
        "api_trust_required"
    );
    assert!(app.handle("trustProvider", &"b".repeat(43)).is_err());
    approve_provider(&mut app)?;
    let a = app.handle("resume", "")?;
    assert!(provider(&a).trusted && !provider(&a).authorized && !a.trusted && a.paused);
    assert_eq!(a.backup.entries.len(), initial.backup.entries.len());
    assert_eq!(old, fs::read(&f.file)?);
    let p = app.handle("preview", "")?;
    let ok = app.handle("confirm", &p.token)?;
    assert!(provider(&ok).authorized && ok.trusted && ok.provider_trusted);
    let no = app.handle("revoke", &ok.current_trust)?;
    assert!(provider(&no).trusted && !provider(&no).authorized && no.paused);
    drop(app);
    let mut app = f.service()?;
    assert!(app.snapshot().provider_trusted && !app.snapshot().trusted);
    let provider_key = provider(&app.snapshot()).key.clone();
    let off = app.handle("revokeProvider", &provider_key)?;
    assert!(!off.provider_trusted && !off.trusted);
    Ok(())
}

#[test]
fn relay_trust_is_independent_of_login_and_revocation_cascades() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = relay(&f)?;
    let a = app.snapshot();
    let b = switch_user(&f, &mut app)?;
    assert_eq!(a.current_trust, b.current_trust);
    assert!(provider(&b).authorized && b.trusted && b.active.is_empty());
    let t = b.trusts.iter().find(|t| t.current).unwrap();
    assert!(t.active.is_empty() && t.primary.is_empty());
    let original = fs::read(&f.file)?;
    move_index(&f, "other", "another-workspace")?;
    settle(&mut app);
    assert_eq!(owner(&f)?, ("other".into(), "another-workspace".into()));
    assert_eq!(fs::read(&f.file)?, original);
    let s = app.handle("revokeProvider", &provider(&b).key)?;
    assert!(s.paused && !s.trusted && !s.provider_trusted);
    assert!(!s.trusts.iter().any(|t| t.id == a.current_trust));
    approve_provider(&mut app)?;
    assert!(!app.snapshot().trusted);
    Ok(())
}

#[test]
fn relay_without_primary_changes_only_provider_and_preserves_each_source() -> Result<()> {
    let f = Fixture::new()?;
    f.relay("tide.example")?;
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute_batch("UPDATE threads SET model_provider='openai', creator_user_id='different',creator_account_id=NULL;
      CREATE TRIGGER guard BEFORE UPDATE OF creator_user_id,creator_account_id ON threads BEGIN SELECT RAISE(FAIL,'owner write'); END;")?;
    let mut app = f.service()?;
    approve_provider(&mut app)?;
    for (i, extra) in [
        json!({}),
        json!({"creator_user_id":null,"account_scoped":false}),
        json!({"creator_user_id":"one","creator_account_id":"two","account_scoped":true}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut header =
            json!({"type":"session_meta","payload":{"model_provider":"openai","id":ID}});
        header["payload"]
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        fs::write(&f.file, format!("{header}\n{{\"body\":1}}\n"))?;
        db.execute("UPDATE threads SET model_provider='openai'", [])?;
        if i == 0 {
            let p = app.handle("preview", "")?;
            assert!(p.primary.is_empty() && p.active.is_empty());
            // A leftover login cannot change the verified relay or claim the current session.
            login(&f.home, "user-two")?;
            let applied = app.handle("confirm", &p.token)?;
            assert!(applied.login.is_empty() && applied.active.is_empty());
            fs::write(
                f.home.join("auth.json"),
                json!({"auth_mode":"apikey","OPENAI_API_KEY":KEY}).to_string(),
            )?;
        } else {
            settle(&mut app);
        }
        header["payload"]["model_provider"] = json!("custom");
        let actual = fs::read_to_string(&f.file)?;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(actual.lines().next().unwrap())?,
            header
        );
        assert!(actual.ends_with("{\"body\":1}\n"));
        assert_eq!(
            db.query_row(
                "SELECT model_provider,creator_user_id,creator_account_id FROM threads",
                [],
                |r| Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?
                ))
            )?,
            ("custom".into(), "different".into(), None)
        );
        assert!(app.snapshot().trusted && app.snapshot().primary.is_empty());
    }
    drop(app);
    let mut app = f.service()?;
    assert!(app.snapshot().trusted);
    app.handle("pause", "")?;
    assert!(!app.handle("resume", "")?.paused);
    assert!(app.handle("sessions", "").is_ok());

    f.official_login("user-two", "second@example.invalid", "Second")?;
    app.tick();
    let official = app.snapshot();
    assert_eq!(official.provider, "openai");
    assert_eq!(official.status, "setup");
    assert!(!official.trusted && official.current_trust.is_empty());
    f.relay("tide.example")?;
    settle(&mut app);
    assert!(app.snapshot().trusted && !app.snapshot().paused);
    Ok(())
}

#[test]
fn trusted_openai_target_syncs_new_sources_both_ways_without_direction_approval() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    let a = app.snapshot();
    f.official_login("user-two", "second@example.invalid", "Second")?;
    let pending = app.handle("refresh", "")?;
    assert!(!pending.trusted && !pending.active.is_empty());
    settle(&mut app);
    assert_eq!(owner(&f)?.0, "user-one");
    let p = app.handle("preview", "")?;
    let b = app.handle("confirm", &p.token)?;
    assert!(b.trusted && !b.paused);
    assert_eq!(owner(&f)?.0, "user-two");
    drop(app);
    let mut app = f.service()?;
    for (user, trust) in [
        ("user-one", &a.current_trust),
        ("user-two", &b.current_trust),
    ] {
        f.official_login(user, "account@example.invalid", "Test")?;
        move_index(&f, "unseen", "new-workspace")?;
        assert_eq!(&app.handle("refresh", "")?.current_trust, trust);
        settle(&mut app);
        assert_eq!(owner(&f)?, (user.to_owned(), ACCOUNT.to_owned()));
        assert!(fs::read_to_string(&f.file)?.contains(user));
    }
    for action in ["approveOwnership", "confirmTransfer", "revokeTransfers"] {
        assert!(app.handle(action, "invalid").is_err());
    }
    Ok(())
}

fn rotate_key(f: &Fixture) -> Result<()> {
    let config =
        fs::read_to_string(f.home.join("config.toml"))?.replace(KEY, "synthetic-new-secret");
    fs::write(f.home.join("config.toml"), config.as_bytes())?;
    Connection::open(f.cc.join("cc-switch.db"))?.execute(
        "UPDATE providers SET settings_config=replace(settings_config,?1,?2)",
        params![KEY, "synthetic-new-secret"],
    )?;
    Ok(())
}

#[test]
fn credentials_and_stale_choices_cannot_inherit_approval() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = relay(&f)?;
    let a = app.snapshot();
    let original = fs::read(&f.file)?;
    let p = app.handle("preview", "")?;
    rotate_key(&f)?;
    assert_eq!(
        app.handle("confirm", &p.token).unwrap_err().to_string(),
        "target_changed"
    );
    let b = app.handle("refresh", "")?;
    assert_ne!(provider(&b).key, provider(&a).key);
    assert!(!b.trusted && !b.provider_trusted && !provider(&b).trusted);
    assert!(!b.trusts.iter().any(|t| t.current));
    assert!(app.handle("trustProvider", &provider(&a).key).is_err());
    approve_provider(&mut app)?;
    let new = app.handle("refresh", "")?;
    assert!(new.provider_trusted && !new.trusted && !provider(&new).authorized);
    assert_eq!(original, fs::read(&f.file)?);
    for text in [
        serde_json::to_string(&new)?,
        fs::read_to_string(f.state.join("settings.json"))?,
    ] {
        assert!(!text.contains(KEY) && !text.contains("synthetic-new-secret"));
    }
    f.relay("another.example")?;
    let old = app.handle("refresh", "")?;
    rotate_key(&f)?;
    assert!(app.handle("trustProvider", &provider(&old).key).is_err());
    assert!(!app.handle("refresh", "")?.provider_trusted);
    Ok(())
}

fn legacy_grant(f: &Fixture, user: &str, follow: bool) -> Result<serde_json::Value> {
    use sha2::{Digest, Sha256};
    let hash = |fields: &[&str]| {
        let mut h = Sha256::new();
        h.update(b"Suisei/v2");
        for field in fields {
            h.update([0]);
            h.update(field.as_bytes());
        }
        URL_SAFE_NO_PAD.encode(h.finalize())
    };
    let canonical = |p: &Path| -> Result<String> {
        let path = fs::canonicalize(p)?.to_string_lossy().into_owned();
        Ok(if cfg!(windows) {
            path.to_ascii_lowercase()
        } else {
            path
        })
    };
    let home = canonical(&f.home)?;
    let id = hash(&[
        "trust",
        &home,
        &home,
        &canonical(&f.cc)?,
        "custom",
        "main",
        "https://tide.example/v1",
        "user-one",
        ACCOUNT,
        user,
        ACCOUNT,
        if follow { "1" } else { "0" },
    ]);
    let label = |user: &str| {
        format!(
            "user-{} · ws-{}",
            &hash(&["account-user", user])[..6],
            &hash(&["account-workspace", ACCOUNT])[..6]
        )
    };
    let title = format!(
        "v2 · custom · #{} · tide.example:443 · {} → {} · {}",
        &id[..8],
        label("user-one"),
        label(user),
        if follow { "follow" } else { "fixed" }
    );
    Ok(json!({"id":id,"title":title}))
}

fn old_settings(f: &Fixture, bad: bool) -> Result<()> {
    let path = f.state.join("settings.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    data["version"] = json!(2);
    data.as_object_mut().unwrap().remove("api_providers");
    data["trusts"][1] = legacy_grant(f, "user-one", false)?;
    if bad {
        data["trusts"][1]["id"] = json!("x".repeat(43));
    }
    fs::write(path, serde_json::to_vec(&data)?)?;
    Ok(())
}

#[test]
fn v2_attached_grants_fold_by_provider_and_rule_without_writes_or_reordering() -> Result<()> {
    let f = Fixture::new()?;
    let old = relay(&f)?.handle("pause", "")?;
    let original = fs::read(&f.file)?;
    let path = f.state.join("settings.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    data["version"] = json!(2);
    data["last"] = json!({"user":"user-two", "account":ACCOUNT});
    let key = data["trusts"][1]["api"].clone();
    let mut official = data["trusts"][0].clone();
    official["transfers"] = json!(["a".repeat(43)]);
    let mut grants = vec![];
    for (user, follow) in [("user-one", false), ("user-two", false), ("user-two", true)] {
        let mut item = legacy_grant(&f, user, follow)?;
        item["api"] = key.clone();
        item["transfers"] = json!(["x".repeat(43)]);
        grants.push(item);
    }
    grants.insert(1, official);
    data["trusts"] = json!(grants);
    fs::write(&path, serde_json::to_vec(&data)?)?;
    let resumed = f.service()?.snapshot();
    assert!(resumed.paused && resumed.trusted && resumed.trusts.len() == 3);
    assert_ne!(resumed.message, "target_unconfirmed");
    assert_eq!(resumed.trusts[0].id, old.current_trust);
    assert_eq!(resumed.trusts[1].id, old.trusts[0].id);
    assert_eq!(resumed.trusts[2].rule, "follow");
    assert_eq!(fs::read(&f.file)?, original);
    let saved = fs::read_to_string(&path)?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&saved)?["version"],
        3
    );
    assert!(!saved.contains("transfers") && !saved.contains("v2 · custom"));
    assert_eq!(f.service()?.snapshot().trusts, resumed.trusts);
    assert_eq!(fs::read_to_string(&path)?, saved);
    Ok(())
}

#[test]
fn revoking_a_migrated_target_blocks_late_duplicates_but_preserves_the_other_rule() -> Result<()> {
    let f = Fixture::new()?;
    let existing = relay(&f)?.handle("pause", "")?;
    let path = f.state.join("settings.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    data["version"] = json!(2);
    let key = data["trusts"][1]["api"].clone();
    let mut grants = vec![];
    for (user, follow) in [("user-one", false), ("user-two", false), ("user-two", true)] {
        let mut item = legacy_grant(&f, user, follow)?;
        item["api"] = key.clone();
        grants.push(item);
    }
    data["trusts"] = json!(grants);
    fs::write(&path, serde_json::to_vec(&data)?)?;
    let mut app = f.service()?;
    assert!(app.snapshot().trusted);
    let revoked = app.handle("revoke", &existing.current_trust)?;
    assert!(!revoked.trusted && revoked.provider_trusted && revoked.paused);
    write_managed(&f, managed_account("user-two", ACCOUNT, "Second"))?;
    let restored = app.handle("refresh", "")?;
    assert!(!restored.trusted && restored.trusts.len() == 1);
    assert_eq!(restored.trusts[0].rule, "follow");
    assert!(app.handle("previewRule", "follow")?.trusted);
    Ok(())
}

#[test]
fn attached_legacy_grant_cannot_change_rule_or_credentials_by_label() -> Result<()> {
    for rotate in [false, true] {
        let f = Fixture::new()?;
        drop(relay(&f)?);
        let path = f.state.join("settings.json");
        let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        data["version"] = json!(2);
        let mut old = legacy_grant(&f, "user-one", false)?;
        old["api"] = data["trusts"][1]["api"].clone();
        if rotate {
            rotate_key(&f)?;
        } else {
            old["title"] = json!(old["title"].as_str().unwrap().replace("fixed", "follow"));
            data["follow_archived"] = json!(true);
        }
        data["trusts"][1] = old;
        fs::write(&path, serde_json::to_vec(&data)?)?;
        let snapshot = f.service()?.snapshot();
        assert_eq!(snapshot.provider_trusted, !rotate);
        assert!(!snapshot.trusted && !provider(&snapshot).authorized);
    }
    Ok(())
}

#[test]
fn legacy_exact_match_imports_only_the_proven_grant_and_never_rebinds() -> Result<()> {
    let f = Fixture::new()?;
    let previous = relay(&f)?.snapshot();
    old_settings(&f, false)?;
    let old = fs::read(&f.file)?;
    move_index(&f, "user-two", ACCOUNT)?;
    let mut app = f.service()?;
    let s = app.snapshot();
    assert!(s.provider_trusted && provider(&s).authorized && s.trusted);
    assert_eq!(s.current_trust, previous.current_trust);
    assert_eq!(s.trusts, previous.trusts);
    assert_eq!(old, fs::read(&f.file)?);
    assert_eq!(owner(&f)?.0, "user-two");
    let path = f.state.join("settings.json");
    let saved = fs::read(&path)?;
    drop(app);
    app = f.service()?;
    assert_eq!(saved, fs::read(&path)?);
    rotate_key(&f)?;
    assert!(!app.handle("refresh", "")?.provider_trusted);
    Ok(())
}

#[test]
fn legacy_import_requires_complete_digest_and_ignores_later_login() -> Result<()> {
    for bad in [false, true] {
        let f = Fixture::new()?;
        let old = relay(&f)?.snapshot();
        old_settings(&f, bad)?;
        f.official_login("user-two", "second@example.invalid", "Second")?;
        let mut app = f.service()?;
        f.relay("tide.example")?;
        let b = app.handle("refresh", "")?;
        assert_eq!(b.provider_trusted, !bad);
        assert_eq!(b.trusted, !bad);
        assert_eq!(provider(&b).authorized, !bad);
        assert!(b.active.is_empty() && old.active.is_empty());
        assert_eq!(owner(&f)?.0, "user-one");
        if bad {
            approve_provider(&mut app)?;
            assert!(!app.snapshot().trusted);
        }
    }
    Ok(())
}

#[test]
fn busy_session_syncs_to_trusted_target_on_unlock() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    move_index(&f, "user-two", ACCOUNT)?;
    let held = fs::File::create(f.home.join(format!("thread-writer-locks/{ID}.lock")))?;
    held.try_lock()?;
    settle(&mut app);
    assert_eq!(owner(&f)?.0, "user-two");
    assert_eq!(app.snapshot().busy, 1);
    drop(held);
    settle(&mut app);
    assert_eq!(owner(&f)?.0, "user-one");
    Ok(())
}

#[test]
fn archive_rule_scopes_relay_trust_but_does_not_assign_owners() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = relay(&f)?;
    let first = app.snapshot();
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute("UPDATE threads SET archived=1", [])?;
    assert_eq!(
        app.handle("preview", "").unwrap_err().to_string(),
        "plan_failed"
    );
    fs::rename(
        &f.file,
        f.home.join(format!("archived_sessions/rollout-{ID}.jsonl")),
    )?;
    move_index(&f, "other", "workspace")?;
    for (rule, expected) in [
        ("fixed", "openai"),
        ("follow", "custom"),
        ("fixed", "openai"),
    ] {
        let p = app.handle("previewRule", rule)?;
        assert_eq!(p.trusted, rule == "fixed");
        let ok = app.handle("confirm", &p.token)?;
        assert!(ok.trusted);
        assert_eq!(ok.current_trust == first.current_trust, rule == "fixed");
        assert_eq!(owner(&f)?, ("other".into(), "workspace".into()));
        assert_eq!(
            db.query_row("SELECT model_provider FROM threads", [], |r| r
                .get::<_, String>(0))?,
            expected
        );
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn blocked_import_is_atomic_and_preserves_the_old_record_for_retry() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new()?;
    let before = relay(&f)?.snapshot();
    old_settings(&f, false)?;
    let path = f.state.join("settings.json");
    let original = fs::read(&path)?;
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)?;
    let mut app = f.service()?;
    let s = app.snapshot();
    assert!(s.catalog.migration_failed && !s.trusted && !s.provider_trusted);
    let key = &provider(&s).key;
    assert_eq!(
        app.handle("trustProvider", key).unwrap_err().to_string(),
        "settings_write_failed"
    );
    assert_eq!(fs::read(&path)?, original);
    drop(held);
    let after = app.handle("refresh", "")?;
    assert!(!after.catalog.migration_failed && after.trusted && after.provider_trusted);
    assert_eq!(after.current_trust, before.current_trust);
    assert_eq!(after.last_sync, before.last_sync);
    Ok(())
}

#[test]
fn invalid_provider_bindings_do_not_load_or_rewrite_settings() -> Result<()> {
    let f = Fixture::new()?;
    drop(relay(&f)?);
    let path = f.state.join("settings.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    data["api_providers"] = json!({});
    let broken = serde_json::to_vec(&data)?;
    fs::write(&path, &broken)?;
    assert!(matches!(f.service(),Err(e) if e.to_string()=="settings_invalid"));
    assert_eq!(fs::read(&path)?, broken);
    Ok(())
}
