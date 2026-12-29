; Reqora GPUI Windows installer (NSIS 3, Unicode, per-user, no admin required).
;
; Invoked by scripts/build-gpui-release.mjs:
;   makensis /DVERSION=0.0.4 /DSRCDIR=<staging dir> /DOUTFILE=<setup.exe> [/DWITH_RESOURCES=1] scripts/gpui-windows.nsi
; Optional overrides: /DICONFILE=<path to icon.ico>, /DWITH_RESOURCES=1 (bundle resources/)
;
; The stub installs Reqora-GPUI.exe to %LOCALAPPDATA%\Programs\Reqora GPUI,
; copies optional bundled resources (resources\*) next to it, creates Start
; Menu / Desktop shortcuts, registers an HKCU uninstall entry and writes an
; uninstaller. No MSI / WiX and no code signing (SmartScreen will warn).

Unicode true
RequestExecutionLevel user

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef SRCDIR
  !define SRCDIR "."
!endif
!ifndef OUTFILE
  !define OUTFILE "Reqora-GPUI-${VERSION}-x64-setup.exe"
!endif
!ifndef ICONFILE
  !define ICONFILE "${__FILEDIR__}/../src-tauri/icons/icon.ico"
!endif

!define APPNAME "Reqora GPUI"
!define APPEXE "Reqora-GPUI.exe"
!define PUBLISHER "Reqora"
!define APPID "ReqoraGPUI"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPID}"
!define STARTMENU_KEY "Software\Reqora\Reqora GPUI"

Name "${APPNAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Reqora GPUI"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"

!define MUI_ABORTWARNING
!define MUI_ICON "${ICONFILE}"
!define MUI_UNICON "${ICONFILE}"

!define MUI_STARTMENUPAGE_REGISTRY_ROOT "HKCU"
!define MUI_STARTMENUPAGE_REGISTRY_KEY "${STARTMENU_KEY}"
!define MUI_STARTMENUPAGE_REGISTRY_VALUENAME "StartMenuFolder"
!define MUI_STARTMENUPAGE_DEFAULTFOLDER "${APPNAME}"
Var StartMenuFolder

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_STARTMENU Application $StartMenuFolder
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Section "Reqora GPUI (required)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${SRCDIR}/Reqora-GPUI.exe"

  ; Bundle resources staged by scripts/stage-bundle-assets.mjs (MCP / skills /
  ; reqora-send). Optional: build-gpui-release.mjs passes /DWITH_RESOURCES=1
  ; only when a resources directory was staged (File is a compile-time command).
  !ifdef WITH_RESOURCES
    SetOutPath "$INSTDIR\resources"
    File /r "${SRCDIR}/resources/*.*"
    SetOutPath "$INSTDIR"
  !endif

  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Per-user Add/Remove Programs entry (matches the HKCU install scope).
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APPNAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APPEXE}"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"

  !insertmacro MUI_STARTMENU_WRITE_BEGIN Application
    CreateDirectory "$SMPROGRAMS\$StartMenuFolder"
    CreateShortCut "$SMPROGRAMS\$StartMenuFolder\${APPNAME}.lnk" "$INSTDIR\${APPEXE}" "" "$INSTDIR\${APPEXE}" 0
    CreateShortCut "$SMPROGRAMS\$StartMenuFolder\Uninstall ${APPNAME}.lnk" "$INSTDIR\uninstall.exe" "" "$INSTDIR\uninstall.exe" 0
    CreateShortCut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\${APPEXE}" "" "$INSTDIR\${APPEXE}" 0
  !insertmacro MUI_STARTMENU_WRITE_END
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\${APPNAME}.lnk"
  !insertmacro MUI_STARTMENU_GETFOLDER Application $StartMenuFolder
  Delete "$SMPROGRAMS\$StartMenuFolder\${APPNAME}.lnk"
  Delete "$SMPROGRAMS\$StartMenuFolder\Uninstall ${APPNAME}.lnk"
  RMDir "$SMPROGRAMS\$StartMenuFolder"

  Delete "$INSTDIR\${APPEXE}"
  RMDir /r "$INSTDIR\resources"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${STARTMENU_KEY}"
SectionEnd
