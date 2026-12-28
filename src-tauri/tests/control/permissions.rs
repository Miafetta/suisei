use super::*;
use suisei::service::Snapshot;

fn relay(f: &Fixture) -> Result<Service> {
    let mut app = bound_service(f)?;
    f.relay("tide.example")?;
    approve_provider(&mut app)?;
    let p = app.handle("preview", "")?;
    assert!(p.transfers.is_empty());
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
fn trusting_a_provider_does_not_assign_ownership_start_sync_or_approve_a_transfer() -> Result<()> {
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
    assert_eq!(
        app.handle("confirmTransfer", &p.token)
            .unwrap_err()
            .to_string(),
        "preview_changed"
    );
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
fn account_switch_keeps_service_only_and_revoke_cascades_without_revival() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = relay(&f)?;
    let a = app.snapshot();
    let original = fs::read(&f.file)?;
    let b = switch_user(&f, &mut app)?;
    assert_eq!(provider(&a).key, provider(&b).key);
    assert!(b.provider_trusted && provider(&b).trusted && !provider(&b).authorized && !b.trusted);
    assert_eq!(b.transfers.len(), 1);
    assert_eq!(b.transfers[0].count, 1);
    assert_eq!(
        (&b.transfers[0].from, &b.transfers[0].to),
        (&a.active, &b.active)
    );
    settle(&mut app);
    assert_eq!(fs::read(&f.file)?, original);
    let p = app.handle("preview", "")?;
    assert_eq!(
        app.handle("confirm", &p.token).unwrap_err().to_string(),
        "ownership_required"
    );
    assert_eq!(owner(&f)?.0, "user-one");
    let p = app.handle("preview", "")?;
    assert_eq!(
        app.handle("confirmTransfer", &p.token)
            .unwrap_err()
            .to_string(),
        "ownership_required"
    );
    let p = app.handle("preview", "")?;
    let own = app.handle("approveOwnership", &p.token)?;
    assert!(provider(&own).authorized && own.paused && !own.trusted && own.provider_trusted);
    assert_eq!(own.last_sync, a.last_sync);
    assert_eq!(own.backup.entries.len(), a.backup.entries.len());
    assert_eq!(original, fs::read(&f.file)?);
    assert_eq!(owner(&f)?.0, "user-one");
    drop(app);
    let mut app = f.service()?;
    assert!(app.handle("resume", "")?.paused);
    let p = app.handle("preview", "")?;
    assert_eq!(
        app.handle("confirm", &p.token).unwrap_err().to_string(),
        "transfer_required"
    );
    let p = app.handle("preview", "")?;
    let ok = app.handle("confirmTransfer", &p.token)?;
    assert!(ok.trusted && provider(&ok).authorized && ok.transfers.is_empty());
    assert_eq!(owner(&f)?.0, "user-two");
    assert_eq!(ok.trusts.len(), 3);
    assert_eq!(
        ok.trusts.iter().find(|t| t.current).unwrap().transfer_count,
        1
    );
    let cleared = app.handle("revokeTransfers", &ok.current_trust)?;
    assert!(cleared.paused && provider(&cleared).authorized && cleared.provider_trusted);
    assert!(cleared.trusts.iter().all(|t| t.transfer_count == 0));
    move_index(&f, "user-one", ACCOUNT)?;
    let blocked = app.handle("resume", "")?;
    assert!(blocked.paused && !blocked.trusted && blocked.transfers.len() == 1);
    move_index(&f, "user-two", ACCOUNT)?;
    let preview = app.handle("previewRule", "follow")?;
    assert!(!preview.trusted && preview.provider_trusted);
    assert!(app.handle("revokeProvider", &provider(&ok).key).is_err());
    app.handle("cancel", "")?;
    let revoked = app.handle("revokeProvider", &provider(&ok).key)?;
    assert!(!revoked.provider_trusted && !revoked.trusted && revoked.paused);
    assert_eq!(revoked.trusts.len(), 1);
    assert_eq!(revoked.trusts[0].provider, "openai");
    drop(app);
    let mut app = f.service()?;
    approve_provider(&mut app)?;
    assert!(app.handle("resume", "")?.paused);
    assert_eq!(owner(&f)?.0, "user-two");
    Ok(())
}

#[test]
fn automatic_transfer_is_directional_owner_and_workspace_specific_even_after_restart() -> Result<()>
{
    let f = Fixture::new()?;
    let mut app = relay(&f)?;
    let first = app.snapshot();
    let original = fs::read(&f.file)?;
    move_index(&f, "user-two", ACCOUNT)?;
    settle(&mut app);
    let pending = app.snapshot();
    assert!(pending.provider_trusted && provider(&pending).authorized && !pending.trusted);
    assert_eq!(pending.transfers.len(), 1);
    assert_eq!(owner(&f)?.0, "user-two");
    app.handle("pause", "")?;
    assert!(app.handle("resume", "")?.paused);
    let p = app.handle("preview", "")?;
    move_index(&f, "user-three", ACCOUNT)?;
    assert_eq!(
        app.handle("confirmTransfer", &p.token)
            .unwrap_err()
            .to_string(),
        "preview_changed"
    );
    assert_eq!(owner(&f)?.0, "user-three");
    assert_eq!(original, fs::read(&f.file)?);
    move_index(&f, "user-two", ACCOUNT)?;
    let p = app.handle("preview", "")?;
    assert_eq!(p.transfers[0].to, first.active);
    app.handle("confirmTransfer", &p.token)?;
    drop(app);
    move_index(&f, "user-two", ACCOUNT)?;
    let mut app = f.service()?;
    assert!(app.snapshot().trusted && app.snapshot().transfers.is_empty());
    settle(&mut app);
    assert_eq!(owner(&f)?.0, "user-one");
    move_index(&f, "user-two", "another-workspace")?;
    let p = app.handle("refresh", "")?;
    assert!(!p.trusted && !p.transfers.is_empty());
    move_index(&f, "user-two", ACCOUNT)?;
    let p = app.handle("previewRule", "follow")?;
    assert!(!p.transfers.is_empty() && !p.trusted);
    app.handle("cancel", "")?;
    let b = switch_user(&f, &mut app)?;
    assert_eq!(b.transfers.len(), 1);
    assert_eq!(b.transfers[0].from, first.active);
    Ok(())
}

#[test]
fn both_index_and_header_are_checked_incomplete_sources_are_never_remembered() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    move_index(&f, "user-two", ACCOUNT)?;
    fs::write(
        &f.file,
        fs::read_to_string(&f.file)?.replace("user-one", "user-three"),
    )?;
    let p = app.handle("preview", "")?;
    assert_eq!(p.transfers.len(), 2);
    assert!(p.transfers.iter().all(|t| t.count == 1 && t.reusable));
    assert!(!serde_json::to_string(&p)?.contains("user-three"));
    let ok = app.handle("confirmTransfer", &p.token)?;
    assert!(ok.trusted);
    for _ in 0..2 {
        move_index(&f, "user-two", "")?;
        let p = app.handle("preview", "")?;
        assert_eq!(p.transfers.len(), 1);
        assert!(!p.transfers[0].reusable && p.transfers[0].from.is_empty());
        app.handle("confirmTransfer", &p.token)?;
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

fn old_settings(f: &Fixture, bad: bool) -> Result<()> {
    let path = f.state.join("settings.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    data.as_object_mut().unwrap().remove("api_providers");
    for item in data["trusts"].as_array_mut().unwrap() {
        let obj = item.as_object_mut().unwrap();
        obj.remove("transfers");
        if obj.remove("api").is_some() && bad {
            obj.insert("id".to_owned(), json!("x".repeat(43)));
        }
    }
    fs::write(path, serde_json::to_vec(&data)?)?;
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
    assert!(s.provider_trusted && provider(&s).authorized && !s.trusted && s.transfers.len() == 1);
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
fn legacy_labels_never_authorize_a_guess_or_a_new_owner() -> Result<()> {
    for bad in [false, true] {
        let f = Fixture::new()?;
        let old = relay(&f)?.snapshot();
        old_settings(&f, bad)?;
        f.official_login("user-two", "second@example.invalid", "Second")?;
        let mut app = f.service()?;
        f.relay("tide.example")?;
        let b = app.handle("refresh", "")?;
        assert_eq!(b.provider_trusted, !bad);
        assert!(!b.trusted && !provider(&b).authorized && b.active != old.active);
        assert_eq!(owner(&f)?.0, "user-one");
        if bad {
            approve_provider(&mut app)?;
            assert!(!app.snapshot().trusted);
        }
    }
    Ok(())
}

#[test]
fn a_busy_session_is_not_approved_in_advance_and_is_rechecked_on_unlock() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = relay(&f)?;
    move_index(&f, "user-two", ACCOUNT)?;
    let original = fs::read(&f.file)?;
    let held = fs::File::create(f.home.join(format!("thread-writer-locks/{ID}.lock")))?;
    held.try_lock()?;
    let p = app.handle("preview", "")?;
    assert!(p.transfers.is_empty() && p.busy == 1);
    app.handle("confirm", &p.token)?;
    assert_eq!(owner(&f)?.0, "user-two");
    drop(held);
    settle(&mut app);
    assert_eq!(owner(&f)?.0, "user-two");
    assert_eq!(app.snapshot().transfers.len(), 1);
    assert_eq!(original, fs::read(&f.file)?);
    Ok(())
}

#[test]
fn fixed_archives_and_following_archives_require_different_ownership_and_transfer_consent(
) -> Result<()> {
    let f = Fixture::new()?;
    let mut app = relay(&f)?;
    let first = app.snapshot();
    let second = switch_user(&f, &mut app)?;
    let db = Connection::open(f.home.join("state_5.sqlite"))?;
    db.execute("UPDATE threads SET archived=1", [])?;
    // A half-completed archive must not produce any authorization.
    assert_eq!(
        app.handle("preview", "").unwrap_err().to_string(),
        "plan_failed"
    );
    fs::rename(
        &f.file,
        f.home.join(format!("archived_sessions/rollout-{ID}.jsonl")),
    )?;
    let p = app.handle("preview", "")?;
    assert!(p.transfers.is_empty() && p.archives == 1);
    let pinned = app.handle("confirm", &p.token)?;
    assert!(pinned.trusted && !pinned.follow_archived);
    assert_eq!(owner(&f)?.0, "user-one");
    let p = app.handle("previewRule", "follow")?;
    assert_eq!(p.transfers.len(), 1);
    assert_eq!(p.transfers[0].from, first.active);
    assert_eq!(p.transfers[0].to, second.active);
    let assigned = app.handle("approveOwnership", &p.token)?;
    assert!(assigned.provider_trusted && assigned.follow_archived && assigned.paused);
    assert_eq!(owner(&f)?.0, "user-one");
    let p = app.handle("preview", "")?;
    app.handle("confirmTransfer", &p.token)?;
    assert_eq!(owner(&f)?.0, "user-two");
    let p = app.handle("previewRule", "fixed")?;
    assert_eq!(p.current_trust, pinned.current_trust);
    assert_eq!(p.transfers[0].from, second.active);
    assert_eq!(p.transfers[0].to, first.active);
    assert_eq!(
        app.handle("confirm", &p.token).unwrap_err().to_string(),
        "transfer_required"
    );
    assert_eq!(owner(&f)?.0, "user-two");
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
