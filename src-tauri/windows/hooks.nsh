; Uninstaller Tauri punya pilihan "Delete the application data" yang bawaannya tidak dicentang.
; Pilihan itu hanya menghapus folder bundle id, jadi daftar server dan key Tempest SSH ikut dihapus di sini,
; dan hanya kalau pilihan itu dicentang. Saat update tidak ada yang dihapus.
; Password di Windows Credential Manager tidak ikut terhapus.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RMDir /r "$APPDATA\tempest-ssh"
    RMDir /r "$LOCALAPPDATA\tempest-ssh"
  ${EndIf}
!macroend
