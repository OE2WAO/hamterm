# Sichern und umziehen

Es gibt zwei Wege, deine Daten mitzunehmen:

| Du möchtest … | Dann nimm |
|---|---|
| dich gegen Datenverlust schützen oder alles auf einen neuen Rechner übertragen | eine [Sicherung](#create) |
| nur ein Rufzeichen übertragen, dafür samt Mails | [Rufzeichen exportieren](#move) |

::: warning Mails sind nicht in der Sicherung
Willst du auch deine Mails behalten, exportiere zusätzlich das Rufzeichen.
:::

## Sicherung erstellen {#create}

1. Öffne **[[nav_settings]] › [[set_program]] › [[set_backup]]**.
2. Lass am besten alle Teile eingeschaltet.
3. Vergib ein Passwort und wiederhole es.
4. Klicke auf **[[bk_create_btn]]** und wähle einen Speicherort, möglichst nicht nur auf demselben Rechner.

![Sicherung erstellen](/shots/de/backup.png)

**Merke dir das Passwort gut.** Ohne es lässt sich die Sicherung nicht öffnen, auch nicht mit Hilfe des Entwicklers.

Du kannst **[[bk_protect]]** ausschalten. Dann fehlen die gespeicherten Passwörter in der Sicherung. Dein Stationsschlüssel ist aber ungeschützt enthalten: Wer die Datei hat, kann sich im hamterm-Modus als deine Station ausgeben.

## Sicherung einspielen {#restore}

1. Trenne alle Verbindungen.
2. Klicke auf **[[bk_pick]]** und wähle die Datei mit der Endung `.htbak`.
3. Gib das Passwort ein und klicke auf **[[bk_inspect]]**.
4. Wähle, welche Teile du übernehmen willst, und klicke auf **[[bk_restore_btn]]**.

**Die gewählten Teile werden ersetzt, nicht ergänzt.** Spielst du zum Beispiel alte Kontakte ein, sind die inzwischen angelegten weg.

Prüfe danach die Ports. Auf einem anderen Rechner heißen serielle Schnittstellen und Soundkarten oft anders.

### Doch lieber zurück? {#undo}

Vor jedem Einspielen sichert hamterm den bisherigen Stand. Die fünf neuesten findest du ganz unten unter **[[bk_safety]]** und kannst sie dort wieder einspielen.

## Rufzeichen umziehen {#move}

Damit überträgst du ein einzelnes Rufzeichen samt Stationsschlüssel, Anmeldungen, Kontakten, Logbuch und Mails.

**Auf dem alten Rechner:**

1. Öffne **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]** und klicke beim Rufzeichen auf **[[po_edit]]**.
2. Klicke auf **[[cm_export]]**.
3. Vergib ein Passwort mit mindestens 8 Zeichen und speichere die Datei.

**Auf dem neuen Rechner:**

1. Trenne alle Verbindungen. Klicke dann auf derselben Seite auf **[[cm_import]]** und wähle die Datei. Beim ersten Start geht das, ohne vorher ein Rufzeichen einzutragen.
2. Gib das Passwort ein und klicke auf **[[cm_import_check]]**. hamterm zeigt, was in der Datei steckt.
3. Klicke auf **[[cm_do_import]]**.
4. Ordne dem Rufzeichen mit **[[cm_assign_ports]]** Ports zu. Die Ports selbst sind nicht in der Datei.

::: danger Gibt es das Rufzeichen dort schon?
Dann steht statt [[cm_do_import]] der Knopf **[[cm_replace]]**. Er löscht die Mails, Logbucheinträge und Anmeldungen, die dieses Rufzeichen auf dem neuen Rechner hat. Die Mails sind auch in der automatischen Sicherung nicht enthalten.
:::
