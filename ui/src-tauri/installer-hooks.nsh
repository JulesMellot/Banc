; The Windows installer replaces programs that are running: the agent service
; and the tray icon. It stops them first and starts the service again after.

!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'sc.exe stop BancAgent'
  Sleep 3000
  nsExec::Exec 'taskkill.exe /F /IM banc-session.exe'
  nsExec::Exec 'taskkill.exe /F /IM banc.exe'
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsExec::Exec 'sc.exe start BancAgent'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Also takes `banc` out of the Path of the machine. The lines after it are for
  ; the case where it fails.
  nsExec::Exec '"$INSTDIR\banc-agent.exe" service uninstall'
  nsExec::Exec 'sc.exe stop BancAgent'
  Sleep 3000
  nsExec::Exec 'sc.exe delete BancAgent'
  nsExec::Exec 'taskkill.exe /F /IM banc-session.exe'
  nsExec::Exec 'taskkill.exe /F /IM banc.exe'
  DeleteRegValue HKLM "Software\Microsoft\Windows\CurrentVersion\Run" "BancSession"
!macroend
