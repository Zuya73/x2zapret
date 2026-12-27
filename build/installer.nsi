Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "WinVer.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"
!include "..\artifacts\version.nsh"

!ifndef PUBLISH_DIR
  !define PUBLISH_DIR "..\artifacts\x2zapret"
!endif
Name "x2zapret"
Caption "x2zapret ${APP_VERSION}"
OutFile "..\artifacts\x2zapret-Setup-${APP_VERSION}-x64.exe"
InstallDir "$PROGRAMFILES64\x2zapret"
InstallDirRegKey HKLM "Software\Z-zapret" "InstallDir"
RequestExecutionLevel admin
ManifestDPIAware true
SetCompressor /SOLID lzma
SetFont "Segoe UI" 9
BrandingText "X2AIR · x2zapret ${APP_VERSION}"
InstallColors F4F4F4 141414
InstProgressFlags smooth colored
VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName" "x2zapret"
VIAddVersionKey "FileDescription" "x2zapret Windows installer"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "LegalCopyright" "2026 Zuya73. Third-party copyrights retained."
!define MUI_ICON "..\src\Zapret.Desktop\Assets\app.ico"
!define MUI_UNICON "..\src\Zapret.Desktop\Assets\app.ico"
!define MUI_BGCOLOR "101010"
!define MUI_TEXTCOLOR "F4F4F4"
!define MUI_DIRECTORYPAGE_BGCOLOR "191919"
!define MUI_DIRECTORYPAGE_TEXTCOLOR "${MUI_TEXTCOLOR}"
!define MUI_CUSTOMFUNCTION_GUIINIT X2WizardTheme
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.X2WizardTheme
!define X2_ACCENT "F4F4F4"
!define X2_MUTED "B8B8B8"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "branding\header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "branding\rail.bmp"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\x2zapret.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(X2Launch)"
!define MUI_WELCOMEPAGE_TITLE "$(X2WelcomeTitle)"
!define MUI_WELCOMEPAGE_TEXT "$(X2WelcomeText)"
!define MUI_FINISHPAGE_TITLE "$(X2FinishTitle)"
!define MUI_FINISHPAGE_TEXT "$(X2FinishText)"
!define MUI_PAGE_CUSTOMFUNCTION_SHOW X2WelcomeTheme
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_SHOW X2LicenseTheme
!insertmacro MUI_PAGE_LICENSE "..\LICENSE.txt"
!define MUI_PAGE_CUSTOMFUNCTION_SHOW X2DirectoryTheme
!define MUI_DIRECTORYPAGE_TEXT_TOP "$(X2FolderBody)"
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_CUSTOMFUNCTION_SHOW X2ProgressTheme
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_SHOW X2FinishTheme
!insertmacro MUI_PAGE_FINISH
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.X2ConfirmTheme
!define MUI_UNCONFIRMPAGE_TEXT_TOP "$(X2RemoveText)"
!insertmacro MUI_UNPAGE_CONFIRM
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.X2ProgressTheme
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "English"

LangString X2WelcomeTitle ${LANG_RUSSIAN} "Установка x2zapret"
LangString X2WelcomeTitle ${LANG_ENGLISH} "Install x2zapret"
LangString X2WelcomeText ${LANG_RUSSIAN} "Windows 10 и 11 · x64 · Версия ${APP_VERSION}$\r$\n$\r$\nМастер установит x2zapret и создаст ярлыки на рабочем столе и в меню «Пуск».$\r$\n$\r$\nВы сможете подобрать профиль подключения и проверить доступ к сервисам."
LangString X2WelcomeText ${LANG_ENGLISH} "Windows 10 and 11 · x64 · Version ${APP_VERSION}$\r$\n$\r$\nSetup will install x2zapret and create shortcuts on the desktop and in the Start menu.$\r$\n$\r$\nYou can then choose a connection profile and test access to services."
LangString X2UpgradeTitle ${LANG_RUSSIAN} "Обновление x2zapret"
LangString X2UpgradeTitle ${LANG_ENGLISH} "Update x2zapret"
LangString X2UpgradeText ${LANG_RUSSIAN} "Новая версия ${APP_VERSION}$\r$\n$\r$\nВаши настройки и списки сохранятся. Если включено фоновое подключение, оно может ненадолго прерваться.$\r$\n$\r$\nЧтобы обновить программу в той же папке, оставьте предложенный путь."
LangString X2UpgradeText ${LANG_ENGLISH} "New version ${APP_VERSION}$\r$\n$\r$\nYour settings and lists will be kept. The background connection may pause briefly.$\r$\n$\r$\nKeep the suggested folder to update the existing installation."
LangString X2FolderBody ${LANG_RUSSIAN} "Выберите папку для установки x2zapret. Настройки и списки хранятся отдельно."
LangString X2FolderBody ${LANG_ENGLISH} "Choose where to install x2zapret. Settings and lists are stored separately."
LangString X2FinishTitle ${LANG_RUSSIAN} "Установка завершена"
LangString X2FinishTitle ${LANG_ENGLISH} "Installation complete"
LangString X2FinishText ${LANG_RUSSIAN} "x2zapret ${APP_VERSION} установлен.$\r$\n$\r$\nЕсли запускаете программу впервые, откройте «Автоподбор» и нажмите «Начать проверку»."
LangString X2FinishText ${LANG_ENGLISH} "x2zapret ${APP_VERSION} is installed.$\r$\n$\r$\nOn first launch, open «Автоподбор» and select «Начать проверку» to test connection profiles."
LangString X2Launch ${LANG_RUSSIAN} "Открыть x2zapret"
LangString X2Launch ${LANG_ENGLISH} "Open x2zapret"
LangString X2RemoveText ${LANG_RUSSIAN} "Мастер удалит файлы программы и ярлыки x2zapret. Настройки и пользовательские списки останутся на компьютере."
LangString X2RemoveText ${LANG_ENGLISH} "Setup will remove the application files and shortcuts. Your settings and custom lists will stay on this computer."
LangString X2Prepare ${LANG_RUSSIAN} "Подготовка к установке…"
LangString X2Prepare ${LANG_ENGLISH} "Preparing installation…"
LangString X2Copy ${LANG_RUSSIAN} "Копирование файлов x2zapret…"
LangString X2Copy ${LANG_ENGLISH} "Copying x2zapret files…"
LangString X2Startup ${LANG_RUSSIAN} "Проверка фонового подключения и автозапуска…"
LangString X2Startup ${LANG_ENGLISH} "Checking background connection and startup…"
LangString X2Shortcuts ${LANG_RUSSIAN} "Создание ярлыков…"
LangString X2Shortcuts ${LANG_ENGLISH} "Creating shortcuts…"

!macro WizardTheme PREFIX
Function ${PREFIX}X2WizardTheme
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 20, *i 1, i 4) i.r0'
  ${If} $0 != 0
    System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 19, *i 1, i 4)'
  ${EndIf}
  ; Windows 11 supports explicit border and caption colors.
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 34, *i 0x002E2E2E, i 4)'
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 35, *i 0x00101010, i 4)'
  SetCtlColors $HWNDPARENT "" "${MUI_BGCOLOR}"
  SetCtlColors $mui.Branding.Background "${X2_MUTED}" "${MUI_BGCOLOR}"
  SetCtlColors $mui.Branding.Text "${X2_MUTED}" "${MUI_BGCOLOR}"
  SetCtlColors $mui.Header.Text "${X2_ACCENT}" "${MUI_BGCOLOR}"
  SetCtlColors $mui.Header.SubText "${X2_MUTED}" "${MUI_BGCOLOR}"
FunctionEnd
!macroend
!insertmacro WizardTheme ""
!insertmacro WizardTheme "un."

Function X2WelcomeTheme
  SetCtlColors $mui.WelcomePage.Title "${X2_ACCENT}" "${MUI_BGCOLOR}"
  ReadRegStr $0 HKLM "Software\Z-zapret" "InstallDir"
  ${If} $0 != ""
    ${If} ${FileExists} "$0\x2zapret.exe"
    ${OrIf} ${FileExists} "$0\Z-zapret.exe"
      ${NSD_SetText} $mui.WelcomePage.Title "$(X2UpgradeTitle)"
      ${NSD_SetText} $mui.WelcomePage.Text "$(X2UpgradeText)"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.X2ConfirmTheme
  SetCtlColors $mui.UnConfirmPage "" "${MUI_BGCOLOR}"
  SetCtlColors $mui.UnConfirmPage.Text "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
  SetCtlColors $mui.UnConfirmPage.DirectoryText "${X2_MUTED}" "${MUI_BGCOLOR}"
  SetCtlColors $mui.UnConfirmPage.Directory "${MUI_TEXTCOLOR}" "${MUI_DIRECTORYPAGE_BGCOLOR}"
FunctionEnd

Function X2LicenseTheme
  SetCtlColors $mui.LicensePage "" "${MUI_BGCOLOR}"
  SetCtlColors $mui.LicensePage.TopText "${X2_MUTED}" "${MUI_BGCOLOR}"
  SetCtlColors $mui.LicensePage.Text "${X2_MUTED}" "${MUI_BGCOLOR}"
  SendMessage $mui.LicensePage.LicenseText ${EM_SETBKGNDCOLOR} 0 0x00191919
  ; CHARFORMATW with CFM_COLOR applies to the complete read-only license text.
  System::Alloc 92
  Pop $0
  System::Call '*$0(i 92, i 0x40000000, i 0, i 0, i 0, i 0x00F4F4F4)'
  SendMessage $mui.LicensePage.LicenseText 0x0444 4 $0
  System::Free $0
FunctionEnd

Function X2DirectoryTheme
  SetCtlColors $mui.DirectoryPage "" "${MUI_BGCOLOR}"
  SetCtlColors $mui.DirectoryPage.Text "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
  ShowWindow $mui.DirectoryPage.DirectoryBox ${SW_HIDE}
  SetCtlColors $mui.DirectoryPage.SpaceRequired "${X2_MUTED}" "${MUI_BGCOLOR}"
  SetCtlColors $mui.DirectoryPage.SpaceAvailable "${X2_MUTED}" "${MUI_BGCOLOR}"
FunctionEnd

Function X2FinishTheme
  SetCtlColors $mui.FinishPage.Title "${X2_ACCENT}" "${MUI_BGCOLOR}"
  ; The themed checkbox paints its label with the system foreground instead of SetCtlColors.
  System::Call 'uxtheme::SetWindowTheme(p $mui.FinishPage.Run, w " ", w " ")'
FunctionEnd

!macro ProgressTheme PREFIX
Function ${PREFIX}X2ProgressTheme
  SetCtlColors $mui.InstFilesPage "" "${MUI_BGCOLOR}"
  SetCtlColors $mui.InstFilesPage.Text "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
  System::Call 'uxtheme::SetWindowTheme(p $mui.InstFilesPage.ProgressBar, w "", w "")'
  SendMessage $mui.InstFilesPage.ProgressBar ${PBM_SETBARCOLOR} 0 0x00F4F4F4
  SendMessage $mui.InstFilesPage.ProgressBar 0x2001 0 0x00272727
FunctionEnd
!macroend
!insertmacro ProgressTheme ""
!insertmacro ProgressTheme "un."

Var ResumeService

Function CaptureServiceState
  StrCpy $ResumeService ""
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\zapret" "ZZapretOwner"
  ${If} $0 != "Z-zapret.Desktop"
    Return
  ${EndIf}
  System::Call 'advapi32::OpenSCManagerW(p 0, p 0, i 1) p.r3'
  ${If} $3 != 0
    System::Call 'advapi32::OpenServiceW(p r3, w "zapret", i 4) p.r4'
    ${If} $4 != 0
      System::Call '*(i 0, i 0, i 0, i 0, i 0, i 0, i 0) p.r5'
      System::Call 'advapi32::QueryServiceStatus(p r4, p r5) i.r6'
      ${If} $6 != 0
        System::Call '*$5(i, i.r6)'
        ${If} $6 == 4
          StrCpy $ResumeService " --resume-service-after-update"
        ${EndIf}
      ${EndIf}
      System::Free $5
      System::Call 'advapi32::CloseServiceHandle(p r4)'
    ${EndIf}
    System::Call 'advapi32::CloseServiceHandle(p r3)'
  ${EndIf}
FunctionEnd

!macro RequireClosed
  System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Global\Z-zapret.Desktop") p.r0'
  ${If} $0 != 0
    System::Call 'kernel32::CloseHandle(p r0)'
    MessageBox MB_OK|MB_ICONEXCLAMATION "Нажмите правой кнопкой на значок x2zapret рядом с часами, выберите «Выход» и повторите установку или удаление." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
!macroend

Function WaitForUpdatingProcess
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATEPID=" $1
  ${IfNot} ${Errors}
    IntOp $1 $1 + 0
    ${If} $1 > 0
      System::Call 'kernel32::OpenProcess(i 0x100000, i 0, i r1) p.r2'
      ${If} $2 != 0
        System::Call 'kernel32::WaitForSingleObject(p r2, i 60000) i.r3'
        System::Call 'kernel32::CloseHandle(p r2)'
        ${If} $3 != 0
          MessageBox MB_OK|MB_ICONSTOP "Закройте x2zapret перед обновлением и повторите установку." /SD IDOK
          SetErrorLevel 6
          Abort
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "Требуется 64-разрядная Windows 10 или 11." /SD IDOK
    Abort
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "Требуется Windows 10 или Windows 11." /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  Call WaitForUpdatingProcess
  !insertmacro RequireClosed
FunctionEnd

Function PrepareUpgrade
  !insertmacro RequireClosed
  Call CaptureServiceState
  ReadRegStr $0 HKLM "Software\Z-zapret" "InstallDir"
  StrCmp $0 "" ready
  StrCpy $2 "$0\x2zapret.exe"
  IfFileExists "$2" maintenance
  StrCpy $2 "$0\Z-zapret.exe"
  IfFileExists "$2" 0 ready
  maintenance:
  ClearErrors
  ExecWait '"$2" --stop-service-for-update' $1
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "Не удалось подготовить x2zapret к обновлению. Полностью закройте программу через значок рядом с часами и повторите установку." /SD IDOK
    SetErrorLevel 3
    Abort
  ${EndIf}
  ${If} $1 != 0
    MessageBox MB_OK|MB_ICONSTOP "Не удалось остановить службу x2zapret. Остановите её перед обновлением." /SD IDOK
    SetErrorLevel 3
    Abort
  ${EndIf}
  ready:
FunctionEnd

; Only a same-directory upgrade of an installed x2zapret has an existing payload.
; The temporary directory is owned by this invocation and cleaned up by NSIS.
Var HasSnapshot
Var RollbackErrors
!macro X2Snapshot Relative Index
  ${If} ${FileExists} "$INSTDIR\${Relative}"
    System::Call 'kernel32::CopyFileW(w "$INSTDIR\${Relative}", w "$PLUGINSDIR\old-${Index}", i 1) i.r7'
    StrCmp $7 0 snapshot_failed
  ${EndIf}
!macroend

!macro X2Restore Relative Index
  ${If} ${FileExists} "$PLUGINSDIR\old-${Index}"
    System::Call 'kernel32::CopyFileW(w "$PLUGINSDIR\old-${Index}", w "$INSTDIR\${Relative}", i 0) i.r7'
    StrCmp $7 0 0 +2
    StrCpy $RollbackErrors 1
  ${EndIf}
!macroend

Function SnapshotInstalled
  ReadRegStr $0 HKLM "Software\Z-zapret" "InstallDir"
  StrCmp $0 "$INSTDIR" 0 done
  IfFileExists "$INSTDIR\x2zapret.exe" 0 done
  InitPluginsDir
  !include "..\artifacts\snapshot-files.nsh"
  StrCpy $HasSnapshot prepared
  Return
  snapshot_failed:
    MessageBox MB_OK|MB_ICONSTOP "Не удалось создать временную копию установленной версии. Проверьте свободное место и доступ к файлам." /SD IDOK
    SetErrorLevel 7
    Abort
  done:
FunctionEnd

Function .onInstFailed
  StrCmp $HasSnapshot 1 0 done
  StrCpy $RollbackErrors 0
  !include "..\artifacts\restore-files.nsh"
  ${If} $RollbackErrors == 1
    MessageBox MB_OK|MB_ICONSTOP "Часть файлов не удалось восстановить. Повторите установку после закрытия приложения." /SD IDOK
  ${Else}
    MessageBox MB_OK|MB_ICONINFORMATION "Прежние файлы приложения восстановлены. Проверьте автозапуск и фоновое подключение после запуска клиента." /SD IDOK
  ${EndIf}
  done:
FunctionEnd

Section "x2zapret" Main
  SetRegView 64
  SetShellVarContext all
  DetailPrint "$(X2Prepare)"
  Call SnapshotInstalled
  Call PrepareUpgrade
  ${If} $HasSnapshot == "prepared"
    StrCpy $HasSnapshot 1
  ${EndIf}
  DetailPrint "$(X2Copy)"
  SetDetailsPrint listonly
  ClearErrors
  SetOutPath "$INSTDIR"
  File /r "${PUBLISH_DIR}\*"
  IfErrors 0 +3
  SetErrorLevel 8
  Abort
  SetDetailsPrint both
  DetailPrint "$(X2Startup)"
  ClearErrors
  ExecWait '"$INSTDIR\x2zapret.exe" --refresh-startup$ResumeService' $0
  ${If} ${Errors}
    SetErrorLevel 5
    Abort
  ${EndIf}
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "Не удалось обновить фоновое подключение или настройки автозапуска. Откройте x2zapret или проверьте журнал обслуживания." /SD IDOK
    SetErrorLevel 5
    Abort
  ${EndIf}
  StrCpy $HasSnapshot 0
  !include "..\artifacts\upgrade-cleanup.nsh"
  ; Known files and shortcuts from the former product name only.
  Delete "$INSTDIR\Z-zapret.exe"
  Delete "$INSTDIR\Z-zapret.dll"
  Delete "$INSTDIR\Z-zapret.deps.json"
  Delete "$INSTDIR\Z-zapret.runtimeconfig.json"
  Delete "$DESKTOP\Z-zapret.lnk"
  Delete "$SMPROGRAMS\Z-zapret\Z-zapret.lnk"
  RMDir "$SMPROGRAMS\Z-zapret"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  DetailPrint "$(X2Shortcuts)"
  SetDetailsPrint listonly
  CreateDirectory "$SMPROGRAMS\x2zapret"
  CreateShortcut "$SMPROGRAMS\x2zapret\x2zapret.lnk" "$INSTDIR\x2zapret.exe"
  CreateShortcut "$DESKTOP\x2zapret.lnk" "$INSTDIR\x2zapret.exe"
  WriteRegStr HKLM "Software\Z-zapret" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "DisplayName" "x2zapret"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "Publisher" "Zuya73"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "URLInfoAbout" "https://github.com/Zuya73/x2zapret"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "DisplayIcon" "$INSTDIR\x2zapret.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "QuietUninstallString" '$\"$INSTDIR\Uninstall.exe$\" /S'
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret" "NoRepair" 1
  SetDetailsPrint both
SectionEnd

Function un.onInit
  SetRegView 64
  !insertmacro RequireClosed
FunctionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext all
  ClearErrors
  ExecWait '"$INSTDIR\x2zapret.exe" --uninstall-service' $0
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "Не удалось запустить обслуживание x2zapret. Файлы приложения сохранены." /SD IDOK
    SetErrorLevel 4
    Abort
  ${EndIf}
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "Не удалось отключить службу или восстановить hosts. Проверьте журнал x2zapret и повторите удаление." /SD IDOK
    SetErrorLevel 4
    Abort
  ${EndIf}
  ; Remove only files shipped by this build, preserving unrelated user files.
  !include "..\artifacts\uninstall-files.nsh"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\x2zapret.lnk"
  Delete "$SMPROGRAMS\x2zapret\x2zapret.lnk"
  RMDir "$SMPROGRAMS\x2zapret"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Z-zapret"
  DeleteRegKey HKLM "Software\Z-zapret"
SectionEnd
