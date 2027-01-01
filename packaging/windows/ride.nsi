!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.3.0"
!endif

Name "RIDE ${VERSION}"
OutFile "ride-${VERSION}-x86_64-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\RIDE"
InstallDirRegKey HKCU "Software\RIDE" "InstallDir"
RequestExecutionLevel user
Unicode True

!define MUI_ABORTWARNING
!define MUI_ICON "..\..\assets\ride-icon.ico"
!define MUI_UNICON "..\..\assets\ride-icon.ico"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\ride.exe"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "RIDE" SecMain
  SetOutPath "$INSTDIR"
  File "..\..\target\release\ride.exe"
  File "..\..\assets\ride-icon.ico"

  WriteRegStr HKCU "Software\RIDE" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE" "DisplayName" "RIDE"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE" "DisplayIcon" "$INSTDIR\ride-icon.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE" "Publisher" "RIDE Contributors"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE" "NoRepair" 1

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\RIDE"
  CreateShortcut "$SMPROGRAMS\RIDE\RIDE.lnk" "$INSTDIR\ride.exe" "" "$INSTDIR\ride-icon.ico" 0
  CreateShortcut "$SMPROGRAMS\RIDE\Uninstall RIDE.lnk" "$INSTDIR\Uninstall.exe"
  CreateShortcut "$DESKTOP\RIDE.lnk" "$INSTDIR\ride.exe" "" "$INSTDIR\ride-icon.ico" 0
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\RIDE.lnk"
  Delete "$SMPROGRAMS\RIDE\RIDE.lnk"
  Delete "$SMPROGRAMS\RIDE\Uninstall RIDE.lnk"
  RMDir "$SMPROGRAMS\RIDE"

  Delete "$INSTDIR\ride.exe"
  Delete "$INSTDIR\ride-icon.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RIDE"
  DeleteRegKey HKCU "Software\RIDE"
SectionEnd
