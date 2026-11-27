; The Windows installer, built by scripts/package.sh, which defines LABEL, NUMBER, EXE, ICON,
; ROOT, and OUT. It installs for the current user, so it needs no administrator rights.
; Settings and saved logins are left alone, so reinstalling or uninstalling keeps them.

Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenIPTV"
!define WEBVIEW2_KEY "Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

Name "OpenIPTV Player"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\OpenIPTV"
InstallDirRegKey HKCU "Software\OpenIPTV" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "OpenIPTV Player ${LABEL}"

VIProductVersion "${NUMBER}.0"
VIAddVersionKey "ProductName" "OpenIPTV Player"
VIAddVersionKey "ProductVersion" "${LABEL}"
VIAddVersionKey "FileVersion" "${NUMBER}"
VIAddVersionKey "FileDescription" "OpenIPTV Player installer"
VIAddVersionKey "LegalCopyright" "MIT or Apache-2.0"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\openiptv.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open OpenIPTV Player"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "OpenIPTV Player"
    SetOutPath "$INSTDIR"
    File "/oname=openiptv.exe" "${EXE}"
    File "/oname=LICENSE-MIT.txt" "${ROOT}\LICENSE-MIT"
    File "/oname=LICENSE-APACHE.txt" "${ROOT}\LICENSE-APACHE"
    WriteUninstaller "$INSTDIR\uninstall.exe"

    CreateShortcut "$SMPROGRAMS\OpenIPTV Player.lnk" "$INSTDIR\openiptv.exe"
    CreateShortcut "$DESKTOP\OpenIPTV Player.lnk" "$INSTDIR\openiptv.exe"

    WriteRegStr HKCU "Software\OpenIPTV" "InstallDir" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "OpenIPTV Player"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${LABEL}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "OpenIPTV Player"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\openiptv.exe"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

    ; Video plays in WebView2. Windows 11 has it, and most of Windows 10 does.
    ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\${WEBVIEW2_KEY}" "pv"
    ReadRegStr $1 HKCU "Software\${WEBVIEW2_KEY}" "pv"
    ${If} $0 == ""
    ${AndIf} $1 == ""
        MessageBox MB_OK|MB_ICONINFORMATION "OpenIPTV Player needs the Microsoft Edge WebView2 Runtime to play video, and this computer does not seem to have it. You can get it from Microsoft's WebView2 download page." /SD IDOK
    ${EndIf}
SectionEnd

Section "Uninstall"
    Delete "$SMPROGRAMS\OpenIPTV Player.lnk"
    Delete "$DESKTOP\OpenIPTV Player.lnk"
    Delete "$INSTDIR\openiptv.exe"
    Delete "$INSTDIR\LICENSE-MIT.txt"
    Delete "$INSTDIR\LICENSE-APACHE.txt"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    DeleteRegKey HKCU "${UNINSTALL_KEY}"
    DeleteRegKey HKCU "Software\OpenIPTV"
SectionEnd
