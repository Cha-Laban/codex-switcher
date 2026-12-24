Unicode true
!include "MUI2.nsh"
!define MUI_ICON "switcher.ico"
!define MUI_UNICON "switcher.ico"
Name "Codex Switcher"
OutFile "CodexSwitcher-x64-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\CodexSwitcher"
RequestExecutionLevel user
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\codex-switcher.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Section
  IfFileExists "$INSTDIR\codex-switcher.exe" 0 install
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher" "DisplayVersion"
  StrCmp $0 "" install
  ExecWait '"$INSTDIR\codex-switcher.exe" --exit-for-update' $1
  IntCmp $1 0 install
  MessageBox MB_ICONSTOP "请先退出正在运行的 Codex Switcher，再重新安装。" /SD IDOK
  SetErrorLevel 1
  Abort
  install:
  SetOutPath "$INSTDIR"
  ; The single-instance lock can be released before Windows unmaps the executable.
  StrCpy $2 20
  SetOverwrite try
  retry_exe:
  ClearErrors
  File "target\x86_64-pc-windows-msvc\release\codex-switcher.exe"
  IfErrors 0 installed_exe
  Sleep 250
  IntOp $2 $2 - 1
  IntCmp $2 0 failed_exe failed_exe retry_exe
  failed_exe:
  MessageBox MB_ICONSTOP "无法更新 Codex Switcher，请退出应用后重试。" /SD IDOK
  SetErrorLevel 2
  Abort
  installed_exe:
  SetOverwrite on
  WriteUninstaller "$INSTDIR\uninstall.exe"
  Delete "$INSTDIR\switcher-arrows.ico"
  Delete "$INSTDIR\switcher-terminal.ico"
  File "/oname=switcher-outline.ico" "switcher.ico"
  CreateShortcut "$SMPROGRAMS\Codex Switcher.lnk" "$INSTDIR\codex-switcher.exe" "" "$INSTDIR\switcher-outline.ico" 0
  CreateShortcut "$DESKTOP\Codex Switcher.lnk" "$INSTDIR\codex-switcher.exe" "" "$INSTDIR\switcher-outline.ico" 0
  System::Call 'shell32::SHChangeNotify(i 0x2000, i 0x5, w "$INSTDIR\codex-switcher.exe", p 0)'
  System::Call 'shell32::SHChangeNotify(i 0x2000, i 0x5, w "$DESKTOP\Codex Switcher.lnk", p 0)'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher" "DisplayVersion" "1.0.0"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher" "DisplayIcon" "$INSTDIR\codex-switcher.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher" "DisplayName" "Codex Switcher"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher" "UninstallString" '"$INSTDIR\uninstall.exe"'
SectionEnd

Section "Uninstall"
  ExecWait '"$INSTDIR\codex-switcher.exe" --exit-for-update'
  Delete "$DESKTOP\Codex Switcher.lnk"
  Delete "$SMPROGRAMS\Codex Switcher.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "CodexSwitcher"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher"
  Delete "$INSTDIR\codex-switcher.exe"
  Delete "$INSTDIR\switcher-outline.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
