#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

const STARTUP_ERROR: &str = "Suisei 启动失败。请确认应用未在后台运行，且应用数据目录可以访问，然后重新打开应用。\n\nSuisei couldn't start. Check that the app isn't already running and its data folder is accessible, then reopen it.";

#[cfg(windows)]
fn show_startup_error() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    // The GUI subsystem has no console and Tauri may not have an AppHandle yet.
    let message: Vec<u16> = STARTUP_ERROR.encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "Suisei".encode_utf16().chain([0]).collect();
    // SAFETY: No owner window is required. Both NUL-terminated buffers outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn main() {
    if suisei::run().is_err() {
        eprintln!("{STARTUP_ERROR}");
        #[cfg(windows)]
        show_startup_error();
        std::process::exit(1);
    }
}
