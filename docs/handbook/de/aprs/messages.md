# APRS-Nachrichten

APRS-Nachrichten sind kurz, höchstens 67 Zeichen, und kommen auch bei Handfunkgeräten an.

::: info Jeder liest mit
Nachrichten gehen offen über Funk und meist auch ins Internet. Schreibe nichts Vertrauliches.
:::

## Nachricht senden

1. Öffne rechts **[[aprs_tab_messages]]** und klicke auf **[[aprs_conv_new]]**.
2. Gib das Rufzeichen mit SSID ein und bestätige mit `Enter`.
3. Schreibe den Text und sende mit `Enter`.

![Gespräch über APRS](/shots/de/aprs-messages.png)

Schneller geht es, wenn du die Station auf der Karte wählst und auf **[[aprs_detail_msg]]** klickst oder `M` drückst.

Umlaute schreibt hamterm um, aus ü wird ue, denn viele Geräte zeigen sie nicht an.

**Zum Senden brauchst du** Rufzeichen und Position sowie einen Port mit **[[aps_col_tx]]** oder NET mit Passcode, siehe [APRS einrichten](./setup).

## Ist sie angekommen?

| Anzeige | Bedeutung |
|---|---|
| wartet · Versuch 2 von 20 | Noch keine Bestätigung. hamterm wiederholt in immer größeren Abständen. |
| ✓ bestätigt | Die Gegenstelle hat sie erhalten. |
| [[aprs_st_rejected]] | Die Gegenstelle nimmt sie nicht an. |
| [[aprs_st_gave_up]] | Nach 20 Versuchen kam keine Bestätigung. Das dauert etwa einen halben Tag. |

- **[[aprs_msg_again]]** sendet gleich noch einmal.
- **[[aprs_msg_pause]]** und **[[aprs_msg_resume]]** unterbrechen die Wiederholungen.
- **[[aprs_msg_discard]]** gibt die Nachricht auf.

Auch nach einem Neustart macht hamterm mit offenen Nachrichten weiter.

## Welcher Weg?

| [[aprs_route_label]] | Bedeutung |
|---|---|
| **[[aprs_route_auto]]** | Über Funk, wenn die Station in den letzten 30 Minuten über Funk zu hören war, sonst über NET. |
| **[[aprs_route_rf]]** | nur über Funk |
| **[[aprs_route_net]]** | nur über den Server |

Die Wahl gilt für das einzelne Gespräch und bleibt gespeichert. An jeder gesendeten Nachricht steht, welchen Weg sie genommen hat.

## Empfangen

Nachrichten an dein Rufzeichen bestätigt hamterm von selbst, wenn es senden darf. Die Zahl am Menüpunkt **[[nav_aprs]]** zeigt ungelesene. Die Glocke rechts oben in der Karte schaltet Hinweise und Ton stumm.

Unter **[[aprs_conv_bulletins]]** stehen Rundsprüche an alle. Lesen kannst du sie, eigene senden nicht.

Weblinks in Nachrichten und Bulletins sind anklickbar, wenn sie mit `http://` oder `https://` beginnen.

**[[aprs_msg_delete]]** entfernt den Verlauf auf deinem Rechner. Noch offene Nachrichten daraus werden nicht mehr gesendet.
