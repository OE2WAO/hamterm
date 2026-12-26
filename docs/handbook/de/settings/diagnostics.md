# Diagnose

Wenn etwas nicht funktioniert, helfen dir zuerst die Abschnitte „Häufige Probleme“ in diesem Handbuch und die [Fehlersuche für Ports](../ports/troubleshooting). Kommst du damit nicht weiter, sammelst du hier die Angaben für eine Fehlermeldung.

![Diagnose](/shots/de/diagnostics.png)

## Fehler melden {#report}

1. Öffne **[[nav_settings]] › [[set_program]] › [[set_diagnostics]]**.
2. Stelle **[[dg_level]]** auf **[[dg_level_debug]]**.
3. Mache noch einmal, was nicht funktioniert.
4. Klicke auf **[[dg_package_btn]]** und speichere die Datei.
5. Stelle die Stufe wieder auf **[[dg_level_info]]**.
6. Öffne **[[set_about]]** und klicke bei „[[ab_issues]]“ auf **[[ab_issues_val]]**. Dafür brauchst du ein Konto bei GitHub.

Schreibe dazu, was du getan hast, was du erwartet hast und was stattdessen passiert ist. Die Version steht ebenfalls unter **[[set_about]]**.

## Was ist im Diagnosepaket?

Protokolle, Absturzberichte, deine Einstellungen und Angaben zum Betriebssystem. Deinen Benutzernamen am Rechner ersetzt hamterm.

Nicht enthalten sind Passwörter, Kontakte, Logbuch, Mails und Sicherungen.

::: warning Vor dem Veröffentlichen ansehen
In den Einstellungen und Protokollen stehen zum Beispiel dein Rufzeichen, dein Standort und die Adressen deiner Ports. Eine Meldung auf GitHub kann jeder lesen, samt angehängter Dateien. Öffne die ZIP-Datei und sieh nach, ob du alles davon zeigen willst.
:::

## Mitschnitt

Ein Mitschnitt zeichnet den ganzen Funkverkehr auf. Er hilft, wenn eine Verbindung zu einer bestimmten Station nicht klappt.

1. Klicke auf **[[dg_capture_start]]**.
2. Wiederhole die Verbindung.
3. Klicke auf **[[dg_capture_stop]]**.

Es ist derselbe Mitschnitt wie der Knopf **[[mon_capture]]** im [Monitor](../monitor/). Mit **[[dg_include_captures]]** kommt er ins Diagnosepaket.

**Schalte das nur ein, wenn der Mitschnitt gebraucht wird.** Er enthält auch Nachrichten anderer Stationen und Passwörter, die im Klartext gesendet wurden. Hänge ihn nicht an eine öffentliche Meldung.
