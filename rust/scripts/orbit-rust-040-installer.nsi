Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"

!define PRODUCT "Orbit"
!define INSTALL_FOLDER "Orbit"
!define APP_EXE_NAME "Orbit.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Orbit"
Name "${PRODUCT}"
Caption "${PRODUCT} Setup"
OutFile "${OUTPUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\${INSTALL_FOLDER}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
Icon "${__FILEDIR__}\..\..\src\assets\orbit.ico"
UninstallIcon "${__FILEDIR__}\..\..\src\assets\orbit.ico"
VIProductVersion "0.4.1.0"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "FileDescription" "${PRODUCT} Setup"
VIAddVersionKey "FileVersion" "0.4.1"
VIAddVersionKey "LegalCopyright" "Orbit contributors"

Var InstallNow
Var ShouldLaunch
Var LaunchBackground
Var RetryCount
!define MUI_ABORTWARNING
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenInstallingNow
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  SetShellVarContext current
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${INSTALL_FOLDER}"
  StrCpy $InstallNow "0"
  StrCpy $ShouldLaunch "0"
  StrCpy $LaunchBackground "0"
  ${GetParameters} $0
  ${GetOptions} $0 "/INSTALLNOW" $1
  IfErrors +3
    StrCpy $InstallNow "1"
    SetAutoClose true
  ${GetOptions} $0 "/LAUNCH" $1
  IfErrors +2
    StrCpy $ShouldLaunch "1"
  ${GetOptions} $0 "/BACKGROUND" $1
  IfErrors +2
    StrCpy $LaunchBackground "1"
  ; Electron's electron-updater invokes NSIS silently (/S) during quitAndInstall.
  IfSilent 0 +4
    ${GetOptions} $0 "/NOLAUNCH" $1
    IfErrors 0 +2
      StrCpy $ShouldLaunch "1"
FunctionEnd

Function SkipWhenInstallingNow
  StrCmp $InstallNow "1" 0 +2
    Abort
FunctionEnd

Section "${PRODUCT}"
  SetOutPath "$INSTDIR"
  DetailPrint "Installing ${PRODUCT} for this Windows user."
  ; Save a rollback copy of the existing binary before replacing it.
  IfFileExists "$INSTDIR\${APP_EXE_NAME}" 0 install_files
    CreateDirectory "$INSTDIR\rollback"
    CopyFiles /SILENT "$INSTDIR\${APP_EXE_NAME}" "$INSTDIR\rollback\${APP_EXE_NAME}.prev"
  ; Wait up to 10 seconds if a previous Orbit process is still releasing its executable handle.
  StrCpy $RetryCount 0
  wait_unlock:
    ClearErrors
    Rename "$INSTDIR\${APP_EXE_NAME}" "$INSTDIR\${APP_EXE_NAME}.replacing"
    IfErrors 0 rename_done
    IntOp $RetryCount $RetryCount + 1
    IntCmp $RetryCount 40 app_locked 0 app_locked
    Sleep 250
    Goto wait_unlock
  app_locked:
    SetErrorLevel 1
    Abort "Close Orbit from its tray menu, then run Setup again."
  rename_done:
    Delete "$INSTDIR\${APP_EXE_NAME}.replacing"
  after_app_unlock:
  ; Retire leftover Electron runtime & conflicting uninstaller when upgrading in-place in $INSTDIR.
  IfFileExists "$INSTDIR\Uninstall Orbit.exe" cleanup_legacy_electron
  IfFileExists "$INSTDIR\resources\app.asar" cleanup_legacy_electron
  Goto helper_unlock
  cleanup_legacy_electron:
    Delete "$INSTDIR\Uninstall Orbit.exe"
    Delete "$INSTDIR\Uninstall Orbit 0.3.0.exe"
    RMDir /r "$INSTDIR\resources"
    RMDir /r "$INSTDIR\locales"
    RMDir /r "$INSTDIR\swiftshader"
    Delete "$INSTDIR\chrome_100_percent.pak"
    Delete "$INSTDIR\chrome_200_percent.pak"
    Delete "$INSTDIR\resources.pak"
    Delete "$INSTDIR\d3dcompiler_47.dll"
    Delete "$INSTDIR\ffmpeg.dll"
    Delete "$INSTDIR\icudtl.dat"
    Delete "$INSTDIR\libEGL.dll"
    Delete "$INSTDIR\libGLESv2.dll"
    Delete "$INSTDIR\snapshot_blob.bin"
    Delete "$INSTDIR\v8_context_snapshot.bin"
    Delete "$INSTDIR\vk_swiftshader.dll"
    Delete "$INSTDIR\vk_swiftshader_icd.json"
    Delete "$INSTDIR\vulkan-1.dll"
    Delete "$INSTDIR\LICENSE.electron.txt"
    Delete "$INSTDIR\LICENSES.chromium.html"
  helper_unlock:
    ; Wait briefly if Discord or VR helper binaries are still exiting before overwriting them.
    IfFileExists "$INSTDIR\discord\orbit-discord.exe" 0 vr_unlock
      StrCpy $RetryCount 0
      wait_discord:
        ClearErrors
        Rename "$INSTDIR\discord\orbit-discord.exe" "$INSTDIR\discord\orbit-discord.exe.replacing"
        IfErrors 0 discord_renamed
        IntOp $RetryCount $RetryCount + 1
        IntCmp $RetryCount 16 vr_unlock 0 vr_unlock
        Sleep 250
        Goto wait_discord
      discord_renamed:
        Delete "$INSTDIR\discord\orbit-discord.exe.replacing"
    vr_unlock:
    IfFileExists "$INSTDIR\vr\OrbitVR.exe" 0 install_files
      StrCpy $RetryCount 0
      wait_vr:
        ClearErrors
        Rename "$INSTDIR\vr\OrbitVR.exe" "$INSTDIR\vr\OrbitVR.exe.replacing"
        IfErrors 0 vr_renamed
        IntOp $RetryCount $RetryCount + 1
        IntCmp $RetryCount 16 install_files 0 install_files
        Sleep 250
        Goto wait_vr
      vr_renamed:
        Delete "$INSTDIR\vr\OrbitVR.exe.replacing"
  install_files:
  File /oname=${APP_EXE_NAME} "${APP_FILE}"
  File /oname=LICENSE.txt "${LICENSE_FILE}"
  File /oname=THIRD-PARTY-CAPTURE.txt "${__FILEDIR__}\..\THIRD-PARTY-CAPTURE.txt"
  !ifdef DISCORD_DIR
    SetOutPath "$INSTDIR\discord"
    File "${DISCORD_DIR}\orbit-discord.exe"
    File "${DISCORD_DIR}\discord_partner_sdk.dll"
    File "${DISCORD_DIR}\integration.json"
    File "${DISCORD_DIR}\Discord-LICENSE-NOTICES.txt"
    File "${DISCORD_DIR}\JSON-LICENSE.txt"
    SetOutPath "$INSTDIR"
  !endif
  !ifdef VR_DIR
    SetOutPath "$INSTDIR\vr"
    File "${VR_DIR}\OrbitVR.exe"
    File "${VR_DIR}\openvr_api.dll"
    File "${VR_DIR}\OPENVR-LICENSE.txt"
    File "${VR_DIR}\orbit.png"
    SetOutPath "$INSTDIR"
  !endif
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${APP_EXE_NAME}"
  CreateShortcut "$DESKTOP\${PRODUCT}.lnk" "$INSTDIR\${APP_EXE_NAME}"
  ; Clean up previous Orbit Rust (0.4.0) preview shortcuts when promoting to Orbit.
  Delete "$SMPROGRAMS\Orbit Rust (0.4.0).lnk"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "0.4.1"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Orbit"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Function .onInstSuccess
  StrCmp $InstallNow "1" 0 check_launch
    Sleep 1500
    Quit
  check_launch:
  StrCmp $ShouldLaunch "1" 0 done_success
    StrCmp $LaunchBackground "1" 0 launch_visible
      Exec '"$INSTDIR\${APP_EXE_NAME}" --updated --background'
      Goto done_success
    launch_visible:
      Exec '"$INSTDIR\${APP_EXE_NAME}" --updated'
  done_success:
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$DESKTOP\${PRODUCT}.lnk"
  Delete "$INSTDIR\${APP_EXE_NAME}"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-CAPTURE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$INSTDIR\discord\orbit-discord.exe"
  Delete "$INSTDIR\discord\discord_partner_sdk.dll"
  Delete "$INSTDIR\discord\integration.json"
  Delete "$INSTDIR\discord\Discord-LICENSE-NOTICES.txt"
  Delete "$INSTDIR\discord\JSON-LICENSE.txt"
  RMDir "$INSTDIR\discord"
  Delete "$INSTDIR\vr\OrbitVR.exe"
  Delete "$INSTDIR\vr\openvr_api.dll"
  Delete "$INSTDIR\vr\OPENVR-LICENSE.txt"
  Delete "$INSTDIR\vr\orbit.png"
  RMDir "$INSTDIR\vr"
  Delete "$INSTDIR\rollback\${APP_EXE_NAME}.prev"
  RMDir "$INSTDIR\rollback"
  RMDir "$INSTDIR"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Orbit"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "OrbitRust040"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "io.github.tkokero.orbit"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "electron.app.Orbit"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
