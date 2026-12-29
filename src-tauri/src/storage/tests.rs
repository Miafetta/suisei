use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const DAY: i64 = 86_400_000_000_000;
const BODY: &[u8] = b"{\"type\":\"message\",\"text\":\"hello\"}\r\n";

struct Fx {
    _tmp: Option<tempfile::TempDir>,
    paths: Paths,
}

impl Fx {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let home = base.join("home #%");
        let sqlite = base.join("db #%");
        let cc = base.join("cc");
        for d in [&home, &sqlite, &cc] {
            fs::create_dir_all(d).unwrap();
        }
        fs::create_dir_all(home.join("thread-writer-locks")).unwrap();
        fs::create_dir_all(home.join("sessions")).unwrap();
        fs::create_dir_all(home.join("archived_sessions")).unwrap();
        let db = Connection::open(sqlite.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, archived INTEGER, model_provider TEXT, \
            creator_user_id TEXT, creator_account_id TEXT, title TEXT); \
            INSERT INTO threads VALUES ('aaa',0,'custom',NULL,NULL,'keep'), ('zzz',1,'openai','user-main','acct-main','untouched');")
            .unwrap();
        let hist = Connection::open(sqlite.join("thread_history_1.sqlite")).unwrap();
        hist.execute_batch("CREATE TABLE thread_turns (thread_id TEXT, rollout_byte_offset INTEGER, rollout_end_byte_offset INTEGER); \
            CREATE TABLE thread_history_projection_state (thread_id TEXT, next_rollout_byte_offset INTEGER, items_revision_byte_offset INTEGER); \
            INSERT INTO thread_turns VALUES ('bbb',150,NULL); \
            INSERT INTO thread_history_projection_state VALUES ('bbb',180,0);").unwrap();
        for (name, id) in [("rollout-aaa.jsonl", "aaa"), ("rollout-ccc.jsonl", "ccc")] {
            let mut data = meta(id, "custom");
            data.extend_from_slice(BODY);
            fs::write(home.join("sessions").join(name), data).unwrap();
        }
        Fx {
            _tmp: Some(tmp),
            paths: Paths { home, sqlite, cc },
        }
    }
    /// 子进程只使用父进程指定的临时目录，不持有 TempDir 的所有权。
    fn open(paths: Paths) -> Self {
        Self { _tmp: None, paths }
    }
    fn file(&self, name: &str) -> PathBuf {
        self.paths.home.join("sessions").join(name)
    }
    fn store(&self) -> Store<'_> {
        Store::new(&self.paths, self.paths.home.parent().unwrap())
    }
    fn ctx(&self) -> Ctx {
        self.store().context().unwrap()
    }
    fn inspect(&self, days: u32) -> Result<BackupInfo> {
        inspect_with(self.store(), days, 0, |_| {
            Ok::<BTreeSet<String>, anyhow::Error>(BTreeSet::new())
        })
    }
}

fn meta(id: &str, provider: &str) -> Vec<u8> {
    let mut payload = serde_json::json!({"id": id, "model_provider": provider});
    if provider != "custom" {
        payload["account_scoped"] = true.into();
        payload["creator_user_id"] = "user-active".into();
        payload["creator_account_id"] = "acct-active".into();
    }
    let mut out =
        serde_json::to_vec(&serde_json::json!({"type": "session_meta", "payload": payload}))
            .unwrap();
    out.push(b'\n');
    out
}
fn target() -> Target {
    Target {
        accounts: Some(crate::Accounts {
            primary: crate::Identity {
                user: "user-main".into(),
                account: "acct-main".into(),
            },
            active: crate::Identity {
                user: "user-active".into(),
                account: "acct-active".into(),
            },
        }),
        follow_archived: true,
    }
}
fn edit(fx: &Fx, name: &str, thread: &str, provider: &str) -> FileEdit {
    let p = fx.file(name);
    let m = fs::symlink_metadata(&p).unwrap();
    FileEdit {
        relative: PathBuf::from("sessions").join(name),
        thread: thread.into(),
        before: first_line(&p).unwrap(),
        after: meta(thread, provider),
        size: m.len(),
        modified_ns: modified_ns(&m).unwrap(),
        repair: false,
    }
}
fn plan(fx: &Fx, second: bool, shifts: bool) -> Plan {
    let mut files = vec![edit(fx, "rollout-aaa.jsonl", "aaa", "openai")];
    if second {
        files.push(edit(fx, "rollout-ccc.jsonl", "ccc", "openai"));
    }
    let mut shift = BTreeMap::new();
    if shifts {
        shift.insert(
            "bbb".to_owned(),
            files[0].after.len() as i64 - files[0].before.len() as i64,
        );
    }
    Plan {
        files,
        rows: vec![RowEdit {
            id: "aaa".into(),
            before: [Some("custom".into()), None, None],
            after: [
                Some("openai".into()),
                Some("user-active".into()),
                Some("acct-active".into()),
            ],
        }],
        shifts: shift,
        ..Plan::default()
    }
}
fn run(fx: &Fx, p: &Plan, check: &dyn Fn() -> Result<()>) -> Result<()> {
    apply_with(
        fx.store(),
        &target(),
        p,
        None,
        check,
        &|_, _| {},
        |_, _, _, _, _| Ok::<Plan, anyhow::Error>(p.clone()),
    )
}
fn run_ok(fx: &Fx, p: &Plan) -> Result<()> {
    run(fx, p, &|| -> Result<()> { Ok(()) })
}
fn row(fx: &Fx) -> [Option<String>; 3] {
    read_row(&open_db(&fx.ctx().sqlite, false, false).unwrap(), "aaa")
        .unwrap()
        .unwrap()
}
fn turn(fx: &Fx) -> ([Option<i64>; 2], [Option<i64>; 2]) {
    let c = open_db(&fx.ctx().sqlite, false, true).unwrap();
    let t: (Option<i64>, Option<i64>) = c.query_row("SELECT rollout_byte_offset, rollout_end_byte_offset FROM thread_turns WHERE thread_id='bbb'", [], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))).unwrap();
    let p: (Option<i64>, Option<i64>) = c.query_row("SELECT next_rollout_byte_offset, items_revision_byte_offset FROM thread_history_projection_state WHERE thread_id='bbb'", [], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))).unwrap();
    ([t.0, t.1], [p.0, p.1])
}
fn mark_pending(fx: &Fx, m: &mut Manifest) {
    m.phase = Phase::Pending;
    m.completed = None;
    save_manifest(&fx.ctx(), m).unwrap();
}

#[test]
fn app_backups_are_independent_and_restore_across_storage_locations() -> Result<()> {
    let fx = Fx::new();
    // 测试程序与系统临时目录分盘时，这里覆盖真正的跨卷写入和恢复。
    let exe = std::env::current_exe()?;
    let app = tempfile::tempdir_in(exe.parent().unwrap())?;
    let store = Store::new(&fx.paths, app.path());
    let ctx = store.context()?;
    assert!(!ctx.root.exists());
    assert!(inspect(store, 0)?.entries.is_empty());
    assert!(!app.path().join("backups").exists());
    let live = fx.file("rollout-aaa.jsonl");
    let original = fs::read(&live)?;
    let old_inode = fx.paths.home.join("before");
    fs::hard_link(&live, &old_inode)?;
    let p = plan(&fx, true, true);
    apply_with(
        store,
        &target(),
        &p,
        None,
        &|| Ok(()),
        &|_, _| {},
        |_, _, _, _, _| Ok(p.clone()),
    )?;
    fs::write(old_inode, b"changed after commit")?;
    let (id, m) = scan(&ctx)?.manifests.remove(0);
    assert_eq!(backup_path(store, &id)?, ctx.root.join(&id));
    assert_eq!(ctx.root.file_name().unwrap().len(), 24);
    assert!(ctx
        .root
        .starts_with(fs::canonicalize(app.path())?.join("backups")));
    verify_backups(&ctx, &id, &m)?;
    assert_eq!(
        fs::read(backup_file(&ctx, &id, "sessions/rollout-aaa.jsonl")?)?,
        original
    );
    assert!(!fx.paths.home.join("provider-sync-backups").exists());
    assert!(fx.inspect(0)?.entries.is_empty());
    let mut pending = m;
    pending.phase = Phase::Pending;
    pending.completed = None;
    save_manifest(&ctx, &pending)?;
    fs::write(
        fx.file("rollout-ccc.jsonl"),
        fs::read(backup_file(&ctx, &id, "sessions/rollout-ccc.jsonl")?)?,
    )?;
    let info = inspect(store, 0)?;
    assert_eq!(info.recovery, "mixed");
    recover(store, &info.token)?;
    assert_eq!(fs::read(live)?, original);
    Ok(())
}

#[test]
fn v1_backup_is_read_without_mutation_and_needs_new_recovery_authority() -> Result<()> {
    let fx = Fx::new();
    let ctx = fx.ctx();
    run_ok(&fx, &plan(&fx, false, false))?;
    let (id, mut m) = scan(&ctx)?.manifests.remove(0);
    assert_eq!(m.format, "suisei/2");
    m.format = "codex-provider-sync/1".into();
    let file = ctx.root.join(&id).join("manifest.json");
    let v1 = serde_json::to_vec(&m)?;
    fs::write(&file, &v1)?;
    assert_eq!(fx.inspect(0)?.entries[0].id, id);
    assert_eq!(fs::read(&file)?, v1);
    mark_pending(&fx, &mut m);
    let auth = fx.inspect(0)?.token;
    let legacy = hex(&Sha256::digest(format!(
        "codex-provider-sync/recovery-auth/v1\0{id}\0{}\0after\0mark_completed",
        m.token
    )));
    assert_ne!(legacy, auth);
    assert!(recover(fx.store(), &legacy).is_err());
    let mut changed = m.clone();
    changed.created -= 1;
    save_manifest(&ctx, &changed)?;
    assert!(recover(fx.store(), &auth).is_err());
    assert_eq!(load_manifest(&ctx, &id)?, changed);
    let auth = fx.inspect(0)?.token;
    recover(fx.store(), &auth)?;
    let completed = load_manifest(&ctx, &id)?;
    assert_eq!(completed.format, FORMAT);
    assert_eq!(completed.phase, Phase::Completed);
    assert!(recover(fx.store(), &auth).is_err());
    verify_backups(&ctx, &id, &completed)?;
    Ok(())
}

#[test]
fn unknown_format_blocks_recovery_and_cleanup() -> Result<()> {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let p = plan(&fx, false, false);
    run_ok(&fx, &p)?;
    let (id, mut m) = scan(&ctx)?.manifests.remove(0);
    m.format = "suisei/3".into();
    let file = ctx.root.join(&id).join("manifest.json");
    let bytes = serde_json::to_vec(&m)?;
    fs::write(&file, &bytes)?;
    assert!(fx.inspect(0)?.token.is_empty());
    assert!(run_ok(&fx, &p).is_err());
    assert!(cleanup(fx.store(), 1).is_err());
    assert_eq!(fs::read(&file)?, bytes);
    Ok(())
}

#[test]
fn legacy_pending_backup_blocks_sync_until_moved_and_is_still_recoverable() -> Result<()> {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let p = plan(&fx, true, true);
    run_ok(&fx, &p)?;
    let (_, mut manifest) = scan(&ctx)?.manifests.remove(0);
    mark_pending(&fx, &mut manifest);
    let old = fx.paths.home.join("provider-sync-backups");
    fs::rename(&ctx.root, &old)?;
    assert_eq!(
        fx.inspect(0).unwrap_err().to_string(),
        "backup_migration_required"
    );
    assert_eq!(
        run_ok(&fx, &p).unwrap_err().to_string(),
        "backup_migration_required"
    );
    assert!(cleanup(fx.store(), 1).is_err());
    assert!(!ctx.root.exists());
    fs::rename(old, &ctx.root)?;
    let info = fx.inspect(0)?;
    assert!(!info.token.is_empty());
    recover(fx.store(), &info.token)?;
    assert_eq!(fx.inspect(0)?.recovery, "none");
    Ok(())
}

#[test]
fn apply_backups_then_noop_honours_busy_plan_and_space_info() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let empty = fx.inspect(30).unwrap();
    assert_eq!(
        (
            empty.recovery.as_str(),
            empty.token.as_str(),
            empty.bytes,
            empty.expired
        ),
        ("none", "", 0, 0)
    );
    assert!(empty.free > 0);
    let p = plan(&fx, true, true);
    let orig_aaa = fs::read(fx.file("rollout-aaa.jsonl")).unwrap();
    let orig_sha = file_sha(&fx.file("rollout-aaa.jsonl")).unwrap();
    let delta = p.shifts["bbb"];
    run_ok(&fx, &p).unwrap();
    assert_eq!(
        fs::read(fx.file("rollout-aaa.jsonl")).unwrap(),
        [p.files[0].after.as_slice(), BODY].concat()
    );
    assert_eq!(row(&fx), p.rows[0].after);
    assert_eq!(row(&fx).len(), 3);
    let z = open_db(&ctx.sqlite, false, false).unwrap();
    let untouched: String = z
        .query_row("SELECT title FROM threads WHERE id='zzz'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(untouched, "untouched");
    let (turns, proj) = turn(&fx);
    assert_eq!(turns, [Some(150 + delta), None]);
    assert_eq!(proj, [Some(180 + delta), Some(0)]);
    let backups = scan(&ctx).unwrap();
    assert_eq!(backups.manifests.len(), 1);
    let (id, m) = &backups.manifests[0];
    assert_eq!(
        (m.phase, m.files.len(), m.rows.len(), m.offsets.len()),
        (Phase::Completed, 2, 1, 2)
    );
    let backup = backup_file(&ctx, id, "sessions/rollout-aaa.jsonl").unwrap();
    assert_eq!(fs::read(&backup).unwrap(), orig_aaa);
    assert_eq!(file_sha(&backup).unwrap(), orig_sha);
    let info = fx.inspect(30).unwrap();
    assert_eq!(
        (info.recovery.as_str(), info.token.as_str(), info.expired),
        ("none", "", 0)
    );
    assert!(info.bytes >= orig_aaa.len() as u64);
    assert!(file_sha(&fx.file("rollout-aaa.jsonl")).unwrap() != orig_sha);
    // 空计划不触发回调，不生成备份目录，返回成功。
    let calls = AtomicUsize::new(0);
    let check = || -> Result<()> {
        calls.fetch_add(1, Ordering::SeqCst);
        panic!("no check");
    };
    apply(fx.store(), &target(), &Plan::default(), None, &check).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(scan(&ctx).unwrap().manifests.len(), 1);
    // 锁内重新 build 与计划不一致时放弃过期计划，不生成备份清单或写入目标。
    let fx2 = Fx::new();
    let before = fs::read(fx2.file("rollout-aaa.jsonl")).unwrap();
    let p2 = plan(&fx2, false, false);
    let err = apply_with(
        fx2.store(),
        &target(),
        &p2,
        None,
        &|| -> Result<()> { Ok(()) },
        &|_, _| {},
        |_, _, _, _, _| Ok::<Plan, anyhow::Error>(Plan::default()),
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "plan_stale");
    assert_eq!(fs::read(fx2.file("rollout-aaa.jsonl")).unwrap(), before);
    assert!(scan(&fx2.ctx()).unwrap().manifests.is_empty());
}

#[test]
fn writer_starting_during_backup_leaves_no_partial_copy_or_changes() -> Result<()> {
    let fx = Fx::new();
    let p = plan(&fx, true, true);
    let file = fx.file("rollout-aaa.jsonl");
    let before = fs::read(&file)?;
    let lock = File::create(fx.paths.home.join("thread-writer-locks/aaa.lock"))?;
    let err = apply_with(
        fx.store(),
        &target(),
        &p,
        None,
        &|| Ok(()),
        &|_, _| {},
        |_, _, _, busy, _| {
            assert!(busy.is_empty());
            lock.try_lock()?;
            Ok(p.clone())
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "plan_stale");
    assert_eq!(fs::read(file)?, before);
    assert_eq!(row(&fx)[0].as_deref(), Some("custom"));
    assert_eq!(fs::read_dir(fx.ctx().root)?.count(), 0);
    Ok(())
}

#[test]
fn unrelated_writer_releasing_during_commit_does_not_force_recovery() {
    let fx = Fx::new();
    let held = fs::File::create(fx.paths.home.join("thread-writer-locks/zzz.lock")).unwrap();
    held.try_lock().unwrap();
    let calls = AtomicUsize::new(0);
    let check = || -> Result<()> {
        if calls.fetch_add(1, Ordering::SeqCst) == 2 {
            assert!(planner::busy(&fx.paths)?.contains("zzz"));
            held.unlock()?;
        }
        Ok(())
    };
    run(&fx, &plan(&fx, false, false), &check).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(fx.inspect(0).unwrap().completed_count, 1);
}

#[test]
fn failed_precommit_check_rolls_back_files_changes_and_keeps_original_backup() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let orig: Vec<Vec<u8>> = ["rollout-aaa.jsonl", "rollout-ccc.jsonl"]
        .iter()
        .map(|n| fs::read(fx.file(n)).unwrap())
        .collect();
    let p = plan(&fx, true, true);
    let calls = AtomicUsize::new(0);
    let check = || -> Result<()> {
        let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
        ensure!(n < 3, "target_changed");
        Ok(())
    };
    assert!(run(&fx, &p, &check)
        .unwrap_err()
        .to_string()
        .contains("target_changed"));
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), orig[0]);
    assert_eq!(fs::read(fx.file("rollout-ccc.jsonl")).unwrap(), orig[1]);
    assert_eq!(row(&fx), [Some("custom".into()), None, None]);
    assert_eq!(turn(&fx), ([Some(150), None], [Some(180), Some(0)]));
    let backups = scan(&ctx).unwrap();
    assert_eq!(backups.manifests.len(), 1);
    assert!(matches!(
        backups.manifests[0].1.phase,
        Phase::RolledBack | Phase::NotApplied
    ));
    assert!(backups.manifests[0].1.completed.is_some());
    assert_eq!(fx.inspect(30).unwrap().recovery, "none");
    let backup = backup_file(&ctx, &backups.manifests[0].0, "sessions/rollout-aaa.jsonl").unwrap();
    assert_eq!(fs::read(&backup).unwrap(), orig[0]);
    // 回退后的文件是重新写出的普通文件，重新计划可以再次成功。
    run_ok(&fx, &plan(&fx, true, true)).unwrap();
    assert_eq!(row(&fx)[0].as_deref(), Some("openai"));
}

#[test]
fn mixed_recovery_only_reverts_exact_after_values_and_can_be_repeated() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let orig_aaa = fs::read(fx.file("rollout-aaa.jsonl")).unwrap();
    let orig_ccc = fs::read(fx.file("rollout-ccc.jsonl")).unwrap();
    let p = plan(&fx, true, true);
    run_ok(&fx, &p).unwrap();
    let mut found = scan(&ctx).unwrap().manifests;
    let (id, mut m) = found.remove(0);
    mark_pending(&fx, &mut m);
    // 首次文件已替换，状态行和另一索引已改，其余仍在前值。
    fs::write(fx.file("rollout-aaa.jsonl"), &orig_aaa).unwrap();
    let raw = Connection::open(fx.paths.sqlite.join("state_5.sqlite")).unwrap();
    raw.execute("UPDATE threads SET model_provider='custom', creator_user_id=NULL, creator_account_id=NULL WHERE id='aaa'", []).unwrap();
    drop(raw);
    let info = fx.inspect(30).unwrap();
    assert_eq!(info.recovery, "mixed");
    assert_eq!(info.token, recovery_auth_token(&m, "mixed").unwrap());
    assert_ne!(info.token, m.token);
    recover_with(fx.store(), &info.token, |_| {
        Ok::<BTreeSet<String>, anyhow::Error>(BTreeSet::new())
    })
    .unwrap();
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), orig_aaa);
    assert_eq!(fs::read(fx.file("rollout-ccc.jsonl")).unwrap(), orig_ccc);
    assert_eq!(row(&fx), [Some("custom".into()), None, None]);
    assert_eq!(turn(&fx), ([Some(150), None], [Some(180), Some(0)]));
    let z = open_db(&ctx.sqlite, false, false).unwrap();
    let untouched: String = z
        .query_row("SELECT title FROM threads WHERE id='zzz'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(untouched, "untouched");
    assert_eq!(load_manifest(&ctx, &id).unwrap().phase, Phase::RolledBack);
    let again = fx.inspect(30).unwrap();
    assert_eq!(
        (again.recovery.as_str(), again.token.as_str()),
        ("none", "")
    );
    assert!(recover_with(fx.store(), &info.token, |_| Ok::<
        BTreeSet<String>,
        anyhow::Error,
    >(BTreeSet::new()))
    .is_err());
    assert_eq!(fs::read(fx.file("rollout-ccc.jsonl")).unwrap(), orig_ccc);
}

#[test]
fn before_and_after_states_confirm_without_rewriting_targets() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let p = plan(&fx, false, false);
    run_ok(&fx, &p).unwrap();
    let mut found = scan(&ctx).unwrap().manifests;
    let (id, mut m) = found.remove(0);
    mark_pending(&fx, &mut m);
    let after_bytes = fs::read(fx.file("rollout-aaa.jsonl")).unwrap();
    let info = fx.inspect(30).unwrap();
    assert_eq!(
        (
            info.recovery.as_str(),
            info.token == recovery_auth_token(&m, "after").unwrap()
        ),
        ("after", true)
    );
    assert_ne!(info.token, m.token);
    recover_with(fx.store(), &info.token, |_| {
        Ok::<BTreeSet<String>, anyhow::Error>(BTreeSet::new())
    })
    .unwrap();
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), after_bytes);
    assert_eq!(row(&fx), p.rows[0].after);
    let mut done = load_manifest(&ctx, &id).unwrap();
    assert_eq!(done.phase, Phase::Completed);
    assert!(done.completed.is_some());
    assert_eq!(fx.inspect(30).unwrap().recovery, "none");
    // 再次模拟中断，但全部仍在后值，走 only-read 分类；随后把对象回退为前值模拟未生效中断。
    assert!(rollback_pending_locked(&ctx, &done, None).unwrap());
    mark_pending(&fx, &mut done);
    let info = fx.inspect(30).unwrap();
    assert_eq!(info.recovery, "before");
    assert_ne!(info.token, "");
    recover_with(fx.store(), &info.token, |_| {
        Ok::<BTreeSet<String>, anyhow::Error>(BTreeSet::new())
    })
    .unwrap();
    assert_eq!(row(&fx), p.rows[0].before);
    let never = load_manifest(&ctx, &id).unwrap();
    assert_eq!(never.phase, Phase::NotApplied);
    assert!(never.completed.is_some());
    assert_eq!(fx.inspect(30).unwrap().recovery, "none");
}

#[test]
fn new_messages_or_corrupt_backups_make_recovery_read_only() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    run_ok(&fx, &plan(&fx, false, false)).unwrap();
    let mut found = scan(&ctx).unwrap().manifests;
    let (id, mut m) = found.remove(0);
    mark_pending(&fx, &mut m);
    let mut appended = fs::read(fx.file("rollout-aaa.jsonl")).unwrap();
    appended.extend_from_slice(b"{\"type\":\"message\",\"text\":\"new\"}\n");
    fs::write(fx.file("rollout-aaa.jsonl"), &appended).unwrap();
    let info = fx.inspect(30).unwrap();
    assert_eq!(
        (info.recovery.as_str(), info.token.as_str()),
        ("conflict", "")
    );
    assert!(recover_with(fx.store(), &m.token, |_| Ok::<
        BTreeSet<String>,
        anyhow::Error,
    >(BTreeSet::new()))
    .is_err());
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), appended);
    assert_eq!(load_manifest(&ctx, &id).unwrap().phase, Phase::Pending);
    // 另一个独立目录：备份损坏也是冲突，不能以旧令牌结束中断。
    let fx2 = Fx::new();
    let ctx2 = fx2.ctx();
    run_ok(&fx2, &plan(&fx2, false, false)).unwrap();
    let mut found2 = scan(&ctx2).unwrap().manifests;
    let (id2, mut m2) = found2.remove(0);
    mark_pending(&fx2, &mut m2);
    let backup = backup_file(&ctx2, &id2, "sessions/rollout-aaa.jsonl").unwrap();
    let mut bytes = fs::read(&backup).unwrap();
    bytes.push(b'!');
    fs::write(&backup, bytes).unwrap();
    let target_bytes = fs::read(fx2.file("rollout-aaa.jsonl")).unwrap();
    let info = fx2.inspect(30).unwrap();
    assert_eq!(
        (info.recovery.as_str(), info.token.as_str()),
        ("conflict", "")
    );
    assert!(recover_with(fx2.store(), &m2.token, |_| Ok::<
        BTreeSet<String>,
        anyhow::Error,
    >(BTreeSet::new()))
    .is_err());
    assert_eq!(
        fs::read(fx2.file("rollout-aaa.jsonl")).unwrap(),
        target_bytes
    );
    assert_eq!(load_manifest(&ctx2, &id2).unwrap().phase, Phase::Pending);
}

fn flip(fx: &Fx) -> Plan {
    let file = fx.file("rollout-aaa.jsonl");
    let before = first_line(&file).unwrap();
    let cur = row(fx);
    let provider = if cur[0].as_deref() == Some("custom") {
        "openai"
    } else {
        "custom"
    };
    let after = [
        Some(provider.to_owned()),
        if provider == "openai" {
            Some("user-active".into())
        } else {
            None
        },
        if provider == "openai" {
            Some("acct-active".into())
        } else {
            None
        },
    ];
    let md = fs::symlink_metadata(&file).unwrap();
    Plan {
        files: vec![FileEdit {
            relative: PathBuf::from("sessions").join("rollout-aaa.jsonl"),
            thread: "aaa".into(),
            before,
            after: meta("aaa", provider),
            size: md.len(),
            modified_ns: modified_ns(&md).unwrap(),
            repair: false,
        }],
        rows: vec![RowEdit {
            id: "aaa".into(),
            before: cur,
            after,
        }],
        ..Plan::default()
    }
}

#[test]
fn cleanup_keeps_newest_success_and_skips_expired_pending_corrupt_and_unknown() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let mut ids = Vec::new();
    for _ in 0..5 {
        let known: BTreeSet<String> = scan(&ctx)
            .unwrap()
            .manifests
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        run_ok(&fx, &flip(&fx)).unwrap();
        let new = scan(&ctx)
            .unwrap()
            .manifests
            .into_iter()
            .find(|(id, _)| !known.contains(id))
            .unwrap()
            .0;
        ids.push(new);
    }
    let now = now_ns();
    let ages = [120, 90, 60, 40, 110];
    for (i, id) in ids.iter().enumerate() {
        let mut m = load_manifest(&ctx, id).unwrap();
        let t = now - ages[i] * DAY;
        m.created = t - 1;
        m.completed = Some(t);
        save_manifest(&ctx, &m).unwrap();
    }
    // 最新成功是第 4 个；第 5 个备份已损坏但仍过期，应跳过；待恢复与无效清单不得清理。
    let corrupt = backup_file(&ctx, &ids[4], "sessions/rollout-aaa.jsonl").unwrap();
    fs::write(&corrupt, b"broken").unwrap();
    let mut pending = load_manifest(&ctx, &ids[3]).unwrap();
    let pending_id = new_id();
    let _ = prepare_app_dir(&ctx, &pending_id).unwrap().keep();
    let src = backup_file(&ctx, &ids[3], "sessions/rollout-aaa.jsonl").unwrap();
    let dst = ctx
        .root
        .join(&pending_id)
        .join(relative_path(&pending.files[0].relative).unwrap());
    fs::create_dir_all(dst.parent().unwrap()).unwrap();
    fs::copy(src, dst).unwrap();
    pending.id = pending_id.clone();
    pending.token = new_id();
    pending.phase = Phase::Pending;
    pending.completed = None;
    pending.created = now - 50 * DAY;
    save_manifest(&ctx, &pending).unwrap();
    let bad = ctx.root.join("f".repeat(32));
    fs::create_dir(&bad).unwrap();
    fs::write(bad.join("manifest.json"), b"not json").unwrap();
    let unknown = ctx.root.join("mystery");
    fs::create_dir(&unknown).unwrap();
    fs::write(unknown.join("sentinel"), b"leave me").unwrap();
    let info = fx.inspect(30).unwrap();
    assert_eq!(info.expired, 3);
    assert_eq!(info.recovery, "conflict");
    assert_eq!(info.token, "");
    // 边界：恰好到期限仍保留，晚一纳秒才过期；0 天表示清理关闭。
    let t = 100 * DAY;
    assert!(!is_expired(t, 30, t + 30 * DAY));
    assert!(is_expired(t, 30, t + 30 * DAY + 1));
    assert!(!is_expired(t, 0, t + 999 * DAY));
    cleanup(fx.store(), 0).unwrap();
    assert!(ctx.root.join(&ids[0]).exists());
    assert!(cleanup(fx.store(), 30).is_err());
    for id in &ids {
        assert!(ctx.root.join(id).exists());
    }
    assert!(ctx.root.join(&pending_id).exists());
    assert!(bad.exists());
    fs::rename(&bad, ctx.root.join("unknown-corrupt")).unwrap();
    fs::rename(ctx.root.join(&pending_id), ctx.root.join("unknown-pending")).unwrap();
    assert!(cleanup_checked(fx.store(), 30, 0, Some(&[])).is_err());
    cleanup_checked(fx.store(), 30, 0, Some(&info.expired_ids)).unwrap();
    for id in &ids[..3] {
        assert!(!ctx.root.join(id).exists());
    }
    assert!(ctx.root.join(&ids[3]).exists());
    assert!(ctx.root.join(&ids[4]).exists());
    assert!(ctx.root.join("unknown-pending").exists());
    assert!(ctx.root.join("unknown-corrupt").exists());
    assert_eq!(
        fs::read(unknown.join("sentinel")).unwrap().as_slice(),
        b"leave me".as_slice()
    );
    // 剩余唯一完成备份受保护，即使再次清理也不会删除。
    cleanup(fx.store(), 1).unwrap();
    assert!(ctx.root.join(&ids[3]).exists());
    assert_eq!(fx.inspect(30).unwrap().expired, 0);
}

#[test]
fn safety_rejects_escaped_paths_and_never_creates_missing_main_database() {
    assert!(relative_path("../outside/rollout-aaa.jsonl").is_err());
    assert!(relative_path("sessions/../rollout-aaa.jsonl").is_err());
    assert!(relative_path("sessions/rollout-aaa.txt").is_err());
    assert!(relative_path("sessions/sub/rollout-aaa.jsonl").is_ok());
    let fx = Fx::new();
    let ctx = fx.ctx();
    // 主库不存在时不创建；apply 在打开只读/读写真实路径之前即失败。
    fs::remove_file(fx.paths.sqlite.join("state_5.sqlite")).unwrap();
    let p = Plan {
        rows: vec![RowEdit {
            id: "aaa".into(),
            before: [Some("custom".into()), None, None],
            after: [Some("openai".into()), None, None],
        }],
        ..Plan::default()
    };
    let err = apply_with(
        fx.store(),
        &target(),
        &p,
        None,
        &|| -> Result<()> { Ok(()) },
        &|_, _| {},
        |_, _, _, _, _| Ok::<Plan, anyhow::Error>(p.clone()),
    )
    .unwrap_err();
    assert!(err.to_string().contains("index_unavailable"));
    assert!(!fx.paths.sqlite.join("state_5.sqlite").exists());
    assert!(scan(&ctx).unwrap().manifests.is_empty());
    // 备份根为文件（重定向/异常）时，inspect 与 cleanup 均拒绝且不删除它。
    let fx2 = Fx::new();
    fs::write(fx2.store().app_dir.join("backups"), b"not a directory").unwrap();
    assert!(fx2.inspect(30).is_err());
    assert!(cleanup(fx2.store(), 30).is_err());
    assert_eq!(
        fs::read(fx2.store().app_dir.join("backups"))
            .unwrap()
            .as_slice(),
        b"not a directory".as_slice()
    );
}

#[test]
fn compressed_first_line_reads_across_frames_without_size_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("rollout-frame.jsonl.zst");
    let data = [
        b"{\"type\":\"session_meta\",".as_slice(),
        b"\"payload\":{}}\n",
        b"body\r\n",
    ]
    .concat();
    let mut z = zstd::stream::encode_all(&data[..9], 0).unwrap();
    z.extend(zstd::stream::encode_all(&data[9..], 0).unwrap());
    fs::write(&p, z).unwrap();
    assert_eq!(
        first_line(&p).unwrap().as_slice(),
        &data[..data.iter().position(|b| *b == b'\n').unwrap() + 1]
    );
}

#[test]
fn occupied_session_blocks_confirmation_without_writes() {
    fn occupied(_: &Paths) -> Result<BTreeSet<String>> {
        Ok(["aaa".to_owned()].into_iter().collect())
    }
    let fx = Fx::new();
    let ctx = fx.ctx();
    let p = plan(&fx, false, false);
    run_ok(&fx, &p).unwrap();
    let mut found = scan(&ctx).unwrap().manifests;
    let (id, mut m) = found.remove(0);
    mark_pending(&fx, &mut m);
    let info = inspect_with(fx.store(), 30, 0, occupied).unwrap();
    assert_eq!(
        (info.recovery.as_str(), info.token.as_str()),
        ("conflict", "")
    );
    let before = fs::read(fx.file("rollout-aaa.jsonl")).unwrap();
    assert!(recover_with(fx.store(), &m.token, occupied).is_err());
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), before);
    assert_eq!(row(&fx), p.rows[0].after);
    assert_eq!(load_manifest(&ctx, &id).unwrap().phase, Phase::Pending);
}

const APPEND: &[u8] = b"{\"type\":\"message\",\"text\":\"appended after hard stop\"}\n";

fn no_busy(_: &Paths) -> Result<BTreeSet<String>> {
    Ok(BTreeSet::new())
}

/// 仅强退场景使用 WAL：未提交事务被进程强退留下后，只读检查能读取已提交的一致视图。
fn enable_wal(fx: &Fx) {
    for name in ["state_5.sqlite", "thread_history_1.sqlite"] {
        let c = Connection::open(fx.paths.sqlite.join(name)).unwrap();
        let mode: String = c
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
}

/// 以 current_exe 的 --exact 运行 crash_child；子进程只在指定断点以特定码退出。
fn hard_stop(fx: &Fx, point: u8) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "storage::tests::crash_child", "--nocapture"])
        .env("SUISEI_CRASH_AT", point.to_string())
        .env("SUISEI_CRASH_HOME", &fx.paths.home)
        .env("SUISEI_CRASH_SQLITE", &fx.paths.sqlite)
        .env("SUISEI_CRASH_CC", &fx.paths.cc)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(test_crash::CODE),
        "强退断点 {point} 未生效：{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 常规套件直接返回；仅由 hard_stop 带环境变量启动时在父进程的临时目录里执行 run。
#[test]
fn crash_child() {
    let Ok(point) = std::env::var("SUISEI_CRASH_AT") else {
        return;
    };
    let var = |name: &str| PathBuf::from(std::env::var(name).unwrap());
    let fx = Fx::open(Paths {
        home: var("SUISEI_CRASH_HOME"),
        sqlite: var("SUISEI_CRASH_SQLITE"),
        cc: var("SUISEI_CRASH_CC"),
    });
    let p = plan(&fx, true, true);
    test_crash::at(point.parse().unwrap());
    let _ = run_ok(&fx, &p);
    std::process::exit(1);
}

#[test]
fn hard_stop_at_each_commit_boundary_is_detectable_and_recoverable() {
    use test_crash::{AFTER_COMMIT, ALL_REPLACED, BEFORE_COMMIT, BEFORE_MARKED, FIRST_REPLACED};
    for (point, recovery, committed) in [
        (FIRST_REPLACED, "mixed", false),
        (ALL_REPLACED, "mixed", false),
        (BEFORE_COMMIT, "mixed", false),
        (AFTER_COMMIT, "after", true),
        (BEFORE_MARKED, "after", true),
    ] {
        let fx = Fx::new();
        enable_wal(&fx);
        let p = plan(&fx, true, true);
        assert_eq!(p.files.len(), 2);
        let names = ["rollout-aaa.jsonl", "rollout-ccc.jsonl"];
        let before: Vec<Vec<u8>> = names
            .iter()
            .map(|n| fs::read(fx.file(n)).unwrap())
            .collect();
        let after: Vec<Vec<u8>> = p
            .files
            .iter()
            .map(|f| [f.after.as_slice(), BODY].concat())
            .collect();
        assert_eq!(
            before[0].as_slice(),
            [p.files[0].before.as_slice(), BODY].concat().as_slice()
        );
        assert_eq!(
            before[1].as_slice(),
            [p.files[1].before.as_slice(), BODY].concat().as_slice()
        );
        let delta = p.shifts["bbb"];
        let before_turn: ([Option<i64>; 2], [Option<i64>; 2]) =
            ([Some(150), None], [Some(180), Some(0)]);
        let after_turn: ([Option<i64>; 2], [Option<i64>; 2]) =
            ([Some(150 + delta), None], [Some(180 + delta), Some(0)]);

        hard_stop(&fx, point);
        let info = fx.inspect(30).unwrap();
        assert_eq!(info.recovery, recovery, "断点 {point} 重启检查");
        assert!(!info.token.is_empty(), "断点 {point} 应需确认");
        let scanned = scan(&fx.ctx()).unwrap();
        assert_eq!(scanned.manifests.len(), 1);
        let (id, pending) = &scanned.manifests[0];
        assert_eq!(
            pending.phase,
            Phase::Pending,
            "断点 {point} 必须保留中断标记"
        );
        assert_eq!(
            info.token,
            recovery_auth_token(pending, recovery).unwrap(),
            "断点 {point} 确认令牌"
        );
        assert_ne!(info.token, pending.token, "断点 {point} 不直接复用清单令牌");
        // 按 PLAN：首次替换后只有一个文件为后值；其余断点文件全部为后值。数据库仅在提交后为后值。
        let second_at_stop = if point == FIRST_REPLACED {
            &before[1]
        } else {
            &after[1]
        };
        assert_eq!(
            &fs::read(fx.file(names[0])).unwrap(),
            &after[0],
            "断点 {point} 首文件"
        );
        assert_eq!(
            &fs::read(fx.file(names[1])).unwrap(),
            second_at_stop,
            "断点 {point} 次文件"
        );
        let expected_row = if committed {
            &p.rows[0].after
        } else {
            &p.rows[0].before
        };
        let expected_turn = if committed { after_turn } else { before_turn };
        assert_eq!(&row(&fx), expected_row, "断点 {point} 状态行");
        assert_eq!(turn(&fx), expected_turn, "断点 {point} 历史偏移");

        recover_with(fx.store(), &info.token, no_busy).unwrap();
        let want_files = if committed { &after } else { &before };
        for (i, name) in names.iter().enumerate() {
            assert_eq!(
                &fs::read(fx.file(name)).unwrap(),
                &want_files[i],
                "断点 {point} 恢复后文件 {i}"
            );
        }
        assert_eq!(&row(&fx), expected_row, "断点 {point} 恢复后状态行");
        assert_eq!(turn(&fx), expected_turn, "断点 {point} 恢复后历史偏移");
        let done = scan(&fx.ctx()).unwrap();
        assert_eq!(
            (done.manifests.len(), done.manifests[0].0.as_str()),
            (1, id.as_str())
        );
        assert_eq!(
            done.manifests[0].1.phase,
            if committed {
                Phase::Completed
            } else {
                Phase::RolledBack
            }
        );
        assert_eq!(
            fx.inspect(30).unwrap().recovery,
            "none",
            "断点 {point} 恢复后无中断"
        );
        // 恢复后不重复覆盖：完成令牌不能复用，新追加的消息也不得被旧令牌回退。
        assert!(
            recover_with(fx.store(), &info.token, no_busy).is_err(),
            "断点 {point} 不可重复恢复"
        );
        let mut reopened = fs::read(fx.file(names[0])).unwrap();
        reopened.extend_from_slice(APPEND);
        fs::write(fx.file(names[0]), &reopened).unwrap();
        assert!(
            recover_with(fx.store(), &info.token, no_busy).is_err(),
            "断点 {point} 旧令牌覆盖新消息"
        );
        assert_eq!(
            fs::read(fx.file(names[0])).unwrap(),
            reopened,
            "断点 {point} 恢复后消息保留"
        );

        // 同断点再次强退，在中断状态追加消息：只能只读冲突，不能回退任何对象。
        let fx2 = Fx::new();
        enable_wal(&fx2);
        let p2 = plan(&fx2, true, true);
        hard_stop(&fx2, point);
        let interrupted = fx2.inspect(30).unwrap();
        assert_eq!(
            (interrupted.recovery.as_str(), interrupted.token.is_empty()),
            (recovery, false),
            "断点 {point} 追加场景基线"
        );
        let mut grown = fs::read(fx2.file(names[0])).unwrap();
        grown.extend_from_slice(APPEND);
        fs::write(fx2.file(names[0]), &grown).unwrap();
        let untouched = fs::read(fx2.file(names[1])).unwrap();
        let blocked = fx2.inspect(30).unwrap();
        assert_eq!(
            (blocked.recovery.as_str(), blocked.token.as_str()),
            ("conflict", ""),
            "断点 {point} 追加后只读"
        );
        assert!(
            recover_with(fx2.store(), &interrupted.token, no_busy).is_err(),
            "断点 {point} 追加后拒绝回退"
        );
        assert_eq!(
            fs::read(fx2.file(names[0])).unwrap(),
            grown,
            "断点 {point} 追加内容保留"
        );
        assert_eq!(
            fs::read(fx2.file(names[1])).unwrap(),
            untouched,
            "断点 {point} 未追加对象不变"
        );
        let want_row2 = if committed {
            &p2.rows[0].after
        } else {
            &p2.rows[0].before
        };
        assert_eq!(&row(&fx2), want_row2, "断点 {point} 冲突不修改状态行");
        assert_eq!(turn(&fx2), expected_turn, "断点 {point} 冲突不修改历史偏移");
        let kept = scan(&fx2.ctx()).unwrap();
        assert_eq!(
            (kept.manifests.len(), kept.manifests[0].1.phase),
            (1, Phase::Pending),
            "断点 {point} 冲突保留标记"
        );
        assert_eq!(
            fx2.inspect(30).unwrap().recovery,
            "conflict",
            "断点 {point} 冲突保持只读"
        );
    }
}

#[test]
fn inspect_entries_expose_completed_metadata_and_skip_unfinished() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let empty = fx.inspect(0).unwrap();
    assert!(empty.entries.is_empty());
    assert_eq!(empty.completed_count, 0);

    run_ok(&fx, &plan(&fx, true, true)).unwrap();
    let mut scanned = scan(&ctx).unwrap().manifests;
    let (id, mut m) = scanned.remove(0);
    m.created = 1_700_000_000_000_000_000;
    m.completed = Some(1_700_000_000_123_456_789);
    save_manifest(&ctx, &m).unwrap();
    let expected_bytes: u64 = [
        backup_file(&ctx, &id, "sessions/rollout-aaa.jsonl").unwrap(),
        backup_file(&ctx, &id, "sessions/rollout-ccc.jsonl").unwrap(),
        ctx.root.join(&id).join("manifest.json"),
    ]
    .iter()
    .map(|p| fs::symlink_metadata(p).unwrap().len())
    .sum();
    let info = fx.inspect(0).unwrap();
    assert_eq!(info.completed_count, 1);
    assert_eq!(
        info.entries,
        vec![BackupEntry {
            id: id.clone(),
            completed: 1_700_000_000_123,
            files: 2,
            rows: 3,
            bytes: expected_bytes,
        }]
    );
    assert_eq!(info.bytes, expected_bytes);
    let summary = serde_json::to_value(&info.entries[0]).unwrap();
    let mut keys: Vec<&str> = summary
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["bytes", "completed", "files", "id", "rows"]);

    // 未完成和已回退的清单即使带 completed 时间，也不能混入成功备份摘要。
    let mut pending = m.clone();
    pending.phase = Phase::Pending;
    pending.completed = None;
    save_manifest(&ctx, &pending).unwrap();
    let interrupted = fx.inspect(0).unwrap();
    assert_eq!(interrupted.completed_count, 0);
    assert!(interrupted.entries.is_empty());
    assert_eq!(interrupted.recovery, "after");

    for phase in [Phase::RolledBack, Phase::NotApplied] {
        let mut skipped = m.clone();
        skipped.phase = phase;
        save_manifest(&ctx, &skipped).unwrap();
        let info = fx.inspect(0).unwrap();
        assert_eq!(info.completed_count, 0);
        assert!(info.entries.is_empty());
    }
}

#[test]
fn inspect_entries_are_newest_first_capped_at_100_with_full_count() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    run_ok(&fx, &flip(&fx)).unwrap();
    let mut initial = scan(&ctx).unwrap().manifests;
    let template = initial.remove(0).1;
    let source = ctx.root.join(&template.id);
    // 复制一份已完成的小备份作为其余合法目录，避免为了上限反复执行写入。
    for _ in 0..100 {
        let id = new_id();
        let _ = prepare_app_dir(&ctx, &id).unwrap().keep();
        let dest = ctx.root.join(&id);
        for e in WalkDir::new(&source).min_depth(1) {
            let e = e.unwrap();
            let rel = e.path().strip_prefix(&source).unwrap();
            if e.file_type().is_dir() {
                fs::create_dir_all(dest.join(rel)).unwrap();
            } else {
                fs::create_dir_all(dest.join(rel).parent().unwrap()).unwrap();
                fs::copy(e.path(), dest.join(rel)).unwrap();
            }
        }
        let mut m = template.clone();
        m.id = id;
        m.token = new_id();
        save_manifest(&ctx, &m).unwrap();
    }
    let all = scan(&ctx).unwrap().manifests;
    assert_eq!(all.len(), 101);
    let base_ms = 1_700_000_000_000i64;
    for (i, (_, m)) in all.iter().enumerate() {
        let mut stamped = m.clone();
        // 101 是质数，37 与它互质；时间顺序刻意不同于清单 ID 顺序。
        let ms = base_ms + ((i * 37) % 101) as i64 * 1_000;
        stamped.created = ms * 1_000_000 - 1;
        stamped.completed = Some(ms * 1_000_000 + 999_999);
        save_manifest(&ctx, &stamped).unwrap();
    }
    let info = fx.inspect(0).unwrap();
    assert_eq!(info.completed_count, 101);
    assert_eq!(info.entries.len(), 100);
    let expected: Vec<i64> = (1..=100).rev().map(|n| base_ms + n * 1_000).collect();
    assert_eq!(
        info.entries.iter().map(|e| e.completed).collect::<Vec<_>>(),
        expected
    );
    assert!(info
        .entries
        .windows(2)
        .all(|w| w[0].completed > w[1].completed));
    assert!(info
        .entries
        .iter()
        .all(|e| e.files == 1 && e.rows == 1 && e.bytes > 0));
}

#[test]
fn repair_progress_waits_for_the_last_segment_and_leaves_completion_to_the_caller() {
    let fx = Fx::new();
    let mut plan = Plan::default();
    let selected = BTreeSet::from(["aaa".to_owned(), "ccc".to_owned()]);
    let hit = serde_json::json!({"type":"response_item","payload":{"type":"reasoning","id":"rs_gw_0",
        "summary":[{"type":"summary_text","text":"Thinking..."}]}});
    for (name, thread) in [("a", "aaa"), ("c", "ccc"), ("a2", "aaa")] {
        let name = format!("rollout-{name}.jsonl");
        let mut data = meta(thread, "custom");
        data.extend_from_slice(format!("{hit}\n").as_bytes());
        fs::write(fx.file(&name), data).unwrap();
        let mut file = edit(&fx, &name, thread, "custom");
        file.repair = true;
        plan.files.push(file);
    }
    let events = std::cell::RefCell::new(Vec::new());
    let still_pending = |part: &str| {
        fs::read_to_string(fx.file(&format!("rollout-{part}.jsonl")))
            .unwrap()
            .contains("rs_gw_0")
    };
    apply_with(
        fx.store(),
        &target(),
        &plan,
        Some(&selected),
        &|| Ok(()),
        &|done, total| {
            events
                .borrow_mut()
                .push((done, total, ["a", "c", "a2"].map(still_pending)))
        },
        |_, _, _, _, _| Ok(plan.clone()),
    )
    .unwrap();
    assert_eq!(events.into_inner(), [(1, 2, [false, false, true])]);
    assert!(!still_pending("a2"));
}

const NORMAL_FILES: [&str; 3] = [
    "rollout-aaa.jsonl",
    "rollout-ccc.jsonl",
    "rollout-aaa_part2.jsonl",
];

fn normal_fixture() -> Fx {
    let fx = Fx::new();
    let mut data = meta("aaa", "custom");
    data.extend_from_slice(BODY);
    fs::write(fx.file("rollout-aaa_part2.jsonl"), data).unwrap();
    fx
}

fn normal_progress(fx: &Fx, plan: &Plan) -> Vec<(usize, usize, [bool; 3])> {
    let originals: Vec<Vec<u8>> = NORMAL_FILES
        .iter()
        .map(|name| fs::read(fx.file(name)).unwrap())
        .collect();
    let events = std::cell::RefCell::new(Vec::new());
    let record = |processed: usize, total: usize| {
        let mut changed = [false; NORMAL_FILES.len()];
        for (slot, name) in NORMAL_FILES.iter().enumerate() {
            changed[slot] = fs::read(fx.file(name)).unwrap() != originals[slot];
        }
        events.borrow_mut().push((processed, total, changed));
    };
    apply_with(
        fx.store(),
        &target(),
        plan,
        None,
        &|| -> Result<()> { Ok(()) },
        &record,
        |_, _, _, _, _| Ok::<Plan, anyhow::Error>(plan.clone()),
    )
    .unwrap();
    events.into_inner()
}

#[test]
fn normal_progress_counts_row_only_sessions_after_each_verified_row() {
    let fx = normal_fixture();
    let plan = Plan {
        rows: vec![
            RowEdit {
                id: "aaa".into(),
                before: [Some("custom".into()), None, None],
                after: [Some("openai".into()), None, None],
            },
            RowEdit {
                id: "zzz".into(),
                before: [
                    Some("openai".into()),
                    Some("user-main".into()),
                    Some("acct-main".into()),
                ],
                after: [Some("custom".into()), None, None],
            },
        ],
        active_count: 1,
        archived_count: 1,
        ..Plan::default()
    };
    assert_eq!(
        normal_progress(&fx, &plan),
        vec![(1, 2, [false, false, false])]
    );
    assert_eq!(row(&fx)[0].as_deref(), Some("openai"));
}

#[test]
fn normal_progress_counts_completed_sessions_once_after_their_last_file() {
    let fx = normal_fixture();
    let plan = Plan {
        files: vec![
            edit(&fx, "rollout-aaa.jsonl", "aaa", "openai"),
            edit(&fx, "rollout-ccc.jsonl", "ccc", "openai"),
            edit(&fx, "rollout-aaa_part2.jsonl", "aaa", "openai"),
        ],
        rows: vec![
            RowEdit {
                id: "aaa".into(),
                before: [Some("custom".into()), None, None],
                after: [
                    Some("openai".into()),
                    Some("user-active".into()),
                    Some("acct-active".into()),
                ],
            },
            RowEdit {
                id: "zzz".into(),
                before: [
                    Some("openai".into()),
                    Some("user-main".into()),
                    Some("acct-main".into()),
                ],
                after: [Some("custom".into()), None, None],
            },
        ],
        // 4 个受影响会话中 1 个 deferred 不可写：aaa 行+两文件、ccc 仅文件、zzz 仅行，共 3 个。
        active_count: 3,
        archived_count: 1,
        deferred: vec!["blocked".into()],
        ..Plan::default()
    };
    assert_eq!(
        normal_progress(&fx, &plan),
        vec![(1, 3, [false, false, false]), (2, 3, [true, true, false]),]
    );
    assert_eq!(row(&fx)[0].as_deref(), Some("openai"));
}

fn add_backups(fx: &Fx, count: usize) -> Vec<String> {
    let ctx = fx.ctx();
    let mut ids = Vec::new();
    for _ in 0..count {
        let known: BTreeSet<String> = scan(&ctx)
            .unwrap()
            .manifests
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        run_ok(fx, &flip(fx)).unwrap();
        let id = scan(&ctx)
            .unwrap()
            .manifests
            .into_iter()
            .find(|(id, _)| !known.contains(id))
            .unwrap()
            .0;
        ids.push(id);
    }
    ids
}

fn stamp_backup(fx: &Fx, id: &str, completed: i64, created: i64) {
    let ctx = fx.ctx();
    let mut m = load_manifest(&ctx, id).unwrap();
    m.completed = Some(completed);
    m.created = created;
    save_manifest(&ctx, &m).unwrap();
}

#[test]
fn retention_limits_union_expiry_with_count_and_keep_newest() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let ids = add_backups(&fx, 5);
    let now = now_ns();
    let ages = [100, 40, 2, 1, 0];
    for (i, id) in ids.iter().enumerate() {
        let t = now - ages[i] * DAY;
        stamp_backup(&fx, id, t, t - 1);
    }
    // 完成时间从新到旧：ids[4](0天)、ids[3](1天)、ids[2](2天)、ids[1](40天)、ids[0](100天)。
    let expiry_only = inspect_limits(fx.store(), 30, 0).unwrap();
    assert_eq!(expiry_only.expired, 2);
    assert_eq!(
        expiry_only.expired_ids,
        vec![ids[1].clone(), ids[0].clone()]
    );
    let count_only = inspect_limits(fx.store(), 0, 2).unwrap();
    assert_eq!(count_only.completed_count, 5);
    assert_eq!(
        count_only.expired_ids,
        vec![ids[2].clone(), ids[1].clone(), ids[0].clone()]
    );
    // 数量上限为 4 时本只会清理 1 份，期限条件额外淘汰 ids[1]。
    let union = inspect_limits(fx.store(), 30, 4).unwrap();
    assert_eq!(union.expired, 2);
    assert_eq!(union.expired_ids, vec![ids[1].clone(), ids[0].clone()]);
    cleanup_checked(fx.store(), 30, 4, Some(&union.expired_ids)).unwrap();
    assert!(!ctx.root.join(&ids[0]).exists());
    assert!(!ctx.root.join(&ids[1]).exists());
    for id in &ids[2..] {
        assert!(ctx.root.join(id).exists());
    }
    assert_eq!(inspect_limits(fx.store(), 0, 0).unwrap().completed_count, 3);
    // days=0 时仅按数量上限清理，保留最新一份。
    let by_count = inspect_limits(fx.store(), 0, 1).unwrap();
    assert_eq!(by_count.expired_ids, vec![ids[3].clone(), ids[2].clone()]);
    cleanup_checked(fx.store(), 0, 1, Some(&by_count.expired_ids)).unwrap();
    assert!(ctx.root.join(&ids[4]).exists());
    assert!(!ctx.root.join(&ids[3]).exists());
    assert!(!ctx.root.join(&ids[2]).exists());
    // 两个条件各自的 0 都表示关闭；均为 0 时不做清理。
    cleanup_checked(fx.store(), 0, 0, None).unwrap();
    assert!(ctx.root.join(&ids[4]).exists());
}

#[test]
fn damaged_latest_backup_cannot_leave_the_user_without_a_usable_copy() {
    let fx = Fx::new();
    let ids = add_backups(&fx, 2);
    for (i, id) in ids.iter().enumerate() {
        let t = now_ns() - (100 - i as i64) * DAY;
        stamp_backup(&fx, id, t, t - 1);
    }
    let ctx = fx.ctx();
    let latest = backup_file(&ctx, &ids[1], "sessions/rollout-aaa.jsonl").unwrap();
    fs::write(latest, b"damaged").unwrap();
    assert_eq!(inspect_limits(fx.store(), 7, 1).unwrap().expired, 0);
    cleanup_checked(fx.store(), 7, 1, None).unwrap();
    assert!(remove_completed(fx.store(), &ids[0]).is_err());
    assert!(ids.iter().all(|id| ctx.root.join(id).is_dir()));
}

#[test]
fn protected_backup_can_be_older_than_a_damaged_newer_backup() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    add_backups(&fx, 2);
    let info = inspect_limits(fx.store(), 0, 0).unwrap();
    let damaged = &info.entries[0].id;
    let keep = &info.entries[1].id;
    fs::write(
        backup_file(&ctx, damaged, "sessions/rollout-aaa.jsonl").unwrap(),
        b"broken",
    )
    .unwrap();
    assert_eq!(
        remove_completed(fx.store(), keep).unwrap_err().to_string(),
        "backup_protected"
    );
    assert!(ctx.root.join(keep).exists());
}

#[test]
fn manual_backup_management_protects_latest_and_rejects_bad_targets() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let ids = add_backups(&fx, 3);
    let mut ordered = ids.clone();
    ordered.sort();
    let at = now_ns() - DAY;
    for (i, id) in ordered.iter().enumerate() {
        // 同一完成时间按 created 倒序排列，刻意与 ID 顺序区分开。
        stamp_backup(&fx, id, at, at - 100 * (i as i64 + 1));
    }
    let info = inspect_limits(fx.store(), 0, 0).unwrap();
    assert_eq!(
        info.entries
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ordered.iter().map(String::as_str).collect::<Vec<_>>()
    );
    let newest = &ordered[0];
    assert_eq!(
        backup_path(fx.store(), newest).unwrap(),
        ctx.root.join(newest)
    );
    assert!(backup_path(fx.store(), "../outside").is_err());
    assert!(backup_path(fx.store(), &"0".repeat(32)).is_err());

    assert_eq!(
        remove_completed(fx.store(), newest)
            .unwrap_err()
            .to_string(),
        "backup_protected"
    );
    assert!(ctx.root.join(newest).exists());
    assert!(remove_completed(fx.store(), &new_id()).is_err());
    assert!(remove_completed(fx.store(), "../outside").is_err());

    let middle = &ordered[1];
    let corrupt = backup_file(&ctx, middle, "sessions/rollout-aaa.jsonl").unwrap();
    fs::write(&corrupt, b"broken").unwrap();
    assert!(remove_completed(fx.store(), middle).is_err());
    assert!(ctx.root.join(middle).exists());

    let oldest = &ordered[2];
    remove_completed(fx.store(), oldest).unwrap();
    assert!(!ctx.root.join(oldest).exists());

    let mut pending = load_manifest(&ctx, newest).unwrap();
    mark_pending(&fx, &mut pending);
    assert!(backup_path(fx.store(), newest).is_err());
    assert_eq!(
        remove_completed(fx.store(), middle)
            .unwrap_err()
            .to_string(),
        "recovery_required"
    );
    assert!(ctx.root.join(middle).exists());
}

#[test]
fn recovery_rechecks_the_authorized_action_after_the_last_probe() -> Result<()> {
    for drift in ["after", "before", "manifest", "busy", "new_pending"] {
        let fx = Fx::new();
        let ctx = fx.ctx();
        let file = fx.file("rollout-aaa.jsonl");
        let before = fs::read(&file)?;
        let p = plan(&fx, false, false);
        run_ok(&fx, &p)?;
        let after = fs::read(&file)?;
        let (id, mut m) = scan(&ctx)?.manifests.remove(0);
        m.format = LEGACY_FORMAT.into();
        mark_pending(&fx, &mut m);
        fs::write(&file, &before)?;
        let preview = fx.inspect(0)?;
        assert_eq!(preview.recovery, "mixed");
        let probes = AtomicUsize::new(0);
        let result = recover_with(fx.store(), &preview.token, |_| {
            if probes.fetch_add(1, Ordering::SeqCst) == 1 {
                match drift {
                    "after" => fs::write(&file, &after)?,
                    "before" => revert_rows(&open_db(&ctx.sqlite, true, false)?, &m.rows)?,
                    "manifest" => {
                        let mut changed = m.clone();
                        changed.created -= 1;
                        save_manifest(&ctx, &changed)?;
                    }
                    "new_pending" => {
                        let mut another = m.clone();
                        another.id = new_id();
                        let _ = prepare_app_dir(&ctx, &another.id)?.keep();
                        save_manifest(&ctx, &another)?;
                    }
                    "busy" => return Ok(BTreeSet::from(["aaa".to_owned()])),
                    _ => unreachable!(),
                }
            }
            Ok(BTreeSet::new())
        });
        let err = result.unwrap_err().to_string();
        assert_eq!(probes.load(Ordering::SeqCst), 2);
        assert_eq!(
            err,
            match drift {
                "busy" => "sessions_busy",
                "new_pending" => "recovery_failed",
                _ => "recovery_changed",
            }
        );
        if drift == "manifest" {
            m.created -= 1;
        }
        assert_eq!(load_manifest(&ctx, &id)?, m);
        assert_eq!(
            fs::read(&file)?,
            if drift == "after" { after } else { before }
        );
        assert_eq!(
            row(&fx),
            if drift == "before" {
                p.rows[0].before.clone()
            } else {
                p.rows[0].after.clone()
            }
        );
    }
    Ok(())
}

#[test]
fn missing_manifest_or_unknown_fields_freeze_writes_until_repaired() -> Result<()> {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let p = plan(&fx, false, false);
    run_ok(&fx, &p)?;
    let (id, mut m) = scan(&ctx)?.manifests.remove(0);
    m.format = LEGACY_FORMAT.into();
    mark_pending(&fx, &mut m);
    let token = fx.inspect(0)?.token;
    let live = fs::read(fx.file("rollout-aaa.jsonl"))?;
    let path = ctx.root.join(&id).join("manifest.json");
    let bytes = fs::read(&path)?;
    fs::remove_file(&path)?;
    for field in ["absent", "root", "file", "row"] {
        if field != "absent" {
            let mut data = serde_json::to_value(&m)?;
            match field {
                "root" => data["unknown"] = true.into(),
                "file" => data["files"][0]["unknown"] = true.into(),
                _ => data["rows"][0]["unknown"] = true.into(),
            }
            fs::write(&path, serde_json::to_vec(&data)?)?;
        }
        let original = fs::read(&path).ok();
        let info = fx.inspect(0)?;
        assert_eq!(info.recovery, "conflict");
        assert!(info.token.is_empty());
        assert!(recover(fx.store(), &token).is_err());
        assert_eq!(
            run_ok(&fx, &p).unwrap_err().to_string(),
            "recovery_required"
        );
        assert_eq!(
            cleanup(fx.store(), 1).unwrap_err().to_string(),
            "recovery_required"
        );
        assert!(preflight_upgrade(fx.store().app_dir).is_err());
        assert_eq!(fs::read(&path).ok(), original);
        assert_eq!(fs::read(fx.file("rollout-aaa.jsonl"))?, live);
        assert_eq!(row(&fx), p.rows[0].after);
    }
    fs::write(&path, &bytes)?;
    let empty = prepare_app_dir(&ctx, &new_id())?;
    preflight_upgrade(fx.store().app_dir)?;
    assert_eq!(fx.inspect(0)?.recovery, "after");
    fs::write(empty.path().join(".manifest-interrupted.tmp"), b"{")?;
    assert_eq!(fx.inspect(0)?.recovery, "conflict");
    assert!(recover(fx.store(), &token).is_err());
    assert_eq!(fs::read(path)?, bytes);
    Ok(())
}

#[test]
fn recovery_token_is_bound_to_classification_and_rejects_drift_or_raw_token() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let before_bytes = fs::read(fx.file("rollout-aaa.jsonl")).unwrap();
    let p = plan(&fx, false, false);
    run_ok(&fx, &p).unwrap();
    let after_bytes = fs::read(fx.file("rollout-aaa.jsonl")).unwrap();
    let mut found = scan(&ctx).unwrap().manifests;
    let (id, mut m) = found.remove(0);
    mark_pending(&fx, &mut m);

    // Inspect as `after`, then revert SQLite row so actual state is `mixed`.
    let after_info = fx.inspect(30).unwrap();
    assert_eq!(after_info.recovery, "after");
    assert_ne!(after_info.token, m.token);
    let raw = Connection::open(fx.paths.sqlite.join("state_5.sqlite")).unwrap();
    raw.execute(
        "UPDATE threads SET model_provider='custom', creator_user_id=NULL, creator_account_id=NULL WHERE id='aaa'",
        [],
    )
    .unwrap();
    assert_eq!(
        recover_with(fx.store(), &after_info.token, no_busy)
            .unwrap_err()
            .to_string(),
        "recovery_changed"
    );
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), after_bytes);
    assert_eq!(load_manifest(&ctx, &id).unwrap().phase, Phase::Pending);

    // Raw manifest token must always be rejected.
    assert_eq!(
        recover_with(fx.store(), &m.token, no_busy)
            .unwrap_err()
            .to_string(),
        "recovery_invalid"
    );

    // Inspect as `mixed`, then restore SQLite row to `after` -> old `mixed` token rejected.
    let mixed_info = fx.inspect(30).unwrap();
    assert_eq!(mixed_info.recovery, "mixed");
    raw.execute(
        "UPDATE threads SET model_provider='openai', creator_user_id='user-active', creator_account_id='acct-active' WHERE id='aaa'",
        [],
    )
    .unwrap();
    assert_eq!(
        recover_with(fx.store(), &mixed_info.token, no_busy)
            .unwrap_err()
            .to_string(),
        "recovery_changed"
    );
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), after_bytes);
    assert_eq!(load_manifest(&ctx, &id).unwrap().phase, Phase::Pending);

    // Put both file and DB at `before`, inspect `before`, then restore file to `after` (`mixed`) -> rejected.
    fs::write(fx.file("rollout-aaa.jsonl"), &before_bytes).unwrap();
    raw.execute(
        "UPDATE threads SET model_provider='custom', creator_user_id=NULL, creator_account_id=NULL WHERE id='aaa'",
        [],
    )
    .unwrap();
    let before_info = fx.inspect(30).unwrap();
    assert_eq!(before_info.recovery, "before");
    fs::write(fx.file("rollout-aaa.jsonl"), &after_bytes).unwrap();
    assert_eq!(
        recover_with(fx.store(), &before_info.token, no_busy)
            .unwrap_err()
            .to_string(),
        "recovery_changed"
    );
    assert_eq!(fs::read(fx.file("rollout-aaa.jsonl")).unwrap(), after_bytes);
    assert_eq!(load_manifest(&ctx, &id).unwrap().phase, Phase::Pending);
}
