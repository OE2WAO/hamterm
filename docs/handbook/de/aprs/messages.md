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

Mit `↑` und `↓` holst du im Eingabefeld deine früheren Nachrichten an diese Station zurück.

Umlaute schreibt hamterm um, aus ü wird ue, denn viele Geräte zeigen sie nicht an.

**Zum Senden brauchst du** Rufzeichen und Position sowie einen Port mit **[[aps_col_tx]]** oder NET mit Passcode, siehe [APRS einrichten](./setup).

## Ist sie angekommen?

| Anzeige | Bedeutung |
|---|---|
| wartet · Versuch 2 von 20 | Noch keine Bestätigung. hamterm wiederholt in immer größeren Abständen. |
| ✓ bestätigt | Die Gegenstelle hat sie erhalten. |
| [[aprs_st_rejected]] | Die Gegenstelle nimmt sie nicht an. |
| [[aprs_st_gave_up]] | Nach 20 Versuchen kam keine Bestätigung. Das dauert etwa einen halben Tag. |
| [[aprs_st_sent]] | Eine Anfrage wie `?APRSP` ist hinausgegangen. Sie wird nicht bestätigt und nicht wiederholt. |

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

## Anfragen {#queries}

Andere Stationen können deine Station mit kurzen Nachrichten abfragen. hamterm antwortet selbsttätig, solange **[[aps_queries]]** in den APRS-Optionen eingeschaltet ist und du senden darfst.

| Anfrage | Antwort |
|---|---|
| `?APRSP` oder `?APRS?` | deine Position |
| `?APRSS` | dein Status: Programmversion und Kommentar |
| `?APRST` oder `?PING?` | der Weg, auf dem die Anfrage ankam |
| `?APRSD` | Stationen, die du in den letzten 30 Minuten direkt über Funk gehört hast |
| `?APRSH OE0BBB-9` | ob und wann du diese Station gehört hast |
| `?APRSM` | sendet noch offene Nachrichten an den Fragenden gleich noch einmal |
| `?APRSO` | deine Objekte; hamterm sendet keine und antwortet „No objects“ |
| `?VER`, `?APRSV` oder `?ABOUT` | Programm und Version, zum Beispiel „hamterm 0.10.0“ |
| `?APRS?` an alle | deine Position, nur über Funk und nach einigen Sekunden |

- Die Antwort nimmt denselben Weg wie die Anfrage, also Funk oder NET.
- Beantwortete Anfragen stehen nicht im Verlauf. Kann hamterm nicht antworten, siehst du die Anfrage als gewöhnliche Nachricht.
- Dieselbe Anfrage einer Station beantwortet hamterm höchstens alle zehn Sekunden, wortgleich ohne Nummer höchstens alle 30 Sekunden. Insgesamt gibt es höchstens zehn Antworten in einer Minute.
- Hältst du die Bake mit **[[aprs_bc_pause]]** an, nennt hamterm auch auf Anfrage keine Position.

Selbst fragen kannst du genauso: Schicke der Station zum Beispiel `?APRST` als Nachricht. Bekannte Anfragen sendet hamterm genau einmal und ohne Nummer, wie es der APRS-Standard vorsieht. Kommt keine Antwort, frage einfach noch einmal. Die Antwort auf `?APRSP` ist keine Nachricht: Die Position der Station erscheint auf der Karte.

## Empfangen

Nachrichten an dein Rufzeichen bestätigt hamterm von selbst, wenn es senden darf. Die Zahl am Menüpunkt **[[nav_aprs]]** zeigt ungelesene. Die Glocke rechts oben in der Karte schaltet Hinweise und Ton stumm.

Unter **[[aprs_conv_bulletins]]** stehen Rundsprüche an alle. Lesen kannst du sie, eigene senden nicht.

Weblinks in Nachrichten und Bulletins sind anklickbar, wenn sie mit `http://` oder `https://` beginnen.

**[[aprs_msg_delete]]** entfernt den Verlauf auf deinem Rechner. Noch offene Nachrichten daraus werden nicht mehr gesendet.
