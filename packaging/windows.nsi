; Per-user installer: no administrator rights needed.
Unicode true
Target amd64-unicode
SetCompressor /SOLID lzma
!include "MUI2.nsh"
Name "Zipreel"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Zipreel"
RequestExecutionLevel user
!define MUI_ICON "zipreel.ico"
!define MUI_UNICON "zipreel.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Zipreel.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!define UN "Software\Microsoft\Windows\CurrentVersion\Uninstall\Zipreel"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Zipreel"
VIAddVersionKey "FileDescription" "Zipreel setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPL-3.0-or-later"

Section
  SetOutPath "$INSTDIR"
  ClearErrors
  File "/oname=Zipreel.exe" "${EXE}"
  IfErrors 0 +3
    MessageBox MB_OK|MB_ICONEXCLAMATION "Zipreel is still open. Close it and run the setup again." /SD IDOK
    Abort
  File "/oname=LICENSE.txt" "../LICENSE"
  File "/oname=THIRD-PARTY.txt" "../THIRD-PARTY.md"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Zipreel.lnk" "$INSTDIR\Zipreel.exe"
  WriteRegStr HKCU "Software\Classes\.zipreel" "" "Zipreel.Project"
  WriteRegStr HKCU "Software\Classes\Zipreel.Project" "" "Zipreel project"
  WriteRegStr HKCU "Software\Classes\Zipreel.Project\DefaultIcon" "" "$INSTDIR\Zipreel.exe,0"
  WriteRegStr HKCU "Software\Classes\Zipreel.Project\shell\open\command" "" '"$INSTDIR\Zipreel.exe" "%1"'
  WriteRegStr HKCU "${UN}" "DisplayName" "Zipreel"
  WriteRegStr HKCU "${UN}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UN}" "DisplayIcon" "$INSTDIR\Zipreel.exe"
  WriteRegStr HKCU "${UN}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UN}" "NoModify" 1
  WriteRegDWORD HKCU "${UN}" "NoRepair" 1
SectionEnd

; Recordings in the Videos folder are left alone.
Section "Uninstall"
  Delete "$INSTDIR\Zipreel.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Zipreel.lnk"
  DeleteRegKey HKCU "Software\Classes\.zipreel"
  DeleteRegKey HKCU "Software\Classes\Zipreel.Project"
  DeleteRegKey HKCU "${UN}"
SectionEnd
