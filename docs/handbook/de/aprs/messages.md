# APRS-Nachrichten

APRS-Nachrichten sind kurz, höchstens 67 Zeichen, und kommen auch bei Handfunkgeräten an.

::: info Jeder liest mit
Nachrichten gehen offen über Funk und meist auch ins Internet. Schreibe nichts Vertrauliches.
:::

## Nachricht senden

1. Öffne rechts **[[aprs_tab_messages]]**, das Symbol mit der Sprechblase.
2. Gib oben das Rufzeichen mit SSID ein und bestätige mit `Enter`.
3. Schreibe den Text und sende mit `Enter`.

![Gespräch über APRS](/shots/de/aprs-messages.png)

Darunter stehen deine bisherigen Gespräche mit der letzten Nachricht und ihrem Zustand, das neueste zuerst. Das Eingabefeld sucht zugleich darin. Ein Klick öffnet ein Gespräch, **[[aprs_conv_all]]** führt zurück; die Zahl daran nennt ungelesene Nachrichten der anderen.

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

Ein Klick auf **[[aprs_route_label]]** oben im Gespräch zeigt die Auswahl. Sie gilt für das einzelne Gespräch und bleibt gespeichert. An jeder gesendeten Nachricht steht, welchen Weg sie genommen hat.

## Anfragen {#queries}

Andere Stationen können deine Station mit kurzen Nachrichten abfragen. hamterm antwortet selbsttätig, solange **[[aps_queries]]** in den APRS-Optionen eingeschaltet ist und du senden darfst.

| Anfrage | Antwort |
|---|---|
| `?APRSP` oder `?APRS?` | deine Position, als Bake und als Nachricht an den Fragenden |
| `?APRSS` | dein Status: Programmversion und Kommentar, für alle und als Nachricht an den Fragenden |
| `?APRST` oder `?PING?` | der Weg, auf dem die Anfrage ankam |
| `?APRSD` | Stationen, die du in den letzten 30 Minuten direkt über Funk gehört hast |
| `?APRSH OE0BBB-9` | ob und wann du diese Station gehört hast |
| `?APRSM` | sendet noch offene Nachrichten an den Fragenden gleich noch einmal; ohne offene Nachrichten „No messages“, bei angehaltenen oder aufgegebenen deren Anzahl („Messages on hold: 1“) |
| `?APRSO` | die Namen deiner [Objekte](./objects); ohne Objekte „No objects“ |
| `?WX?` oder `?WX` | „No weather service active“, denn hamterm sendet keine Wetterdaten |
| `?IGATE?` oder `?IGATE` | „No IGate service active“, denn hamterm ist kein IGate |
| `?VER`, `?APRSV` oder `?ABOUT` | Programm und Version, zum Beispiel „hamterm 0.10.0“ |
| `?APRS?` an alle | deine Position, nur über Funk und nach einigen Sekunden |

- Die Antwort nimmt denselben Weg wie die Anfrage, also Funk oder NET.
- Beantwortete Anfragen stehen nicht im Verlauf. Kann hamterm nicht antworten, siehst du die Anfrage als gewöhnliche Nachricht.
- Dieselbe Anfrage einer Station beantwortet hamterm höchstens alle zehn Sekunden, wortgleich ohne Nummer höchstens alle 30 Sekunden. Insgesamt gibt es höchstens zehn Antworten in einer Minute.
- Hältst du die Bake mit **[[aprs_bc_pause]]** an, nennt hamterm auch auf Anfrage keine Position.

Selbst fragen kannst du genauso: Schicke der Station zum Beispiel `?APRST` als Nachricht. Bekannte Anfragen sendet hamterm genau einmal und ohne Nummer, wie es der APRS-Standard vorsieht. Kommt keine Antwort, frage einfach noch einmal. Auf `?APRSP` senden manche Programme keine Nachricht: Die Position der Station erscheint dann nur auf der Karte.

## Empfangen

Nachrichten an dein Rufzeichen bestätigt hamterm von selbst, wenn es senden darf. Die Zahl am Menüpunkt **[[nav_aprs]]** zeigt ungelesene. Die Glocke rechts oben in der Karte schaltet Hinweise und Ton stumm.

Weblinks in Nachrichten und Bulletins sind anklickbar, wenn sie mit `http://` oder `https://` beginnen.

**[[aprs_msg_delete]]** entfernt den Verlauf auf deinem Rechner. Noch offene Nachrichten daraus werden nicht mehr gesendet.

## Bulletins {#bulletins}

Bulletins sind Rundsprüche an alle. Niemand bestätigt sie, der Absender wiederholt sie. Wie du selbst eines sendest, steht [weiter unten](#bulletin-send).

![Bulletins, Warnungen zuerst](/shots/de/aprs-bulletins.png)

| Abschnitt | Adresse | Inhalt |
|---|---|---|
| **[[aprs_bln_warning]]** | `BLN1WX`, `BLN1ALERT`, `NWS-WARN` … | Gruppen für Wetter und Gefahren |
| **[[aprs_bln_general]]** | `BLN0` bis `BLN9` | Eiliges, gilt meist einige Stunden |
| **[[aprs_bln_announce]]** | `BLNA` bis `BLNZ` | Hinweise auf Kommendes, gilt oft Tage |
| Gruppe | `BLN1EQ` … | alle übrigen Gruppen, zum Beispiel Erdbeben |
| **[[aprs_bln_old]]** | | seit einem Tag nicht wiederholt, Ankündigungen seit einer Woche |

### So sind die Adressen aufgebaut {#bulletin-address}

Ein Bulletin geht nicht an ein Rufzeichen, sondern an eine Adresse, die mit `BLN` beginnt. hamterm zeigt davon nur, was sie unterscheidet: links in der Zeile die Kennung, im Kopf der Karte oder als Überschrift die Gruppe.

| Adresse | Aufbau | Anzeige in hamterm |
|---|---|---|
| `BLN1` | `BLN` + Ziffer | **[[aprs_bln_general]]**, Kennung `1` |
| `BLNA` | `BLN` + Buchstabe | **[[aprs_bln_announce]]**, Kennung `A` |
| `BLN0FRA` | `BLN` + Ziffer + Gruppe | Gruppe `FRA`, Kennung `0` |
| `BLN1WX` | `BLN` + Ziffer + Gruppe | **[[aprs_bln_warning]]**, Gruppe `WX`, Kennung `1` |
| `NWS-WARN` | US-Wetterdienst, ohne `BLN` | **[[aprs_bln_warning]]**, Gruppe `NWS`, Kennung `WARN` |

Die Ziffer steht **vor** dem Gruppennamen, er hat höchstens fünf Zeichen. Nicht jeder hält sich daran: `BLN-2137` hat keine Ziffer und erscheint als Gruppe `-2137`, und `BLNFRA0` wäre die Gruppe `FRA0`, nicht `FRA`. Bei Wetterwarnungen folgt auf `WX` oft das Gebiet, dann steht links dieses: `BLN1WXHOL` erscheint als `HOL`.

### So sind sie geordnet

- Jeder Absender hat eine Karte, seine Zeilen stehen in der Reihenfolge ihrer Kennung.
- Sendet er zu einer Kennung einen neuen Text, ersetzt dieser den alten. Die früheren öffnest du darunter.
- Neues ist fett, die Zahl am Symbol zählt es. Ist eine Warnung dabei, wird die Zahl rot. **[[aprs_bln_read]]** setzt sie zurück.
- Voreingestellt siehst du Absender im Umkreis von 200 km und alles, was über Funk kam. **[[aprs_bln_all]]** zeigt auch den Rest.
- Warnungen ohne bekannte Position erscheinen immer, damit dir keine entgeht. Bei anderen Bulletins ohne Position brauchst du **[[aprs_bln_all]]**.

### Selbst ein Bulletin senden {#bulletin-send}

**[[aprs_own_new]]** öffnet das Formular.

![Neues Bulletin mit Vorschau](/shots/de/aprs-bulletin-send.png)

1. Wähle die Art: **[[aprs_own_kind_general]]** für Eiliges, **[[aprs_own_kind_announce]]** für Kommendes, **[[aprs_own_kind_group]]** für einen vereinbarten Gruppennamen, zum Beispiel deinen Ortsverband. hamterm schlägt die nächste freie Kennung vor.
2. Schreib den Text. Ein Bulletin fasst 67 Zeichen, längeren Text teilt hamterm auf mehrere auf. Ein Zeilenumbruch beginnt ebenfalls ein neues.
3. Prüfe unter **[[aprs_own_preview]]** Adresse und Text. Genau das wird gesendet, auch die umgeschriebenen Umlaute.
4. Wähle, wie oft wiederholt wird, und den Weg: **[[aprs_route_rf]]**, **[[aprs_route_net]]** oder **[[aprs_own_way_both]]**.
5. **[[aprs_own_send]]** schickt es sofort hinaus. Mehrere Zeilen folgen im Abstand von fünf Sekunden.

Bei einer Übung setze das Häkchen. Dann steht `UEBUNG:` vor jeder Zeile, denn jede kann einzeln ankommen.

Unter **[[aprs_own_title]]** siehst du danach, wann die nächste Sendung kommt und wie lange noch gesendet wird:

- **[[aprs_own_edit]]** sendet einen neuen Text mit derselben Kennung. Er ersetzt bei den anderen den alten.
- **[[aprs_own_now]]** schiebt sofort eine Sendung ein.
- **[[aprs_own_end]]** stoppt. Was schon empfangen wurde, bleibt bei den anderen stehen. Hat sich etwas erledigt, ändere vorher den Text.
- Ist kein Weg bereit, wartet hamterm und sendet, sobald es geht. Steht dort **[[aprs_own_failed]]**, ging nichts hinaus.

Nach einem Neustart fragt hamterm, bevor es weiter sendet, denn der Inhalt kann überholt sein. Die Zahl an **[[nav_aprs]]** weist darauf hin. Die erste Aussendung steht im [Logbuch](../contacts/log).

::: warning Kein Ersatz für einen Notruf
Niemand bestätigt ein Bulletin. Du weißt also nicht, ob es jemand gelesen hat. Bei Gefahr rufe den Notruf, und sprich Stationen direkt an.
:::

::: warning Kein Ersatz für amtliche Warnungen
Ob eine Warnung ankommt, stimmt und noch gilt, hängt vom Absender und vom Empfang ab. Bulletins lösen keinen Alarm aus.
:::
