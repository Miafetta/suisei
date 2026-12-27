//! Login items are OS state. Only change a registration we can identify and read back.
use super::AppHandle;
use anyhow::{ensure, Result};

pub(super) fn update<T>(
    desired: bool,
    manage: impl Fn(Option<bool>) -> Result<bool>,
    persist: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let failed = |_| anyhow::anyhow!("autostart_failed");
    let before = manage(None).map_err(failed)?;
    ensure!(
        manage(Some(desired)).map_err(failed)? == desired,
        "autostart_failed"
    );
    let saved = persist();
    if saved.is_err() && before != desired {
        ensure!(
            manage(Some(before)).map_err(failed)? == before,
            "autostart_failed"
        );
    }
    saved
}

fn reconcile(
    desired: Option<bool>,
    read: impl Fn() -> Result<bool>,
    write: impl Fn(bool) -> Result<()>,
) -> Result<bool> {
    let current = read()?;
    if let Some(enabled) = desired {
        if enabled != current {
            write(enabled)?;
            ensure!(read()? == enabled, "autostart_failed");
        }
        return Ok(enabled);
    }
    Ok(current)
}

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_registry::{Key, Type, Value, CURRENT_USER, LOCAL_MACHINE};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "Suisei";

    fn value(root: &Key, path: &str, name: &str) -> Result<Option<Value>> {
        match root.open(path).and_then(|key| key.get_value(name)) {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.code().0 as u32 == 0x80070002 => Ok(None), // ERROR_FILE_NOT_FOUND
            Err(_) => anyhow::bail!("autostart_failed"),
        }
    }

    fn check(
        expected: &str,
        conflict: bool,
        entry: Option<Value>,
        approval: Option<Value>,
    ) -> Result<bool> {
        ensure!(!conflict, "autostart_failed");
        let Some(entry) = entry else { return Ok(false) };
        ensure!(
            entry.ty() == Type::String
                && entry
                    .as_wide()
                    .iter()
                    .copied()
                    .eq(expected.encode_utf16().chain([0])),
            "autostart_failed"
        );
        // Respect a Task Manager override. Never rewrite StartupApproved or a machine key.
        if let Some(value) = approval {
            ensure!(
                value.ty() == Type::Bytes && value.len() == 12,
                "autostart_failed"
            );
            return Ok(matches!(value[0], 2 | 6) && value[1..].iter().all(|b| *b == 0));
        }
        Ok(true)
    }

    pub(super) fn manage(desired: Option<bool>) -> Result<bool> {
        let exe = std::env::current_exe()?;
        let path = exe
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("autostart_failed"))?;
        ensure!(!path.contains('"'), "autostart_failed");
        let command = format!("\"{path}\" --background");
        let read = || {
            for old in ["Codex Provider Sync", "codex-provider-sync"] {
                ensure!(
                    value(CURRENT_USER, RUN, old)?.is_none()
                        && value(LOCAL_MACHINE, RUN, old)?.is_none(),
                    "autostart_failed"
                );
            }
            check(
                &command,
                value(LOCAL_MACHINE, RUN, NAME)?.is_some(),
                value(CURRENT_USER, RUN, NAME)?,
                value(CURRENT_USER, APPROVED, NAME)?,
            )
        };
        reconcile(desired, read, |enabled| {
            // Repeat the ownership check immediately before modifying HKCU.
            ensure!(read()? != enabled, "autostart_failed");
            if enabled {
                ensure!(
                    check(
                        &command,
                        false,
                        Some(Value::from(command.as_str())),
                        value(CURRENT_USER, APPROVED, NAME)?
                    )?,
                    "autostart_failed"
                );
                CURRENT_USER.create(RUN)?.set_string(NAME, &command)?;
            } else {
                CURRENT_USER
                    .options()
                    .write()
                    .open(RUN)?
                    .remove_value(NAME)?;
            }
            Ok(())
        })
    }

    #[test]
    fn only_our_exact_current_user_command_is_accepted() {
        let command = r#""C:\Example User\Suisei.exe" --background"#;
        let entry = || Some(Value::from(command));
        assert!(check(command, false, entry(), None).unwrap());
        assert!(!check(command, false, None, None).unwrap());
        assert!(check(command, true, entry(), None).is_err());
        for wrong in [
            r#""C:\Other\Suisei.exe" --background"#,
            r#""C:\Example User\Suisei.exe""#,
            "Suisei.exe --background --extra",
        ] {
            assert!(check(command, false, Some(Value::from(wrong)), None).is_err());
        }
        let mut policy = [0u8; 12];
        policy[0] = 3;
        assert!(!check(command, false, entry(), Some(Value::from(&policy[..]))).unwrap());
        policy[0] = 2;
        assert!(check(command, false, entry(), Some(Value::from(&policy[..]))).unwrap());
        assert!(check(command, false, entry(), Some(Value::from(2u32))).is_err());
    }
}

#[cfg(any(target_os = "macos", test))]
fn verify_agent(bytes: &[u8], exe: &str) -> Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase", deny_unknown_fields)]
    struct Agent {
        label: String,
        program_arguments: Vec<String>,
        run_at_load: bool,
        #[serde(default, rename = "AssociatedBundleIdentifiers")]
        _identifiers: Vec<String>,
    }
    let agent: Agent = plist::from_bytes(bytes)?;
    ensure!(
        agent.label == "Suisei"
            && agent.run_at_load
            && agent.program_arguments == [exe, "--background"],
        "autostart_failed"
    );
    Ok(())
}

#[cfg(windows)]
pub(super) fn manage(_: &AppHandle, desired: Option<bool>) -> Result<bool> {
    windows::manage(desired)
}

#[cfg(not(windows))]
pub(super) fn manage(app: &AppHandle, desired: Option<bool>) -> Result<bool> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    reconcile(
        desired,
        || {
            let enabled = manager.is_enabled()?;
            #[cfg(target_os = "macos")]
            {
                use tauri::Manager;
                let file = app
                    .path()
                    .home_dir()?
                    .join("Library/LaunchAgents/Suisei.plist");
                match std::fs::symlink_metadata(&file) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        ensure!(!enabled, "autostart_failed")
                    }
                    Ok(meta) if enabled && meta.is_file() && meta.len() <= 65536 => {
                        let exe = std::env::current_exe()?.canonicalize()?;
                        verify_agent(
                            &std::fs::read(file)?,
                            exe.to_str()
                                .ok_or_else(|| anyhow::anyhow!("autostart_failed"))?,
                        )?;
                    }
                    _ => anyhow::bail!("autostart_failed"),
                }
            }
            Ok(enabled)
        },
        |enabled| {
            if enabled {
                manager.enable()?;
            } else {
                manager.disable()?;
            }
            Ok(())
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn failed_persistence_restores_the_previous_login_state() {
        let state = Cell::new(false);
        let result: Result<()> = update(
            true,
            |requested| {
                if let Some(enabled) = requested {
                    state.set(enabled);
                }
                Ok(state.get())
            },
            || anyhow::bail!("settings_write_failed"),
        );
        assert_eq!(result.unwrap_err().to_string(), "settings_write_failed");
        assert!(!state.get());
        let failed: Result<()> = update(true, |_| Ok(false), || panic!());
        assert_eq!(failed.unwrap_err().to_string(), "autostart_failed");
    }

    #[test]
    fn login_changes_are_idempotent_and_must_match_the_readback() -> Result<()> {
        let state = Cell::new(false);
        let writes = Cell::new(0);
        for desired in [true, true, false, false] {
            assert_eq!(
                reconcile(
                    Some(desired),
                    || Ok(state.get()),
                    |enabled| {
                        writes.set(writes.get() + 1);
                        state.set(enabled);
                        Ok(())
                    }
                )?,
                desired
            );
        }
        assert_eq!(writes.get(), 2);
        assert!(reconcile(Some(false), || Ok(true), |_| Ok(())).is_err());
        assert!(reconcile(Some(true), || anyhow::bail!("unreadable"), |_| panic!()).is_err());
        assert!(reconcile(Some(true), || Ok(false), |_| anyhow::bail!("denied")).is_err());
        Ok(())
    }

    #[test]
    fn launch_agent_must_match_the_current_app_and_arguments() {
        let xml = r#"<plist version="1.0"><dict><key>Label</key><string>Suisei</string><key>AssociatedBundleIdentifiers</key><array/><key>ProgramArguments</key><array><string>/Example/Suisei</string><string>--background</string></array><key>RunAtLoad</key><true/></dict></plist>"#;
        let verify = |data: &str| verify_agent(data.as_bytes(), "/Example/Suisei");
        verify(xml).unwrap();
        for wrong in [
            xml.replace("/Example", "/Other"),
            xml.replace("--background", "--other"),
            xml.replace("true/", "false/"),
            xml.replace(
                "</dict>",
                "<key>Program</key><string>/Other</string></dict>",
            ),
        ] {
            assert!(verify(&wrong).is_err());
        }
    }
}
