Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
Name "Orbit Newer"
!ifndef OUTPUT_FILE
!define OUTPUT_FILE "${__FILEDIR__}\..\target\Orbit-Newer-Setup.exe"
!endif
OutFile "${OUTPUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Orbit-Newer"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Icon "${__FILEDIR__}\..\..\src\assets\orbit.ico"
UninstallIcon "${__FILEDIR__}\..\..\src\assets\orbit.ico"
VIProductVersion "0.1.0.0"
VIAddVersionKey "ProductName" "Orbit Newer"
VIAddVersionKey "FileDescription" "Orbit Newer separate development build"
VIAddVersionKey "FileVersion" "0.1.0"
VIAddVersionKey "LegalCopyright" "Orbit contributors"
Var Auto
!define MUI_ABORTWARNING
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipAuto
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
Function .onInit
 SetShellVarContext current
 ${GetParameters} $0
 ${GetOptions} $0 "/AUTO" $Auto
 IfErrors 0 automatic
 StrCpy $Auto "0"
 Return
 automatic:
 StrCpy $Auto "1"
FunctionEnd
Function SkipAuto
 StrCmp $Auto "1" 0 +2
 Abort
FunctionEnd
Section "Orbit Newer"
 SetOutPath "$INSTDIR"
 File /oname=Orbit-Newer.exe "${__FILEDIR__}\..\target\debug\orbit-newer.exe"
 File /oname=Newer-Readme.md "${__FILEDIR__}\..\NEWER.md"
 File /oname=Newer-License.txt "${__FILEDIR__}\..\..\LICENSE"
 WriteUninstaller "$INSTDIR\Uninstall-Newer.exe"
 CreateDirectory "$SMPROGRAMS\Orbit Newer"
 CreateShortcut "$SMPROGRAMS\Orbit Newer\Orbit Newer.lnk" "$INSTDIR\Orbit-Newer.exe"
 CreateShortcut "$SMPROGRAMS\Orbit Newer\Uninstall Newer.lnk" "$INSTDIR\Uninstall-Newer.exe"
 CreateShortcut "$DESKTOP\Orbit Newer.lnk" "$INSTDIR\Orbit-Newer.exe"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OrbitNewer" "DisplayName" "Orbit Newer"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OrbitNewer" "DisplayVersion" "0.1.0"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OrbitNewer" "Publisher" "Orbit"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OrbitNewer" "InstallLocation" "$INSTDIR"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OrbitNewer" "UninstallString" '"$INSTDIR\Uninstall-Newer.exe"'
SectionEnd
Function .onInstSuccess
 StrCmp $Auto "1" 0 +3
 Sleep 1800
 Quit
FunctionEnd
Section "Uninstall"
 SetShellVarContext current
 Delete "$INSTDIR\Orbit-Newer.exe"
 Delete "$INSTDIR\Newer-Readme.md"
 Delete "$INSTDIR\Newer-License.txt"
 Delete "$INSTDIR\Uninstall-Newer.exe"
 RMDir "$INSTDIR"
 Delete "$DESKTOP\Orbit Newer.lnk"
 Delete "$SMPROGRAMS\Orbit Newer\Orbit Newer.lnk"
 Delete "$SMPROGRAMS\Orbit Newer\Uninstall Newer.lnk"
 RMDir "$SMPROGRAMS\Orbit Newer"
 DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OrbitNewer"
 ; The Newer profile and existing Orbit installation are deliberately preserved.
SectionEnd
