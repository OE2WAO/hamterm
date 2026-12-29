# APRS: Überblick

Mit APRS teilen Stationen ihren Standort, Wetterwerte und kurze Nachrichten. hamterm zeigt sie auf einer Karte, sendet auf Wunsch deinen eigenen Standort und tauscht Nachrichten aus.

![APRS mit Karte, Stationsliste und Bakenleiste](/shots/de/aprs.png)

| Bereich | Wozu |
|---|---|
| **Karte** | Stationen mit Symbol, Rufzeichen und Spur, siehe [Karte bedienen](./map) |
| **Rechts oben** | Einzelheiten der gewählten Station |
| **[[aprs_tab_stations]]** | Liste aller gehörten Stationen |
| **[[aprs_tab_messages]]** | deine Gespräche, siehe [Nachrichten](./messages) |
| **[[aprs_tab_bulletins]]** | Rundsprüche und Warnungen an alle, siehe [Bulletins](./messages#bulletins) |
| **Leiste unten** | Zustand der eigenen Bake und der Verbindung ins Netz |

## Zwei Wege: Funk und NET

- **Funk:** Du hörst und sendest selbst, in Europa meist auf 144,800 MHz. Dafür brauchst du einen [Port](../ports/) mit Funkgerät.
- **NET:** hamterm verbindet sich mit einem APRS-Server im HAMNET oder Internet und bekommt die Stationen deiner Umgebung von dort. Ein Funkgerät ist dafür nicht nötig.

Du kannst beide gleichzeitig verwenden. Wie du sie einschaltest, steht unter [APRS einrichten](./setup).

## Die Stationsliste

- Ein Klick auf den Spaltenkopf sortiert nach Rufzeichen, Entfernung oder Zeit.
- **[[aprs_way_all]]**, **[[aprs_way_rf]]** und **[[aprs_way_net]]** filtern nach dem Weg. Eine Station zählt 30 Minuten lang als über Funk gehört, danach unter NET, wenn sie auch von dort kommt.
- Ein Doppelklick zeigt die Station auf der Karte.
- Entfernung und Richtung erscheinen erst, wenn du deine eigene Position eingetragen hast.

Unter dem Rufzeichen steht, wie die Station zu dir kam:

| Anzeige | Bedeutung |
|---|---|
| [[aprs_via_direct]] | Du hörst sie selbst. |
| über und ein Rufzeichen | Ein Digipeater hat sie wiederholt. |
| [[aprs_via_net]] | Sie kam vom Server. |

Stationen verschwinden nach 24 Stunden ohne Lebenszeichen. Ändern kannst du das unter **[[nav_settings]] › [[set_aprs]] › [[set_nav_general]]** bei **[[aps_keep_label]]**.

## Weiter

- [APRS einrichten](./setup): Position, Bake, Ports, NET
- [Karte bedienen](./map): Spuren, Wetter, Tastenkürzel
- [Nachrichten](./messages)
- [Objekte setzen](./objects): Sammelplatz, Gefahrenstelle, Relais
- [Kartenquellen](./sources): andere Karten, Betrieb ohne Internet
