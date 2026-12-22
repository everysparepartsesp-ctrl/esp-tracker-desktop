; Removes the saved device email and the kept Access session when the app is uninstalled.
; Not on updates: the updater runs the old uninstaller with /UPDATE, so $UpdateMode is 1 then.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    SetShellVarContext current
    Delete "$APPDATA\${BUNDLEID}\device-email.txt"
    Delete "$APPDATA\${BUNDLEID}\device-email.tmp"
    Delete "$APPDATA\${BUNDLEID}\access-session.bin"
    Delete "$APPDATA\${BUNDLEID}\access-session.tmp"
    RMDir "$APPDATA\${BUNDLEID}"
  ${EndIf}
!macroend
