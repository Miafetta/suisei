//! 主窗口与托盘共用一个串行服务线程；主线程只处理原生界面和系统集成。
mod login;
use crate::service::{Service, Snapshot};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc, Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    ipc::{Channel, JavaScriptChannelId},
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, RunEvent, WindowEvent, Wry,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;
const MAIN: &str = "main";
const TRAY: &str = "tray";
const MAX_VALUE: usize = 8192;
// A repair preview carries explicit IDs for the entire selection, including "repair all".
const MAX_REPAIR_SELECTION: usize = 8 * 1024 * 1024;
struct State {
    tx: Mutex<mpsc::Sender<Event>>,
    last: Mutex<Option<Snapshot>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
    opening: AtomicBool,
    closing: AtomicBool,
    cancel_scan: AtomicBool,
    draining: AtomicBool,
    exit_code: AtomicI32,
}
enum Event {
    Run {
        action: String,
        value: String,
        progress: Option<Channel<[usize; 2]>>,
        reply: Option<mpsc::Sender<Result<Snapshot, String>>>,
    },
    WindowClosed,
    Shutdown,
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn valid_external(action: &str, value: &str) -> bool {
    let limit = match action {
        "previewRepair" => MAX_REPAIR_SELECTION,
        "orderTrusts" => 272 * 1024, // Two lists of at most 1024 IDs, 128 ASCII bytes each.
        _ => MAX_VALUE,
    };
    if value.len() > limit || value.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
        return false;
    }
    match action {
        "status" | "refresh" | "pause" | "resume" | "preview" | "cancel" | "sessions"
        | "cancelScan" | "pickHome" | "pickCc" | "resetPaths" => value.is_empty(),
        "previewBind" => matches!(value, "" | "follow" | "fixed"),
        "selectPrimary" | "trustProvider" | "revokeProvider" => {
            value.len() == 43
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        }
        "orderTrusts" => value.starts_with('{') && value.ends_with('}'),
        "previewRule" => matches!(value, "follow" | "fixed"),
        "language" => matches!(value, "system" | "en" | "zh"),
        "previewRetention" => matches!(value, "0" | "7" | "30" | "90"),
        "previewRetentionCount" => {
            matches!(value, "0" | "1" | "3" | "5" | "10" | "20" | "50" | "100")
        }
        "previewDeleteBackup" | "revealBackup" => {
            value.len() == 32
                && value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }
        "enableWrites" => value == "yes",
        "autostart" => matches!(value, "true" | "false"),
        "confirm" | "confirmPaths" | "repair" | "retention" | "deleteBackup" | "recover"
        | "previewRepair" | "revoke" => !value.trim().is_empty(),
        _ => false,
    }
}
fn valid_path(value: &str) -> bool {
    value.len() <= MAX_VALUE
        && !value.chars().any(|c| matches!(c, '\0' | '\r' | '\n'))
        && Path::new(value).is_absolute()
}
fn system_english() -> bool {
    sys_locale::get_locale().is_some_and(|l| !l.to_ascii_lowercase().starts_with("zh"))
}
fn english(language: &str) -> bool {
    match language {
        "en" => true,
        "zh" => false,
        _ => system_english(),
    }
}
fn tr<'a>(is_en: bool, zh: &'a str, en: &'a str) -> &'a str {
    if is_en {
        en
    } else {
        zh
    }
}
fn tray_status(snap: &Snapshot, is_en: bool) -> String {
    match snap.status.as_str() {
        "setup" => {
            if snap.primary.is_empty() {
                tr(is_en, "待绑定主账号", "Primary account needed").to_owned()
            } else {
                tr(is_en, "需要检查同步设置", "Check sync settings").to_owned()
            }
        }
        "readonly" => tr(is_en, "只读模式", "Read-only mode").to_owned(),
        "ready" => {
            if snap.threads > 0 {
                if is_en {
                    if snap.threads == 1 {
                        "1 session pending".to_owned()
                    } else {
                        format!("{} sessions pending", snap.threads)
                    }
                } else {
                    format!("{} 个会话待同步", snap.threads)
                }
            } else {
                tr(is_en, "已同步", "Synced").to_owned()
            }
        }
        "paused" => tr(is_en, "自动同步已暂停", "Auto-sync paused").to_owned(),
        "waiting" => {
            if !snap.trusted {
                tr(is_en, "等待确认同步目标", "Target approval needed").to_owned()
            } else if snap.busy > 0 {
                tr(is_en, "等待会话空闲", "Waiting for sessions to become idle").to_owned()
            } else {
                tr(is_en, "等待确认同步目标", "Target approval needed").to_owned()
            }
        }
        "confirm" => tr(is_en, "有操作待确认", "Action awaiting approval").to_owned(),
        "synced" => tr(is_en, "已同步", "Synced").to_owned(),
        "error" => tr(is_en, "同步遇到问题", "Sync needs attention").to_owned(),
        "recovery" => tr(is_en, "更新中断", "Update interrupted").to_owned(),
        "working" => {
            if snap.repairs > 0 {
                tr(is_en, "正在修复会话", "Repairing sessions").to_owned()
            } else if snap.threads > 0 || snap.files > 0 || snap.rows > 0 {
                tr(is_en, "正在同步会话", "Syncing sessions").to_owned()
            } else {
                tr(is_en, "正在处理", "Working").to_owned()
            }
        }
        _ => tr(is_en, "状态未知", "Unknown status").to_owned(),
    }
}
fn cached(app: &AppHandle) -> Option<Snapshot> {
    let state = app.state::<Arc<State>>();
    let last = lock(&state.last);
    last.clone()
}
fn show_main(app: &AppHandle) {
    let Some(state) = app.try_state::<Arc<State>>() else {
        return;
    };
    if state.closing.load(Ordering::SeqCst) {
        return;
    }
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    if state.opening.swap(true, Ordering::SeqCst) {
        return;
    }
    // WebView2 creation can deadlock inside a synchronous tray or single-instance callback.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Arc<State>>();
        let result = app
            .config()
            .app
            .windows
            .iter()
            .find(|w| w.label == MAIN)
            .ok_or(tauri::Error::WindowNotFound)
            .and_then(|config| tauri::WebviewWindowBuilder::from_config(&app, config))
            .and_then(|builder| builder.visible(true).build());
        state.opening.store(false, Ordering::SeqCst);
        if result.is_err() && !state.closing.load(Ordering::SeqCst) {
            app.dialog()
                .message(tr(
                    system_english(),
                    "无法打开主窗口，请从托盘重试。",
                    "Unable to open the main window. Try again from the tray.",
                ))
                .title("Suisei")
                .show(|_| {});
        }
    });
}
fn build_menu(app: &AppHandle, snap: Option<&Snapshot>) -> tauri::Result<Menu<Wry>> {
    let is_en = snap
        .map(|s| english(&s.language))
        .unwrap_or_else(|| english("system"));
    let state_text = snap
        .map(|s| tray_status(s, is_en))
        .unwrap_or_else(|| tr(is_en, "正在启动…", "Starting…").to_string());
    let item = |id: &str, text: &str, enabled: bool| {
        MenuItem::with_id(app, id, text, enabled, None::<&str>)
    };
    let open = item("open", tr(is_en, "打开主窗口", "Open main window"), true)?;
    let status = item("state", &state_text, false)?;
    let pause = item(
        "pause",
        tr(is_en, "暂停自动同步", "Pause auto-sync"),
        snap.is_some_and(|s| !s.paused && s.writable),
    )?;
    let resume = item(
        "resume",
        tr(is_en, "恢复自动同步", "Resume auto-sync"),
        snap.is_some_and(|s| {
            s.paused && s.trusted && s.writable && matches!(s.backup.recovery.as_str(), "" | "none")
        }),
    )?;
    let quit = item("quit", tr(is_en, "退出", "Quit"), true)?;
    let separator = PredefinedMenuItem::separator(app)?;
    Menu::with_items(app, &[&open, &status, &pause, &resume, &separator, &quit])
}
fn tray_icon() -> tauri::image::Image<'static> {
    tauri::include_image!("icons/32x32.png")
}
fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let menu = build_menu(app.handle(), None)?;
    let builder = TrayIconBuilder::with_id(TRAY)
        .icon(tray_icon())
        .menu(&menu)
        .tooltip("Suisei")
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_tray_icon_event(|tray, event| {
            if !cfg!(target_os = "macos")
                && matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                )
            {
                show_main(tray.app_handle());
            }
        });
    builder.build(app)?;
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotifyState {
    Starting,
    None,
    ApprovalNeeded,
    RecoveryNeeded,
    SyncError,
}

fn notify_state(snap: &Snapshot) -> NotifyState {
    match snap.status.as_str() {
        "waiting" if !snap.trusted => NotifyState::ApprovalNeeded,
        "recovery" => NotifyState::RecoveryNeeded,
        "error" => NotifyState::SyncError,
        _ => NotifyState::None,
    }
}

fn notification_body(
    previous: Option<NotifyState>,
    snap: &Snapshot,
    window_visible: bool,
    is_en: bool,
) -> Option<&'static str> {
    if window_visible {
        return None;
    }
    let current = notify_state(snap);
    if current == NotifyState::None || previous.is_none() || previous == Some(current) {
        return None;
    }
    Some(match current {
        NotifyState::ApprovalNeeded => tr(
            is_en,
            "请在「同步概览」确认新的同步目标。",
            "Review the new sync target in Overview.",
        ),
        NotifyState::RecoveryNeeded => tr(
            is_en,
            "上次更新中断。请在「同步概览」查看恢复状态。",
            "The last update was interrupted. Review recovery in Overview.",
        ),
        NotifyState::SyncError => tr(
            is_en,
            "同步遇到问题。请在「同步概览」查看原因。",
            "Sync needs attention. Check Overview for details.",
        ),
        NotifyState::Starting | NotifyState::None => return None,
    })
}

fn cancelled_pick_snapshot(mut snap: Snapshot) -> Snapshot {
    if matches!(snap.message.as_str(), "paths_reset" | "paths_changed") {
        snap.message = "cancelled".into();
    }
    snap
}

fn publish(app: &AppHandle, snap: &Snapshot, previous: Option<NotifyState>) {
    let redraw = {
        let state = app.state::<Arc<State>>();
        let mut last = lock(&state.last);
        let changed = last.as_ref().is_none_or(|old| {
            old.status != snap.status
                || old.language != snap.language
                || old.paused != snap.paused
                || old.trusted != snap.trusted
                || old.writable != snap.writable
                || old.threads != snap.threads
                || old.archives != snap.archives
                || old.busy != snap.busy
                || old.repairs != snap.repairs
                || old.primary.is_empty() != snap.primary.is_empty()
                || old.backup.recovery != snap.backup.recovery
        });
        *last = Some(snap.clone());
        changed
    };
    let _ = app.emit("snapshot", snap.clone());
    if redraw {
        let (handle, shown) = (app.clone(), snap.clone());
        let _ = app.run_on_main_thread(move || {
            if let Some(tray) = handle.tray_by_id(TRAY) {
                let label = tray_status(&shown, english(&shown.language));
                let _ = tray.set_tooltip(Some(format!("Suisei · {label}")));
                if let Ok(menu) = build_menu(&handle, Some(&shown)) {
                    let _ = tray.set_menu(Some(menu));
                }
            }
        });
    }
    let visible = app
        .get_webview_window(MAIN)
        .is_some_and(|w| w.is_visible().unwrap_or(true));
    let Some(body) = notification_body(previous, snap, visible, english(&snap.language)) else {
        return;
    };
    let _ = app
        .notification()
        .builder()
        .title("Suisei")
        .body(body)
        .show();
}
async fn request(
    app: &AppHandle,
    action: &str,
    value: &str,
    progress: Option<Channel<[usize; 2]>>,
) -> Result<Snapshot, String> {
    let response = {
        let state = app.state::<Arc<State>>();
        if state.closing.load(Ordering::SeqCst) {
            return Err("unavailable".into());
        }
        let (reply, response) = mpsc::channel();
        if lock(&state.tx)
            .send(Event::Run {
                action: action.into(),
                value: value.into(),
                progress,
                reply: Some(reply),
            })
            .is_err()
        {
            return Err("unavailable".into());
        }
        response
    };
    match tauri::async_runtime::spawn_blocking(move || response.recv()).await {
        Ok(Ok(result)) => result,
        _ => Err("unavailable".into()),
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Home,
    Cc,
}
impl Kind {
    fn action(self) -> &'static str {
        if matches!(self, Self::Home) {
            "setHome"
        } else {
            "setCc"
        }
    }
}
async fn pick(
    app: &AppHandle,
    window: tauri::WebviewWindow,
    kind: Kind,
) -> Result<Snapshot, String> {
    let is_en = {
        if app.state::<Arc<State>>().closing.load(Ordering::SeqCst) {
            return Err("unavailable".into());
        }
        let language = cached(app).map(|s| s.language);
        language
            .as_deref()
            .map(english)
            .unwrap_or_else(system_english)
    };
    let title = if matches!(kind, Kind::Home) {
        tr(is_en, "选择 Codex 数据目录", "Choose the Codex data folder")
    } else {
        tr(
            is_en,
            "选择 CC Switch 数据库目录",
            "Choose the CC Switch database folder",
        )
    };
    let handle = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(title)
            .blocking_pick_folder()
    })
    .await
    .map_err(|_| "picker_failed".to_string())?;
    if let Some(path) = selected.and_then(|file| file.into_path().ok()) {
        let text = path.to_str().ok_or_else(|| "invalid_path".to_string())?;
        if !valid_path(text) {
            return Err("invalid_path".into());
        }
        return request(app, kind.action(), text, None).await;
    }
    cached(app)
        .map(cancelled_pick_snapshot)
        .ok_or_else(|| "unavailable".into())
}
#[tauri::command]
async fn control(
    app: AppHandle,
    window: tauri::WebviewWindow,
    action: String,
    value: String,
    progress: Option<JavaScriptChannelId>,
) -> Result<Snapshot, String> {
    if window.label() != MAIN {
        return Err("invalid_request".into());
    }
    #[cfg(not(debug_assertions))]
    if !window
        .url()
        .is_ok_and(|url| crate::service::diagnose::own_origin(url.as_str()))
    {
        return Err("invalid_request".into());
    }
    if !valid_external(&action, &value) {
        return Err("invalid_request".into());
    }
    let progress = progress.map(|id| id.channel_on(window.as_ref().clone()));
    match action.as_str() {
        "status" => match cached(&app) {
            Some(snapshot) => Ok(snapshot),
            None => request(&app, "status", "", None).await,
        },
        "pickHome" => pick(&app, window, Kind::Home).await,
        "pickCc" => pick(&app, window, Kind::Cc).await,
        "sessions" => {
            app.state::<Arc<State>>()
                .cancel_scan
                .store(false, Ordering::SeqCst);
            request(&app, "sessions", "", progress).await
        }
        "cancelScan" => {
            // The serial worker can be in the middle of reading a large rollout.
            app.state::<Arc<State>>()
                .cancel_scan
                .store(true, Ordering::SeqCst);
            cached(&app).ok_or_else(|| "unavailable".into())
        }
        _ => request(&app, &action, &value, progress).await,
    }
}
fn fire(app: &AppHandle, action: &str, value: &str) {
    let state = app.state::<Arc<State>>();
    if !state.closing.load(Ordering::SeqCst) {
        let _ = lock(&state.tx).send(Event::Run {
            action: action.into(),
            value: value.into(),
            progress: None,
            reply: None,
        });
    }
}
fn notify_failure(app: &AppHandle) {
    let body = tr(
        system_english(),
        "同步服务无法启动。请确认应用未重复运行、数据目录可访问后重新启动应用。",
        "Sync service couldn't start. Make sure the app isn't already running and its data folder is accessible, then reopen the app.",
    );
    let _ = app
        .notification()
        .builder()
        .title("Suisei")
        .body(body)
        .show();
}
// All arguments originate in the verified backup manifest, never in a webview path.
fn reveal_folder(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").ok_or("reveal_failed")?;
        std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
            .arg("/select,")
            .arg(crate::service::display_path(path))
            .spawn()
            .map_err(|_| "reveal_failed")?;
    }
    #[cfg(target_os = "macos")]
    if !std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err("reveal_failed".into());
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    if !std::process::Command::new("xdg-open")
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err("reveal_failed".into());
    }
    Ok(())
}

fn progress_reporter(send: impl Fn([usize; 2])) -> impl Fn(usize, usize) {
    let last = Cell::new(None::<Instant>);
    move |processed, total| {
        if processed <= 1
            || processed == total
            || last
                .get()
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(50))
        {
            last.set(Some(Instant::now()));
            send([processed, total]);
        }
    }
}

fn worker(app: AppHandle, rx: mpsc::Receiver<Event>, home: PathBuf, app_dir: PathBuf) {
    #[cfg(target_os = "macos")]
    if ["Codex Provider Sync", "codex-provider-sync"].iter().any(|name| {
        let path = home.join("Library/LaunchAgents").join(format!("{name}.plist"));
        !matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    }) {
        app.dialog().message(tr(system_english(),
            "请先在旧版关闭登录时启动并退出旧版，再打开 Suisei。",
            "Disable launch at login in the previous app and quit it before opening Suisei."))
            .title("Suisei").blocking_show();
        app.exit(1);
        return;
    }
    let Ok(autostart) = login::manage(&app, None) else {
        app.dialog().message(tr(system_english(),
            "无法核验登录启动项，已停止启动。请检查旧版、全机启动项及 Suisei 的安装路径和启动参数。",
            "Startup stopped. Check for previous or system-wide login items and verify the Suisei installation path and arguments."))
            .title("Suisei").blocking_show();
        app.state::<Arc<State>>()
            .exit_code
            .store(1, Ordering::SeqCst);
        app.exit(1);
        return;
    };
    let (mut service, upgraded) = match Service::desktop(home, app_dir) {
        Ok(service) => service,
        Err(error) => {
            let en = system_english();
            let message = match error.to_string().as_str() {
                "already_running" => tr(en, "请先从托盘或菜单栏退出旧版，再打开 Suisei。", "Quit the previous app from the tray or menu bar before opening Suisei."),
                "migration_conflict" => tr(en, "新旧应用目录都有数据。已停止启动。请保留两份数据，核对设置和备份后再试。", "Both data folders are in use. Startup stopped. Preserve both copies and check settings and backups."),
                "backup_invalid" => tr(en, "无法核验旧版备份，已停止升级并保留原设置。请核对备份目录、清单及原文件副本，勿删除或覆盖。", "Could not verify legacy backups. Upgrade stopped and settings were preserved. Check the backup folders, manifests and file copies without deleting or overwriting them."),
                _ => tr(en, "无法安全读取或升级设置。已停止启动。请检查应用目录、设置和备份，勿覆盖原文件。", "Cannot safely read or upgrade settings. Startup stopped. Check the app folder, settings and backups. Keep the original files."),
            };
            app.dialog()
                .message(message)
                .title("Suisei")
                .blocking_show();
            app.state::<Arc<State>>()
                .exit_code
                .store(1, Ordering::SeqCst);
            app.exit(1);
            return;
        }
    };
    if upgraded {
        app.dialog().message(tr(english(&service.snapshot().language),
            "已保留语言、目录、备份和可核对的主账号。旧版授权范围无法沿用，自动同步与清理已关闭。请核对主账号并重新确认同步目标，按需设置归档、保留规则和登录时启动。Mac 需重新允许写入。",
            "Folders, language and backups are preserved, along with the primary account if verified. Legacy trust cannot be reused. Sync and cleanup are off. Check the primary account, approve targets again and review archive, retention and login settings. On Mac, allow writes again."))
            .title("Suisei").blocking_show();
    }
    let handle = app.clone();
    let state = app.state::<Arc<State>>().inner().clone();
    service.scan_cancelled = Some(Box::new(move || {
        state.cancel_scan.load(Ordering::SeqCst) || state.closing.load(Ordering::SeqCst)
    }));
    service.progress = Some(Box::new(move |snapshot| publish(&handle, &snapshot, None)));
    if service
        .handle("autostart", if autostart { "true" } else { "false" })
        .is_err()
    {
        app.dialog().message(tr(system_english(), "无法保存已核验的登录启动状态，已停止启动。请检查设置文件权限。", "Could not save the verified login setting. Check settings file permissions and reopen Suisei."))
            .title("Suisei").blocking_show();
        app.state::<Arc<State>>()
            .exit_code
            .store(1, Ordering::SeqCst);
        app.exit(1);
        return;
    }
    let initial = service
        .handle("refresh", "")
        .unwrap_or_else(|_| service.snapshot());
    publish(
        &app,
        &initial,
        launched_background().then_some(NotifyState::Starting),
    );
    let mut previous = Some(notify_state(&initial));
    let mut due = Instant::now() + Duration::from_secs(1);
    loop {
        let timeout = due.saturating_duration_since(Instant::now());
        match rx.recv_timeout(timeout) {
            Ok(Event::Run {
                action,
                value,
                progress,
                reply,
            }) => {
                if app.state::<Arc<State>>().closing.load(Ordering::SeqCst) {
                    if let Some(reply) = reply {
                        let _ = reply.send(Err("unavailable".into()));
                    }
                    continue;
                }
                if action == "status" {
                    if let Some(reply) = reply {
                        let _ = reply.send(Ok(service.snapshot()));
                    }
                    continue;
                }
                if action == "revealBackup" {
                    if let Some(reply) = reply {
                        let result = service
                            .reveal_backup(&value)
                            .map_err(|_| "reveal_failed".to_string())
                            .and_then(|path| reveal_folder(&path))
                            .map(|_| service.snapshot());
                        let _ = reply.send(result);
                    }
                    continue;
                }
                let report = progress_reporter(|counts| {
                    if let Some(channel) = &progress {
                        let _ = channel.send(counts);
                    }
                });
                // Serialize the OS change, readback and persistence on this worker.
                let result = if action == "autostart" {
                    login::update(
                        value == "true",
                        |requested| login::manage(&app, requested),
                        || service.handle(&action, &value),
                    )
                } else {
                    service.handle_with_progress(&action, &value, &report)
                }
                .map_err(|err| err.to_string());
                let snapshot = service.snapshot();
                publish(&app, &snapshot, previous);
                previous = Some(notify_state(&snapshot));
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
            }
            Ok(Event::WindowClosed) => {
                // An abandoned preview blocks automatic sync until it expires.
                if !service.snapshot().token.is_empty() {
                    let _ = service.handle("cancel", "");
                    let snapshot = service.snapshot();
                    publish(&app, &snapshot, previous);
                    previous = Some(notify_state(&snapshot));
                }
            }
            Ok(Event::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if app.state::<Arc<State>>().closing.load(Ordering::SeqCst) {
            continue;
        }
        if Instant::now() >= due {
            let report = progress_reporter(|counts| {
                let _ = app.emit_to(MAIN, "sync-progress", counts);
            });
            if let Some(snapshot) = service.tick_with_progress(&report) {
                publish(&app, &snapshot, previous);
                previous = Some(notify_state(&snapshot));
            }
            due = Instant::now() + service.next_poll();
        }
    }
    drop(service);
}
fn launched_background() -> bool {
    std::env::args_os()
        .skip(1)
        .any(|arg| arg.to_str() == Some("--background"))
}
pub fn run() -> anyhow::Result<()> {
    let mut context = tauri::generate_context!();
    // Windows draws its caption in Vue. macOS overlays its native traffic lights.
    if let Some(main) = context
        .config_mut()
        .app
        .windows
        .iter_mut()
        .find(|w| w.label == MAIN)
    {
        main.decorations = !cfg!(windows);
        main.create = !cfg!(windows) || !launched_background();
    }
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main(app)
        }));
    #[cfg(not(windows))]
    let builder = builder.plugin(
        tauri_plugin_autostart::Builder::new()
            .app_name("Suisei")
            .arg("--background")
            .build(),
    );
    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let home = app.path().home_dir()?;
            let app_dir = app.path().app_local_data_dir()?;
            let (tx, rx) = mpsc::channel();
            app.manage(Arc::new(State {
                tx: Mutex::new(tx),
                last: Mutex::new(None),
                worker: Mutex::new(None),
                opening: AtomicBool::new(false),
                closing: AtomicBool::new(false),
                cancel_scan: AtomicBool::new(false),
                draining: AtomicBool::new(false),
                exit_code: AtomicI32::new(0),
            }));
            build_tray(app)?;
            let handle = app.handle().clone();
            let worker_thread = thread::Builder::new()
                .name("suisei-worker".into())
                .spawn(move || worker(handle, rx, home, app_dir))?;
            *lock(&app.state::<Arc<State>>().worker) = Some(worker_thread);
            if !launched_background() {
                show_main(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![control])
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "pause" => fire(app, "pause", ""),
            "resume" => fire(app, "resume", ""),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_window_event(|window, event| {
            if window.label() != MAIN {
                return;
            }
            match event {
                WindowEvent::Destroyed if cfg!(windows) => {
                    let state = window.state::<Arc<State>>();
                    let _ = lock(&state.tx).send(Event::WindowClosed);
                }
                WindowEvent::CloseRequested { api, .. }
                    if !cfg!(windows)
                        && !window.state::<Arc<State>>().closing.load(Ordering::SeqCst) =>
                {
                    api.prevent_close();
                    let _ = window.hide();
                }
                _ => {}
            }
        })
        .build(context)
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .run(|app, event| match event {
            // Destroying the last window sends None. Tray Quit and startup failures use app.exit(code).
            RunEvent::ExitRequested {
                code: None, api, ..
            } if cfg!(windows) => api.prevent_exit(),
            RunEvent::ExitRequested { api, .. } => {
                let state = app.state::<Arc<State>>();
                state.closing.store(true, Ordering::SeqCst);
                let _ = lock(&state.tx).send(Event::Shutdown);
                let worker = lock(&state.worker).take();
                if let Some(worker) = worker {
                    state.draining.store(true, Ordering::SeqCst);
                    api.prevent_exit();
                    let handle = app.clone();
                    thread::spawn(move || {
                        let state = handle.state::<Arc<State>>();
                        let code = if worker.join().is_ok() {
                            state.exit_code.load(Ordering::SeqCst)
                        } else {
                            notify_failure(&handle);
                            1
                        };
                        state.draining.store(false, Ordering::SeqCst);
                        handle.exit(code);
                    });
                } else if state.draining.load(Ordering::SeqCst) {
                    api.prevent_exit();
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show_main(app),
            _ => {}
        });
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_contract_requests_are_exposed() {
        assert!(valid_external("previewRule", "follow"));
        assert!(valid_external("previewBind", "fixed"));
        assert!(!valid_external("previewBind", "other"));
        for obsolete in ["revokeTransfers", "approveOwnership", "confirmTransfer"] {
            assert!(!valid_external(obsolete, &"a".repeat(43)));
        }
        for action in ["trustProvider", "revokeProvider"] {
            assert!(valid_external(action, &"a".repeat(43)));
            assert!(!valid_external(action, ""));
        }
        assert!(!valid_external("trustProvider", "not.a.confirmation"));
        assert!(valid_external("selectPrimary", &"a".repeat(43)));
        for invalid in ["user-123456", &"a".repeat(44), &"?".repeat(43)] {
            assert!(!valid_external("selectPrimary", invalid));
        }
        assert!(valid_external("orderTrusts", r#"{"before":[],"after":[]}"#));
        assert!(!valid_external("orderTrusts", "[]"));
        assert!(!valid_external(
            "orderTrusts",
            &format!("{{{}}}", "a".repeat(272 * 1024))
        ));
        assert!(!valid_external("previewRule", "other"));
        assert!(valid_external("recover", "synthetic-token"));
        assert!(!valid_external("confirm", ""));
        assert!(!valid_external("setHome", "/synthetic"));
        assert!(valid_external("pickHome", ""));
        assert!(valid_external("confirmPaths", "one-use-token"));
        assert!(!valid_external("confirmPaths", ""));
        assert!(valid_external("cancelScan", ""));
        assert!(!valid_external("cancelScan", "other"));
        for action in ["previewDeleteBackup", "revealBackup"] {
            assert!(valid_external(action, &"a".repeat(32)));
            assert!(!valid_external(action, "../backup"));
            assert!(!valid_external(action, &"g".repeat(32)));
        }
        assert!(valid_external("previewRetentionCount", "5"));
        assert!(!valid_external("previewRetentionCount", "2"));
        let many = serde_json::to_string(
            &(0..500)
                .map(|i| format!("long-session-id-{i}"))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(many.len() > MAX_VALUE && valid_external("previewRepair", &many));
        assert!(!valid_external("repair", &many));
        assert!(!valid_external(
            "previewRepair",
            &"a".repeat(MAX_REPAIR_SELECTION + 1)
        ));
        assert!(!english("zh") && english("en"));
    }
    #[test]
    fn tray_uses_the_full_color_app_icon_with_rounded_corners() {
        let icon = tray_icon();
        assert_eq!((icon.width(), icon.height()), (32, 32));
        let (pixels, remainder) = icon.rgba().as_chunks::<4>();
        assert!(remainder.is_empty());
        assert_eq!(pixels.len(), 32 * 32);
        assert_eq!(pixels[0][3], 0);
        assert!(pixels.contains(&[250, 248, 245, 255]));
        assert!(pixels.contains(&[25, 134, 117, 255]));
    }
    #[test]
    fn picker_requires_an_absolute_path() {
        let absolute = if cfg!(windows) {
            r"C:\synthetic path"
        } else {
            "/synthetic path"
        };
        assert!(valid_path(absolute));
        assert!(!valid_path("relative/path"));
        assert!(!valid_path("/synthetic\npath"));
    }
    #[test]
    fn tray_status_distinguishes_setup_waiting_working_and_pluralization() {
        let mut s = Snapshot {
            status: "setup".into(),
            ..Snapshot::default()
        };
        assert_eq!(tray_status(&s, false), "待绑定主账号");
        assert_eq!(tray_status(&s, true), "Primary account needed");
        s.primary = "user-a · ws-b".into();
        assert_eq!(tray_status(&s, false), "需要检查同步设置");
        assert_eq!(tray_status(&s, true), "Check sync settings");

        s.status = "waiting".into();
        s.trusted = false;
        assert_eq!(tray_status(&s, false), "等待确认同步目标");
        assert_eq!(tray_status(&s, true), "Target approval needed");
        s.trusted = true;
        s.busy = 2;
        assert_eq!(tray_status(&s, false), "等待会话空闲");
        assert_eq!(tray_status(&s, true), "Waiting for sessions to become idle");

        s.status = "ready".into();
        s.threads = 1;
        assert_eq!(tray_status(&s, false), "1 个会话待同步");
        assert_eq!(tray_status(&s, true), "1 session pending");
        s.threads = 4;
        assert_eq!(tray_status(&s, false), "4 个会话待同步");
        assert_eq!(tray_status(&s, true), "4 sessions pending");

        s.status = "working".into();
        s.repairs = 0;
        s.threads = 2;
        assert_eq!(tray_status(&s, false), "正在同步会话");
        assert_eq!(tray_status(&s, true), "Syncing sessions");
        s.repairs = 3;
        assert_eq!(tray_status(&s, false), "正在修复会话");
        assert_eq!(tray_status(&s, true), "Repairing sessions");
        s.repairs = 0;
        s.threads = 0;
        assert_eq!(tray_status(&s, false), "正在处理");
        assert_eq!(tray_status(&s, true), "Working");

        s.status = "confirm".into();
        assert_eq!(tray_status(&s, false), "有操作待确认");
        assert_eq!(tray_status(&s, true), "Action awaiting approval");
        s.status = "recovery".into();
        assert_eq!(tray_status(&s, false), "更新中断");
        assert_eq!(tray_status(&s, true), "Update interrupted");
        s.status = "error".into();
        assert_eq!(tray_status(&s, false), "同步遇到问题");
        assert_eq!(tray_status(&s, true), "Sync needs attention");
        s.status = "paused".into();
        assert_eq!(tray_status(&s, false), "自动同步已暂停");
        assert_eq!(tray_status(&s, true), "Auto-sync paused");
    }

    #[test]
    fn notification_triggers_on_waiting_approval_transition_deduplicates_and_respects_visibility() {
        let busy_waiting = Snapshot {
            status: "waiting".into(),
            trusted: true,
            busy: 1,
            ..Snapshot::default()
        };
        let approval_waiting = Snapshot {
            status: "waiting".into(),
            trusted: false,
            busy: 0,
            provider_name: "Private Relay".into(),
            endpoint: "https://relay.example/v1".into(),
            ..Snapshot::default()
        };
        let recovery = Snapshot {
            status: "recovery".into(),
            ..Snapshot::default()
        };
        let err = Snapshot {
            status: "error".into(),
            message: "error.routing.takeover".into(),
            ..Snapshot::default()
        };

        // Trusted busy -> untrusted approval while hidden MUST trigger once, even though status stays "waiting".
        let prev = Some(notify_state(&busy_waiting));
        assert_eq!(prev, Some(NotifyState::None));
        let body_zh = notification_body(prev, &approval_waiting, false, false).unwrap();
        let body_en = notification_body(prev, &approval_waiting, false, true).unwrap();
        assert!(body_zh.contains("新的同步目标"));
        assert!(body_en.contains("new sync target"));
        assert!(!body_zh.contains("Private Relay") && !body_zh.contains("relay.example"));
        assert!(!body_en.contains("Private Relay") && !body_en.contains("relay.example"));

        // Repeated polling in the same alert state must NOT spam.
        let after_approval = Some(notify_state(&approval_waiting));
        assert!(notification_body(after_approval, &approval_waiting, false, false).is_none());

        // Visible window suppresses notifications.
        assert!(notification_body(prev, &approval_waiting, true, false).is_none());
        assert!(notification_body(prev, &recovery, true, false).is_none());

        // Foreground startup (previous = None) does not notify; background startup (Starting) does.
        assert!(notification_body(None, &approval_waiting, false, false).is_none());
        assert!(
            notification_body(Some(NotifyState::Starting), &approval_waiting, false, false)
                .is_some()
        );
        assert!(
            notification_body(Some(NotifyState::Starting), &busy_waiting, false, false).is_none()
        );

        // Transitioning between distinct alert kinds triggers once and never exposes raw error codes.
        let rec_body = notification_body(after_approval, &recovery, false, false).unwrap();
        assert!(rec_body.contains("中断"));
        let err_body = notification_body(Some(notify_state(&recovery)), &err, false, true).unwrap();
        assert!(!err_body.contains("error.routing.takeover"));
    }

    #[test]
    fn cancelled_folder_picker_clears_stale_paths_reset_message() {
        let moved = Snapshot {
            message: "paths_reset".into(),
            ..Snapshot::default()
        };
        assert_eq!(cancelled_pick_snapshot(moved).message, "cancelled");
        let changed = Snapshot {
            message: "paths_changed".into(),
            ..Snapshot::default()
        };
        assert_eq!(cancelled_pick_snapshot(changed).message, "cancelled");
        let normal = Snapshot {
            message: "paused".into(),
            ..Snapshot::default()
        };
        assert_eq!(cancelled_pick_snapshot(normal).message, "paused");
    }
}
