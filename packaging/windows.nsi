; Per-user installer: no administrator rights needed.
Unicode true
Target amd64-unicode
SetCompressor /SOLID lzma
!include "MUI2.nsh"
Name "Zigframe"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Zigframe"
RequestExecutionLevel user
!define MUI_ICON "zigframe.ico"
!define MUI_UNICON "zigframe.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Zigframe.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!define UN "Software\Microsoft\Windows\CurrentVersion\Uninstall\Zigframe"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Zigframe"
VIAddVersionKey "FileDescription" "Zigframe setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPL-3.0-or-later"

Section
  ; The app was called Zipreel up to 0.6: take that copy away first. Recordings and settings stay.
  StrCpy $0 "$LOCALAPPDATA\Programs\Zipreel"
  IfFileExists "$0\Uninstall.exe" 0 +4
    ExecWait '"$0\Uninstall.exe" /S _?=$0'
    Delete "$0\Uninstall.exe"
    RMDir "$0"
  SetOutPath "$INSTDIR"
  ClearErrors
  File "/oname=Zigframe.exe" "${EXE}"
  IfErrors 0 +3
    MessageBox MB_OK|MB_ICONEXCLAMATION "Zigframe is still open. Close it and run the setup again." /SD IDOK
    Abort
  File "/oname=LICENSE.txt" "../LICENSE"
  File "/oname=THIRD-PARTY.txt" "../THIRD-PARTY.md"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Zigframe.lnk" "$INSTDIR\Zigframe.exe"
  WriteRegStr HKCU "Software\Classes\.zigframe" "" "Zigframe.Project"
  WriteRegStr HKCU "Software\Classes\.zipreel" "" "Zigframe.Project"
  WriteRegStr HKCU "Software\Classes\Zigframe.Project" "" "Zigframe project"
  WriteRegStr HKCU "Software\Classes\Zigframe.Project\DefaultIcon" "" "$INSTDIR\Zigframe.exe,0"
  WriteRegStr HKCU "Software\Classes\Zigframe.Project\shell\open\command" "" '"$INSTDIR\Zigframe.exe" "%1"'
  WriteRegStr HKCU "${UN}" "DisplayName" "Zigframe"
  WriteRegStr HKCU "${UN}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UN}" "DisplayIcon" "$INSTDIR\Zigframe.exe"
  WriteRegStr HKCU "${UN}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UN}" "NoModify" 1
  WriteRegDWORD HKCU "${UN}" "NoRepair" 1
SectionEnd

; Recordings in the Videos folder are left alone.
Section "Uninstall"
  Delete "$INSTDIR\Zigframe.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Zigframe.lnk"
  DeleteRegKey HKCU "Software\Classes\.zigframe"
  DeleteRegKey HKCU "Software\Classes\.zipreel"
  DeleteRegKey HKCU "Software\Classes\Zigframe.Project"
  DeleteRegKey HKCU "${UN}"
SectionEnd
