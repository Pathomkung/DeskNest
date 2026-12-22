Unicode true
!include "MUI2.nsh"
!ifndef APP_VERSION
  !define APP_VERSION "0.9.13"
!endif
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\DeskNest"
!define GROUP_MENU "Software\Classes\DesktopBackground\Shell\DeskNest.NewGroup"

Name "DeskNest"
OutFile "dist\DeskNest-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\DeskNest"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ICON "icons\icon.ico"
!define MUI_UNICON "icons\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\DeskNest.exe"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Thai"
!insertmacro MUI_LANGUAGE "English"

Section "DeskNest"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "dist\DeskNest.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortCut "$SMPROGRAMS\DeskNest.lnk" "$INSTDIR\DeskNest.exe"
  WriteRegStr HKCU "${GROUP_MENU}" "" "สร้างกลุ่มใหม่ (DeskNest)"
  WriteRegStr HKCU "${GROUP_MENU}" "Icon" '"$INSTDIR\DeskNest.exe",0'
  WriteRegStr HKCU "${GROUP_MENU}\command" "" '"$INSTDIR\DeskNest.exe" --new-group'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "DeskNest"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\DeskNest.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  ReadRegStr $0 HKCU "${GROUP_MENU}\command" ""
  StrCmp $0 '"$INSTDIR\DeskNest.exe" --new-group' 0 +2
  DeleteRegKey HKCU "${GROUP_MENU}"
  Delete "$SMPROGRAMS\DeskNest.lnk"
  Delete "$INSTDIR\DeskNest.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
