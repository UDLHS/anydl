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
  ; 0.1.0 and 0.1.1 installed the media tools here; later versions keep
  ; using them. An update must not take them away.
  ${If} $UpdateMode <> 1
    Delete "$INSTDIR\tools\yt-dlp.exe"
    Delete "$INSTDIR\tools\gallery-dl.exe"
    Delete "$INSTDIR\tools\deno.exe"
    Delete "$INSTDIR\tools\ffmpeg\ffmpeg.exe"
    Delete "$INSTDIR\tools\ffmpeg\ffprobe.exe"
    Delete "$INSTDIR\tools\ffmpeg\avcodec-63.dll"
    Delete "$INSTDIR\tools\ffmpeg\avdevice-63.dll"
    Delete "$INSTDIR\tools\ffmpeg\avfilter-12.dll"
    Delete "$INSTDIR\tools\ffmpeg\avformat-63.dll"
    Delete "$INSTDIR\tools\ffmpeg\avutil-61.dll"
    Delete "$INSTDIR\tools\ffmpeg\swresample-7.dll"
    Delete "$INSTDIR\tools\ffmpeg\swscale-10.dll"
    RMDir "$INSTDIR\tools\ffmpeg"
    RMDir "$INSTDIR\tools"
  ${EndIf}
!macroend
