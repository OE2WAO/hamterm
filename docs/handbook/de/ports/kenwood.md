# Kenwood TH-D74/D75 und TH-D72/TM-D710

Diese Funkgeräte haben einen eingebauten TNC. hamterm schaltet ihn beim Öffnen des Ports selbst ein und beim Schließen wieder aus. **Am Gerät brauchst du KISS oder PACKET nicht einzuschalten.**

## Anschließen

1. Installiere unter Windows den USB-Treiber von Kenwood.
2. Verbinde das Funkgerät per USB und schalte es ein. TH-D74 und TH-D75 lassen sich auch über Bluetooth koppeln.
3. Stelle am Funkgerät auf dem **Datenband** die Frequenz ein, auf der du Packet Radio machen willst. Das andere Band bleibt frei für Sprechfunk.
4. Lass die Rauschsperre geschlossen, damit der TNC einen freien Kanal erkennt.

## TH-D74 und TH-D75

![Formular für den TH-D75](/shots/de/form-kenwood.png)

1. Lege einen Port mit **[[po_kind]]** **[[po_kind_kiss_serial]]** an.
2. Wähle unter **[[po_device_list]]** das Funkgerät. Es ist meist mit seinem Namen eingetragen.
3. Wähle als **[[po_init]]** **[[po_init_kenwood_tn]]**.
4. Wähle das **[[po_data_band]]**: **[[po_data_band_a]]** oder **[[po_data_band_b]]**.
5. Wähle die **[[po_radio_baud]]**: 1200 oder 9600.
6. Klicke auf **[[po_add]]**.

> [[po_hint_d75]]

Nach gut 2 Sekunden ist der Port bereit. Ein Klick auf den Port in der Titelleiste zeigt dann, was das Gerät gemeldet hat: Modell, Firmware, Datenrate, Band und ob der Kanal beim Einschalten frei war.

## TH-D72 und TM-D710

1. Lege einen Port mit **[[po_kind]]** **[[po_kind_kiss_serial]]** an.
2. Wähle die Schnittstelle und lass **[[po_baud]]** auf 9600.
3. Wähle als **[[po_init]]** **[[po_init_kenwood]]**.
4. Wähle **[[po_data_band]]** und **[[po_radio_baud]]**.
5. Klicke auf **[[po_add]]**.

> [[po_hint_d72]]

Das Einschalten dauert hier gut 5 Sekunden, weil der TNC dabei neu startet.

## Die Felder

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_data_band]] | Band, auf dem der TNC sendet und empfängt. [[po_data_band_hint]] | [[po_data_band_a]] | A, B |
| [[po_radio_baud]] | Geschwindigkeit auf dem Funkweg. hamterm stellt sie auch am Gerät ein. | 1200 | 1200, 9600 |
| [[po_baud]] | Geschwindigkeit der Schnittstelle | 9600 | 1200 bis 115200 |

Die übrigen Felder sind bei [KISS seriell](./kiss-serial#fields) beschrieben.

## Häufige Probleme

- **„[[port_dev_tnc_refused]]“ im Port-Menü** (TH-D74/D75): Der TNC im Gerät hat sich aufgehängt. Schalte das Funkgerät aus und wieder ein.
- **TH-D75 reagiert nicht mehr, im Display steht „STA“:** Das ist bei langen Übertragungen mit 9600 Baud beobachtet worden. Hier hilft nur ein Neustart des Geräts. Verwende für lange Dateien 1200 Baud.
- **TH-D72 lässt sich nach einem Absturz nicht mehr bedienen wie gewohnt:** Es ist noch im KISS-Modus. Schalte es aus und wieder ein.
- **Es wird nichts gesendet:** Ist das richtige Datenband gewählt? Ist der Kanal frei und die Rauschsperre geschlossen?

Weitere Ursachen stehen in der [Fehlersuche](./troubleshooting).

::: info Stand der Erprobung
Die Einschaltfolgen wurden an einem TH-D72 und einem TH-D75 erprobt. Für TH-D74, TM-D710 und Bluetooth fehlen noch Erfahrungen. Rückmeldungen sind willkommen, am besten als [Issue auf GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
