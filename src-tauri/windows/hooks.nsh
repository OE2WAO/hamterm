; Ergänzungen zum Installer von Tauri (`installerHooks` in tauri.conf.json).
;
; hamterm wird ohne Administratorrechte nur für den angemeldeten Benutzer
; installiert. Der Installer von Tauri lässt trotzdem jeden Ordner zu: In
; `Program Files` meldet er „Fehler beim Überschreiben der Datei“, und nach
; „Ignorieren“ bleiben Verknüpfung und Windows-Eintrag ohne Programm zurück.
; Darum hier: Ordner prüfen, bevor etwas eingetragen wird, und einen solchen
; toten Eintrag beim nächsten Start des Installers wegräumen.
;
; Tauri bindet diese Datei vor seinen eigenen Definitionen ein, darum stehen
; Name und Schlüssel hier ausgeschrieben.

!define HAMTERM_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\hamterm"
!define HAMTERM_DEFAULT_DIR "$LOCALAPPDATA\hamterm"
!ifndef HAMTERM_SILENT_ANSWER
  ; Ohne Fenster (/S) nicht eigenmächtig anderswo installieren.
  !define HAMTERM_SILENT_ANSWER IDNO
!endif

!define MUI_CUSTOMFUNCTION_GUIINIT HamtermGuiInit

; Zeigt der Windows-Eintrag auf ein fehlendes Deinstallationsprogramm, scheitert
; jedes Deinstallieren: Eintrag entfernen und wieder den üblichen Ordner
; vorschlagen. Fehlt das ganze Laufwerk (abgezogen), bleibt alles, wie es ist.
Function HamtermGuiInit
  Push $0
  Push $1
  ReadRegStr $0 HKCU "${HAMTERM_UNINSTKEY}" "UninstallString"
  StrCpy $1 $0 1
  ${If} $1 == '"'
    StrCpy $0 $0 -1 1
  ${EndIf}
  ${If} $0 != ""
  ${AndIfNot} ${FileExists} "$0"
    ${GetRoot} "$0" $1
    ${If} $1 != ""
    ${AndIf} ${FileExists} "$1\*.*"
      DeleteRegKey HKCU "${HAMTERM_UNINSTKEY}"
      ${IfNot} ${FileExists} "$INSTDIR\hamterm.exe"
        StrCpy $INSTDIR "${HAMTERM_DEFAULT_DIR}"
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $1
  Pop $0
FunctionEnd

; Legt auf den Stapel, ob sich in $INSTDIR schreiben lässt (1 oder 0).
Function HamtermCanWrite
  Push $0
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\hamterm-write-test.tmp" w
  ${If} ${Errors}
    StrCpy $0 0
  ${Else}
    FileClose $0
    Delete "$INSTDIR\hamterm-write-test.tmp"
    StrCpy $0 1
  ${EndIf}
  ClearErrors
  Exch $0
FunctionEnd

!macro NSIS_HOOK_PREINSTALL
  Call HamtermCanWrite
  Pop $0
  ${If} $0 = 0
  ${AndIf} $INSTDIR != "${HAMTERM_DEFAULT_DIR}"
    ${If} $LANGUAGE = 1031
      StrCpy $1 "In diesen Ordner kann hamterm nicht installiert werden, dort fehlen die Schreibrechte:$\r$\n$INSTDIR$\r$\n$\r$\nhamterm wird ohne Administratorrechte nur für dich installiert. Stattdessen diesen Ordner verwenden?$\r$\n${HAMTERM_DEFAULT_DIR}$\r$\n$\r$\n„Nein“ bricht die Installation ab."
    ${Else}
      StrCpy $1 "hamterm cannot be installed in this folder because you have no write permission there:$\r$\n$INSTDIR$\r$\n$\r$\nhamterm is installed for you only, without administrator rights. Use this folder instead?$\r$\n${HAMTERM_DEFAULT_DIR}$\r$\n$\r$\n$\"No$\" cancels the installation."
    ${EndIf}
    MessageBox MB_YESNO|MB_ICONEXCLAMATION "$1" /SD ${HAMTERM_SILENT_ANSWER} IDYES +2
    Abort
    StrCpy $INSTDIR "${HAMTERM_DEFAULT_DIR}"
    Call HamtermCanWrite
    Pop $0
  ${EndIf}
  ${If} $0 = 0
    ${If} $LANGUAGE = 1031
      StrCpy $1 "In diesen Ordner lässt sich nicht schreiben:$\r$\n$INSTDIR$\r$\n$\r$\nDie Installation wird abgebrochen."
    ${Else}
      StrCpy $1 "This folder cannot be written to:$\r$\n$INSTDIR$\r$\n$\r$\nThe installation will be cancelled."
    ${EndIf}
    MessageBox MB_OK|MB_ICONSTOP "$1" /SD IDOK
    Abort
  ${EndIf}
  SetOutPath $INSTDIR
!macroend
