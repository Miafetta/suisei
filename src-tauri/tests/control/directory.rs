use super::*;
use sha2::{Digest, Sha256};

fn add_catalog(f: &Fixture) -> Result<()> {
    let mut second = managed_account("user-two", ACCOUNT, "Second");
    second["account_id"] = json!("another-slot");
    let mut third = managed_account("user-two", ID, "Other workspace");
    third["account_id"] = json!("third-slot");
    let mut bad = managed_account("user-error", ACCOUNT, "Invalid");
    bad["account_id"] = json!("conflict");
    bad["chatgpt_account_id"] = json!(ID);
    fs::write(
        f.cc.join("codex_oauth_auth.json"),
        json!({"version":2,"accounts":{
          "another-slot":second,"third-slot":third,"conflict":bad,
          "missing":{"account_id":"missing","refresh_token":KEY,"email":"pending@example.invalid"}
        }})
        .to_string(),
    )?;
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    let raw = json!({"auth":{"OPENAI_API_KEY":KEY},"config":format!("base_url = 'https://api.example/{KEY}/v1'")});
    db.execute(
        "INSERT INTO providers VALUES('a','codex','Example','third_party',?1,0,0,'{}')",
        [raw.to_string()],
    )?;
    db.execute_batch(
        "INSERT INTO providers VALUES('b','codex','Local','custom','{}',0,0,'{}');
        INSERT INTO providers VALUES('c','other','Wrong app','custom','{}',0,0,'{}');",
    )?;
    Ok(())
}

fn untouched(f: &Fixture) -> Result<Vec<Vec<u8>>> {
    [
        f.file.clone(),
        f.home.join("state_5.sqlite"),
        f.home.join("config.toml"),
        f.home.join("auth.json"),
        f.cc.join("settings.json"),
        f.cc.join("cc-switch.db"),
        f.cc.join("codex_oauth_auth.json"),
    ]
    .into_iter()
    .map(|p| Ok(fs::read(p)?))
    .collect()
}

#[test]
fn unbound_catalog_and_primary_selection_neither_switch_nor_consent() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = f.service()?;
    assert_eq!(app.snapshot().catalog.accounts.len(), 1);
    add_catalog(&f)?;
    let original = untouched(&f)?;
    let before = app.tick().unwrap();
    assert!(before.primary.is_empty() && before.trusts.is_empty());
    let list = &before.catalog;
    assert_eq!(list.accounts.len(), 5);
    assert_eq!(list.accounts.iter().filter(|a| a.current).count(), 1);
    assert_eq!(list.accounts.iter().filter(|a| a.selectable).count(), 3);
    assert!(list
        .accounts
        .iter()
        .any(|a| a.email == "pending@example.invalid"
            && a.label.is_empty()
            && !a.selectable
            && !a.current
            && !a.primary
            && !a.trusted));
    assert_eq!(list.providers.len(), 2);
    assert!(list
        .providers
        .iter()
        .any(|p| p.name == "Local" && !p.available));
    assert!(list
        .providers
        .iter()
        .any(|p| p.name == "Example" && p.available && p.endpoint.contains("•••")));
    let wire = serde_json::to_string(&before.catalog)?;
    for secret in [
        KEY,
        "user-two",
        ACCOUNT,
        "another-slot",
        "third-slot",
        "Wrong app",
        "Invalid",
        "id_token",
        "refresh_token",
    ] {
        assert!(!wire.contains(secret));
    }
    let other = list.accounts.iter().find(|a| a.name == "Second").unwrap();
    let target = other.key.clone();
    let saved = app.handle("selectPrimary", &target)?;
    assert_eq!(saved.primary, other.label);
    assert_ne!(saved.primary, saved.login);
    assert_eq!(saved.login, before.login);
    assert_eq!(saved.active, saved.login);
    assert!(saved.paused && !saved.trusted && saved.trusts.is_empty() && saved.token.is_empty());
    assert!(saved
        .catalog
        .accounts
        .iter()
        .any(|a| a.primary && !a.current && !a.trusted && a.key == target));
    let preferences = fs::read_to_string(f.state.join("settings.json"))?;
    assert!(!preferences.contains("first@example.invalid"));
    assert!(!preferences.contains("pending@example.invalid"));
    assert!(app.handle("resume", "")?.paused);
    app.tick();
    drop(app);
    let mut app = f.service()?;
    let reopened = app.snapshot();
    assert_eq!(reopened.primary, saved.primary);
    assert!(reopened.paused && !reopened.trusted);
    let p = app.handle("preview", "")?;
    assert_eq!(p.primary, other.label);
    assert_eq!(p.active, before.login);
    app.handle("cancel", "")?;
    assert!(app.handle("confirm", &p.token).is_err());
    assert_eq!(untouched(&f)?, original);
    assert!(!f.state.join("backups").exists());
    let p = app.handle("preview", "")?;
    let approved = app.handle("confirm", &p.token)?;
    assert!(approved.trusted && !approved.paused && approved.trusts.len() == 1);
    assert!(approved
        .catalog
        .accounts
        .iter()
        .any(|a| a.current && a.trusted && !a.primary));
    assert!(!approved
        .catalog
        .accounts
        .iter()
        .any(|a| a.primary && a.trusted));
    let prior = approved.trusts[0].id.clone();
    let active = approved
        .catalog
        .accounts
        .iter()
        .find(|a| a.current)
        .unwrap();
    let changed = app.handle("selectPrimary", &active.key)?;
    assert!(changed.paused && !changed.trusted && changed.trusts.len() == 1);
    assert_eq!(changed.trusts[0].id, prior);
    assert_eq!(changed.last_sync, approved.last_sync);
    Ok(())
}

#[test]
fn catalog_blocks_forged_stale_deleted_and_cross_directory_choices() -> Result<()> {
    let f = Fixture::new()?;
    add_catalog(&f)?;
    let mut app = f.service()?;
    let s = app.snapshot();
    let other = s
        .catalog
        .accounts
        .iter()
        .find(|a| a.name == "Second")
        .unwrap();
    let invalid = s.catalog.accounts.iter().find(|a| !a.selectable).unwrap();
    let settings = fs::read(f.state.join("settings.json"))?;
    for choice in [
        &other.label,
        &invalid.key,
        &s.catalog.providers[0].key,
        &"x".repeat(43),
    ] {
        assert!(app.handle("selectPrimary", choice).is_err());
    }
    let g = Fixture::new()?;
    add_catalog(&g)?;
    assert!(g.service()?.handle("selectPrimary", &other.key).is_err());
    let source = f.cc.join("codex_oauth_auth.json");
    let old = fs::read(&source)?;
    fs::write(&source, "{")?;
    let original = fs::read(&f.file)?;
    assert!(app.handle("selectPrimary", &other.key).is_err());
    assert!(app.snapshot().catalog.incomplete);
    assert_eq!(settings, fs::read(f.state.join("settings.json"))?);
    assert!(app.snapshot().primary.is_empty());
    fs::write(&source, old)?;
    app.handle("refresh", "")?;
    fs::remove_file(source)?;
    assert!(app.handle("selectPrimary", &other.key).is_err());
    assert_eq!(app.snapshot().catalog.accounts.len(), 1);
    assert_eq!(fs::read(f.file)?, original);
    Ok(())
}

#[test]
fn choose_offline_when_signed_out_and_while_using_an_api() -> Result<()> {
    for api in [false, true] {
        let f = Fixture::new()?;
        add_catalog(&f)?;
        if api {
            f.relay("sample.example")?;
        } else {
            fs::remove_file(f.home.join("auth.json"))?;
        }
        let mut app = Service::new(f.user.clone(), f.state.clone())?;
        if cfg!(target_os = "macos") {
            app.handle("enableWrites", "yes")?;
        }
        let refreshed = app.handle("refresh", "");
        assert_eq!(refreshed.is_ok(), api);
        let s = app.snapshot();
        assert!(s.login.is_empty() && s.trusts.is_empty());
        assert!(!s.catalog.accounts.iter().any(|a| a.current));
        assert_eq!(
            s.catalog.providers.iter().filter(|p| p.current).count(),
            usize::from(api)
        );
        let chosen = s
            .catalog
            .accounts
            .iter()
            .find(|a| a.name == "Second")
            .unwrap();
        let original = fs::read(&f.file)?;
        let after = app.handle("selectPrimary", &chosen.key)?;
        assert!(after.paused && after.trusts.is_empty() && after.login.is_empty());
        if api {
            let preview = app.handle("preview", "")?;
            assert!(preview.source.is_empty() && preview.active.is_empty());
            app.handle("cancel", "")?;
        } else {
            assert!(app.handle("preview", "").is_err());
        }
        assert_eq!(fs::read(&f.file)?, original);
        assert!(!f.home.join("auth.json").exists());
        assert!(!f.state.join("backups").exists());
    }
    Ok(())
}

#[test]
fn ordering_only_permutes_existing_grants_and_survives_restart() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    for user in ["user-two", "user-three"] {
        login(&f.home, user)?;
        let p = app.handle("preview", "")?;
        app.handle("confirm", &p.token)?;
    }
    let s = app.snapshot();
    let before: Vec<_> = s.trusts.iter().map(|x| x.id.clone()).collect();
    assert_eq!(before.len(), 3);
    let after = vec![before[2].clone(), before[0].clone(), before[1].clone()];
    let file = f.state.join("settings.json");
    let orig = fs::read(&file)?;
    let session = fs::read(&f.file)?;
    for wrong in [
        json!([before[0]]),
        json!([before[0], before[1], before[1]]),
        json!([before[2], before[0], "forged"]),
    ] {
        assert!(app
            .handle(
                "orderTrusts",
                &json!({"before":before,"after":wrong}).to_string()
            )
            .is_err());
        assert_eq!(fs::read(&file)?, orig);
        assert_eq!(app.snapshot(), s);
    }
    let request = json!({"before":before,"after":after}).to_string();
    let ordered = app.handle("orderTrusts", &request)?;
    let mut expected = s.clone();
    expected.trusts.rotate_right(1);
    assert_eq!(ordered, expected);
    let mut disk: serde_json::Value = serde_json::from_slice(&orig)?;
    disk["trusts"].as_array_mut().unwrap().rotate_right(1);
    let updated: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    // Windows encrypts the optional display cache again on every atomic save.
    disk["display_profiles"] = updated["display_profiles"].clone();
    assert_eq!(disk, updated);
    assert!(app.handle("orderTrusts", &request).is_err());
    drop(app);
    let mut app = f.service()?;
    let now = app.snapshot();
    assert_eq!(
        now.trusts.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        after
    );
    assert_eq!(now.current_trust, s.current_trust);
    assert!(now.trusted && !now.paused);
    let p = app.handle("preview", "")?;
    let reverse = json!({"before":after,"after":before}).to_string();
    assert!(app.handle("orderTrusts", &reverse).is_err());
    assert_eq!(app.snapshot().token, p.token);
    app.handle("cancel", "")?;
    app.handle("revoke", &after[1])?;
    assert!(app.handle("orderTrusts", &reverse).is_err());
    assert_eq!(app.snapshot().trusts.len(), 2);
    assert_eq!(fs::read(&f.file)?, session);
    Ok(())
}

#[test]
fn directory_never_displays_credentials_repeated_in_profile_fields() -> Result<()> {
    let f = Fixture::new()?;
    login_as(&f.home, "user-one", "alice@example.invalid", Some(KEY))?;
    let other = managed_account("user-two", ACCOUNT, KEY);
    fs::write(f.cc.join("codex_oauth_auth.json"),json!({"version":2,"accounts":{
        "managed-first":other,
        "pending":{"account_id":"pending","refresh_token":KEY,"email":format!("{KEY}@example.invalid")}
    }}).to_string())?;
    let now = f.service()?.snapshot();
    assert_eq!(now.catalog.accounts.len(), 3);
    assert!(now.catalog.accounts.iter().all(|a| a.name.is_empty()));
    assert!(!serde_json::to_string(&now)?.contains(KEY));
    Ok(())
}

#[test]
fn setting_an_openai_primary_does_not_pause_or_reassign_a_trusted_relay() -> Result<()> {
    let f = Fixture::new()?;
    f.relay("sample.example")?;
    add_catalog(&f)?;
    let mut app = f.service()?;
    approve_provider(&mut app)?;
    let preview = app.handle("preview", "")?;
    let before = app.handle("confirm", &preview.token)?;
    let file = fs::read(&f.file)?;
    assert!(before.primary.is_empty() && before.trusted);
    let account = before
        .catalog
        .accounts
        .iter()
        .find(|a| a.name == "Second")
        .unwrap();
    let after = app.handle("selectPrimary", &account.key)?;
    assert!(!after.primary.is_empty() && after.active.is_empty());
    assert!(after.trusted && !after.paused);
    assert_eq!(before.current_trust, after.current_trust);
    assert_eq!(after.trusts, before.trusts);
    assert_eq!(fs::read(&f.file)?, file);
    Ok(())
}

#[test]
fn first_api_rule_review_requires_fresh_explicit_approval() -> Result<()> {
    let f = Fixture::new()?;
    f.relay("test.example")?;
    write_managed(&f, managed_account("user-one", ACCOUNT, "First"))?;
    let mut app = f.service()?;
    let start = app.snapshot();
    let account = &start
        .catalog
        .accounts
        .iter()
        .find(|a| a.selectable)
        .unwrap()
        .key;
    let file = fs::read(&f.file)?;
    let saved = app.handle("selectPrimary", account)?;
    assert!(saved.paused && !saved.trusted && saved.trusts.is_empty());
    approve_provider(&mut app)?;
    let first = app.handle("preview", "")?;
    let second = app.handle("previewRule", "follow")?;
    assert!(second.follow_archived && second.paused && !second.trusted);
    assert_ne!(first.token, second.token);
    assert!(app.handle("confirm", &first.token).is_err());
    app.handle("cancel", "")?;
    let now = app.snapshot();
    assert!(now.paused && !now.follow_archived && now.trusts.is_empty());
    assert_eq!(file, fs::read(&f.file)?);
    let fresh = app.handle("previewRule", "follow")?;
    let ok = app.handle("confirm", &fresh.token)?;
    assert!(ok.trusted && !ok.paused && ok.follow_archived);
    assert!(ok.catalog.providers.iter().any(|p| p.current && p.trusted));
    assert!(ok.catalog.accounts.iter().all(|a| !a.trusted));
    f.relay("another.example")?;
    let changed = app.handle("refresh", "")?;
    assert!(!changed.trusted);
    assert!(changed
        .catalog
        .providers
        .iter()
        .any(|p| p.current && !p.trusted));
    Ok(())
}

#[test]
fn standalone_and_nameless_identities_need_full_workspace_evidence() -> Result<()> {
    let f = Fixture::new()?;
    let stored = fs::read_to_string(f.home.join("auth.json"))?;
    let json = json!({"auth":serde_json::from_str::<serde_json::Value>(&stored)?});
    let db = Connection::open(f.cc.join("cc-switch.db"))?;
    db.execute(
        "INSERT INTO providers VALUES('old','codex','Official','official',?1,0,0,'{}')",
        [json.to_string()],
    )?;
    login_as(&f.home, "user-no-profile", "", None)?;
    let mut app = f.service()?;
    let list = app.snapshot().catalog.accounts;
    assert_eq!(list.len(), 2);
    let current = list.iter().find(|item| item.current).unwrap();
    assert!(current.selectable && current.name.is_empty() && current.email.is_empty());
    let stored = list.iter().find(|item| !item.current).unwrap();
    let saved = app.handle("selectPrimary", &stored.key)?;
    assert!(saved.paused && !saved.trusted);
    assert_eq!(saved.primary, stored.label);
    assert_eq!(saved.login, current.label);
    let mut conflict = json;
    conflict["auth"]["tokens"]["account_id"] = json!(ID);
    db.execute(
        "UPDATE providers SET settings_config=?1 WHERE id='old'",
        [conflict.to_string()],
    )?;
    let now = app.handle("refresh", "")?;
    assert!(now
        .catalog
        .accounts
        .iter()
        .any(|a| a.primary && !a.selectable));
    assert!(app.handle("selectPrimary", &current.key)?.paused);
    assert!(app.handle("selectPrimary", &stored.key).is_err());
    Ok(())
}

#[test]
fn current_official_account_does_not_borrow_a_different_providers_trust() -> Result<()> {
    let f = Fixture::new()?;
    let mut app = bound_service(&f)?;
    app.handle("pause", "")?;
    assert!(app.snapshot().catalog.accounts[0].trusted);
    Connection::open(f.cc.join("cc-switch.db"))?.execute_batch(
        "UPDATE providers SET is_current=0;
        INSERT INTO providers VALUES('alt','codex','Other official','official','{}',1,0,'{}');",
    )?;
    fs::write(
        f.cc.join("settings.json"),
        json!({"currentProviderCodex":"alt","unifyCodexSessionHistory":false}).to_string(),
    )?;
    let now = app.handle("refresh", "")?;
    assert!(!now.trusted && now.paused);
    assert_eq!(now.trusts.len(), 1);
    assert!(now
        .catalog
        .accounts
        .iter()
        .any(|a| a.current && a.primary && !a.trusted));
    Ok(())
}

#[test]
fn matching_v1_primary_survives_without_legacy_grants() -> Result<()> {
    let f = Fixture::new()?;
    let s = bound_service(&f)?.snapshot();
    let settings = f.state.join("settings.json");
    let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&settings)?)?;
    let mut sha = Sha256::new();
    sha.update(b"CodexProviderSync/v1\0directory-scope");
    for path in [&f.home, &f.home, &f.cc] {
        let p = fs::canonicalize(path)?;
        let p = p.to_str().unwrap();
        let text = if cfg!(windows) {
            p.replace('/', "\\").to_ascii_lowercase()
        } else {
            p.to_string()
        };
        sha.update([0]);
        sha.update(text.as_bytes());
    }
    legacy["directory_scope"] = json!(URL_SAFE_NO_PAD.encode(sha.finalize()));
    legacy["version"] = json!(1);
    legacy.as_object_mut().unwrap().remove("format");
    fs::write(&settings, legacy.to_string())?;
    for _ in 0..2 {
        let mut app = Service::new(f.user.clone(), f.state.clone())?;
        let now = app.handle("refresh", "")?;
        assert_eq!(now.primary, s.primary);
        assert!(now.paused && !now.trusted && now.trusts.is_empty());
        assert!(!now.autostart && now.last_sync.is_empty());
    }
    Ok(())
}
