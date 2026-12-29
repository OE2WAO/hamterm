# Logbuch

Im **[[nav_log]]** steht jede Verbindung, auch jeder Versuch. hamterm führt es von selbst.

![Logbuch mit mehreren Verbindungen](/shots/de/log.png)

Laufende Verbindungen stehen oben, darunter die neuesten zuerst.

## Die Spalten

| Spalte | Bedeutung |
|---|---|
| [[log_th_start]] | Zeitpunkt des Verbindungsversuchs |
| [[log_th_dur]] | Zeit, in der ihr wirklich verbunden wart |
| [[log_th_peer]] | Mit `›` stehen dahinter die Stationen, zu denen du über einen Knoten weitergegangen bist. |
| [[log_th_dir]] | ausgehend: du hast angerufen. Eingehend: du wurdest angerufen. |
| [[log_th_traffic]] | empfangene und gesendete Datenmenge |
| [[log_th_end]] | warum die Verbindung zu Ende ging |

### Wie ging die Verbindung zu Ende?

| Anzeige | Bedeutung |
|---|---|
| [[log_running]] | Die Verbindung besteht noch. |
| [[log_end_Local]] | Du hast getrennt. |
| [[log_end_Remote]] | Die andere Station hat getrennt. |
| [[log_end_Timeout]] | Es kam keine Antwort mehr, zum Beispiel weil die Station nicht zu hören ist. |
| [[log_end_Refused]] | Die Station hat deinen Anruf nicht angenommen. |
| [[log_end_Rejected]] | hamterm hat einen Anruf abgewiesen. Wer dich anrufen darf, stellst du unter [Eingehende Verbindungen](../terminal/incoming) ein. |
| [[log_end_Aborted]] | Du hast abgebrochen, bevor die Verbindung zustande kam. |
| [[log_end_Shutdown]] | hamterm wurde beendet. |

Keine Verbindung, sondern ein über APRS empfangener [Notfall](../aprs/map#emergency) ist eine rot hinterlegte Zeile mit **[[log_end_Emergency]]**. Ein **[[log_end_TestAlarm]]** ist orange. Darunter stehen Text und Position. Ein Klick zeigt den Ort auf der Karte.

**[[log_end_Bulletin]]** ist die erste Aussendung eines [eigenen Bulletins](../aprs/messages#bulletin-send), mit Adresse und Text.

**[[log_end_Object]]** und **[[log_end_ObjectRemoved]]** gehören zu deinen [APRS-Objekten](../aprs/objects). Ein Klick zeigt die Stelle auf der Karte.

## Suchen und filtern

Beim Öffnen siehst du die letzten 30 Tage. Oben änderst du Zeitraum, Richtung und eigenes Rufzeichen.

Im Suchfeld genügt ein Teil des Rufzeichens:

- `OE0XBB` findet alle SSIDs, auch wenn du die Station nur über einen Knoten erreicht hast.
- `OE0XBB-8` findet nur genau diese SSID.

hamterm zeigt höchstens 500 Einträge auf einmal. Ältere findest du, indem du nach dem Rufzeichen suchst und **[[log_allt]]** wählst.

Ein Klick auf eine Zeile öffnet den Kontakt der Station. Gibt es noch keinen, kannst du ihn gleich anlegen.

## Verbindungen nicht aufzeichnen

Möchtest du ein Rufzeichen nicht im Logbuch haben, etwa zum Testen? Schalte unter **[[nav_settings]] › [[set_station]]** beim Rufzeichen **[[st_nolog]]** ein. Diese Verbindungen zählen dann auch nicht bei „[[info_last]]“ in der Info-Spalte. Was schon im Logbuch steht, bleibt.

## Sichern

Das Logbuch ist auf Wunsch Teil der Sicherung unter **[[nav_settings]] › [[set_backup]]**.
