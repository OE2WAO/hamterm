# APRS einrichten

Öffne **[[nav_settings]] › [[set_aprs]]**. Rufzeichen, Position und Bake stehen unter **[[set_nav_general]]**, Ports und NET unter **[[set_aprs_conn]]**.

![Einstellungen für APRS](/shots/de/aprs-setup.png)

::: warning Die Bake sendet von selbst
Sobald APRS eingeschaltet ist und Rufzeichen, Position und ein Port zum Senden eingetragen sind, sendet hamterm regelmäßig deinen Standort. Das geschieht auch nach jedem Programmstart. Willst du nur empfangen, lass die Haken bei **[[aps_col_tx]]** weg.

Mit NET ist dein Standort außerdem weltweit im Internet zu sehen und wird dort gespeichert.
:::

## Nur empfangen

1. Schalte **[[aps_switch]]** ein.
2. Hake unter **[[set_aprs_conn]] › [[aps_ports]]** bei deinem Port **[[aps_col_rx]]** an.
3. Stelle das Funkgerät auf die APRS-Frequenz, in Europa meist 144,800 MHz FM.

Nach und nach erscheinen Stationen auf der Karte. Ohne Funkgerät verwendest du stattdessen [NET](#net).

## Eigene Station {#station}

| Feld | Bedeutung |
|---|---|
| [[aps_call]], [[aps_ssid]] | Unter diesem Rufzeichen sendest du. Bei APRS deutet die SSID die Art der Station an, siehe unten. |
| [[aps_position]] | dein Standort als Dezimalgrad, Grad und Minuten oder Locator. **[[aps_pick]]** übernimmt einen Klick auf die Karte. |
| [[aps_comment]] | kurzer Text, höchstens 43 Zeichen, ohne Umlaute. Platzhalter wie `%myname%` sind möglich. |
| [[aps_symbol]] | Bild auf der Karte. **[[aps_sym_all]]** zeigt die ganze Auswahl. Das Zeichen `\!` ist das [Notfallsymbol](./map#emergency) und löst bei anderen Alarm aus. hamterm warnt dich davor. |
| [[aps_passcode]] | nur für [NET](#net) |

Übliche SSIDs sind: keine für die Station zu Hause, `-7` für das Handfunkgerät, `-9` für das Auto. Zwei Geräte dürfen nicht dieselbe verwenden, sonst springt deine Spur hin und her.

Mit einem Locator gibst du deinen Standort nur ungefähr an. Das ist praktisch, wenn deine genaue Adresse niemanden etwas angeht.

## Bake {#beacon}

1. Wähle das **[[aps_interval]]**. Für eine feste Station genügen 30 Minuten oder mehr.
2. Wähle den **[[aps_path]]**, siehe Tabelle.
3. Hake unter **[[set_aprs_conn]] › [[aps_ports]]** bei deinem Port **[[aps_col_tx]]** an.
4. Prüfe die **[[aps_preview]]**: Genau das wird gesendet.

| [[aps_path]] | Wann |
|---|---|
| [[aps_path_none]] | Vorgabe. Reicht, wenn dich ein Digipeater oder Gateway direkt hört und nicht weiterleiten muss. |
| `WIDE2-1` | Ein Digipeater wiederholt dich. |
| `WIDE1-1,WIDE2-1` | Zwei Digipeater, für schwache Stationen unterwegs. |

Jeder Sprung belegt den Kanal für alle ein weiteres Mal. hamterm erlaubt deshalb höchstens zwei.

Die erste Bake kommt 10 bis 60 Sekunden nach dem Start. In der Leiste unter der Karte siehst du, wann die nächste folgt:

- **[[aprs_bc_now]]** sendet sofort, höchstens alle 30 Sekunden.
- **[[aprs_bc_pause]]** hält die Bake an, bis du sie fortsetzt oder hamterm neu startest.

Hat ein Digipeater deine Bake wiederholt, steht das bei deiner eigenen Station: ein guter Beweis, dass du gehört wirst.

## NET {#net}

![NET und Ports für APRS](/shots/de/aprs-connectivity.png)

1. Trage deine Position ein, damit hamterm die Umgebung kennt.
2. Schalte unter **[[set_aprs_conn]]** den Schalter **[[aps_net_switch]]** ein. APRS selbst muss auch eingeschaltet sein.
3. Zum Mitlesen reicht das. Willst du auch senden, trage unter **[[set_nav_general]]** den **[[aps_passcode]]** ein.

Der **Passcode** ist eine Zahl, die zu deinem Rufzeichen ohne SSID gehört. hamterm prüft sie, erzeugt sie aber nicht. Du bekommst sie als Funkamateur von APRS-Betreibern oder dem Betreiber deines Servers.

| Einstellung | Bedeutung |
|---|---|
| [[aps_net_servers]] | hamterm nimmt den obersten erreichbaren. Voreingestellt sind ein Server im HAMNET und einer im Internet. |
| [[aps_net_radius]] | Stationen im Umkreis deiner Position, ab Werk 150 km. |
| [[aps_net_filter]] | für Fortgeschrittene: weitere Filter in der Schreibweise der APRS-Server. |
| [[aps_net_beacon]] | Ist das an, geht jede Bake auch an den Server. Ist es aus, sendet hamterm trotzdem eine beim Anmelden. |

Steht unter dem Schalter „nur Empfang (Passcode)“, fehlt der Passcode oder der Server hat ihn nicht anerkannt.

## Absender ignorieren {#ignore}

Stört dich eine Station, trage ihr Rufzeichen unter **[[nav_settings]] › [[set_aprs]] › [[set_aprs_filter]]** ein. hamterm zeigt dann nichts mehr von ihr: keine Station, keine Objekte, Nachrichten, Bulletins und Notfallmeldungen. Es beantwortet auch ihre Anfragen nicht und bestätigt ihre Nachrichten nicht.

![Liste der ignorierten Absender](/shots/de/aprs-filter.png)

| Eintrag | Gilt für |
|---|---|
| `OE0AAA` | das Rufzeichen mit allen SSIDs |
| `OE0AAA-7` | nur diese SSID |
| `OE0AAA-0` | nur das Rufzeichen ohne SSID |

Der Eintrag wirkt sofort. Entfernst du ihn, sind frühere Nachrichten und die zuvor gehörten Stationen wieder da. Was die Station in der Zwischenzeit gesendet hat, fehlt.

Ignoriert wird der Absender, nicht der Weg: Pakete anderer Stationen, die über dieses Rufzeichen laufen, siehst du weiter. Auch der Monitor zeigt alles, was über Funk kommt.

::: warning Auch echte Notrufe bleiben stumm
Meldet eine ignorierte Station einen Notfall, warnt hamterm nicht, und im Logbuch steht nichts davon. Ignoriere nur, was wirklich stört, und sieh die Liste hin und wieder durch.
:::

## Häufige Probleme

| Anzeige | Abhilfe |
|---|---|
| [[aprs_bc_off]] | Schalte **[[aps_switch]]** ein. |
| Bake wartet auf … | Die Leiste nennt, was fehlt: Rufzeichen, Position oder ein Port zum Senden. |
| [[aprs_bc_what_port_not_assigned]] | Ordne den Port unter **[[set_station]] › [[set_nav_callsign]]** deinem Rufzeichen zu. |
| [[aps_net_miss_position_or_filter]] fehlt | Trage deine Position ein, sonst weiß der Server nicht, welche Stationen er schicken soll. |

- **Keine Stationen über Funk:** Siehst du im Monitor Pakete? Wenn nicht, liegt es am Funkgerät oder am [Port](../ports/troubleshooting).
- **Ports mit ARDOP, VARA oder weiteren Modems** lassen sich für APRS nicht verwenden.
- **Ein Kenwood mit eigenem APRS** muss im KISS-Betrieb laufen, siehe [Kenwood](../ports/kenwood).
