; anydl installer hooks. anydl registers itself (magnet links, .torrent
; files, start with Windows) when it first runs; uninstalling removes all of
; that again, and gives magnet links back if they were anydl's.

!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "anydl"
  DeleteRegKey HKCU "Software\Classes\anydl.torrent"
  DeleteRegKey HKCU "Software\Classes\anydl.magnet"
  DeleteRegValue HKCU "Software\Classes\.torrent\OpenWithProgids" "anydl.torrent"
  DeleteRegKey HKCU "Software\anydl\Capabilities"
  DeleteRegValue HKCU "Software\RegisteredApplications" "anydl"
  ReadRegStr $0 HKCU "Software\Classes\.torrent" ""
  StrCmp $0 "anydl.torrent" 0 +2
    DeleteRegValue HKCU "Software\Classes\.torrent" ""
  ReadRegStr $0 HKCU "Software\Classes\magnet\shell\open\command" ""
  StrCmp $0 '"$INSTDIR\anydl.exe" "%1"' 0 +2
    DeleteRegKey HKCU "Software\Classes\magnet"
!macroend
