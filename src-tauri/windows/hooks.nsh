; Suisei has a new uninstall identity. Never launch the old uninstaller or delete its data.
!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Codex Provider Sync" "UninstallString"
  ReadRegStr $R1 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Codex Provider Sync"
  ReadRegStr $R2 HKLM "Software\Microsoft\Windows\CurrentVersion\Run" "Codex Provider Sync"
  ReadRegStr $R3 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "codex-provider-sync"
  ReadRegStr $R4 HKLM "Software\Microsoft\Windows\CurrentVersion\Run" "codex-provider-sync"
  IfFileExists "$INSTDIR\codex-provider-sync.exe" legacy_present
  ${If} "$R0$R1$R2$R3$R4" != ""
    legacy_present:
    MessageBox MB_OK|MB_ICONSTOP "Disable login startup and quit Codex Provider Sync. Uninstall it keeping app data, then retry.$\r$\n请先关闭旧版登录时启动，退出后卸载旧版并保留应用数据，再重试。" /SD IDOK
    SetErrorLevel 1
    Abort
  ${EndIf}
!macroend

; An upgrade may keep all later settings and history in the previous identity.
; Only Tauri's current bundle data can be removed by this uninstaller.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $DeleteAppDataCheckboxState = 1
    IfFileExists "$LOCALAPPDATA\app.codexprovidersync.desktop\settings.json" suisei_legacy_warning
    IfFileExists "$LOCALAPPDATA\app.codexprovidersync.desktop\backups\*.*" suisei_legacy_warning suisei_legacy_done
    suisei_legacy_warning:
    ${If} $PassiveMode = 1
      Goto suisei_legacy_cancel
    ${EndIf}
    MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "Only the new Suisei data folder will be removed. Settings and private backups in the previous folder will remain, including those created after upgrading. Continue?$\r$\n仅删除 Suisei 新目录。旧目录中的设置和私人备份（包括升级后新建的内容）仍将保留。继续卸载吗？$\r$\n$LOCALAPPDATA\app.codexprovidersync.desktop" /SD IDCANCEL IDOK suisei_legacy_done
    suisei_legacy_cancel:
    SetErrorLevel 1
    Abort
    suisei_legacy_done:
  ${EndIf}
!macroend
