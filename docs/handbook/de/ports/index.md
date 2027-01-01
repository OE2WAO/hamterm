# [[set_ports]]

Ein **Port** ist ein Weg, auf dem hamterm sendet und empfängt: eine Strecke im HAMNET, ein TNC, ein Funkgerät mit eingebautem TNC oder eine Soundkarte am Funkgerät. Ohne Port kann hamterm keine Packet-Verbindung aufbauen. Du kannst mehrere Ports anlegen und gleichzeitig verwenden.

Du findest die Seite unter **[[nav_settings]] › [[set_station]] › [[set_ports]]**.

![Ports in den Optionen](/shots/de/ports-overview.png)

## Welcher Port passt zu mir?

| Was hast du? | [[po_kind]] | Anleitung |
|---|---|---|
| Zugang zum HAMNET und eine Gegenstelle mit AXUDP | [[po_kind_axudp]] | [AXUDP](./axudp) |
| Direwolf oder ein anderes Programm mit KISS über das Netzwerk | [[po_kind_kiss_tcp]] | [KISS über TCP](./kiss-tcp) |
| Kenwood TH-D72, TM-D710, TH-D74, TH-D75 oder TS-2000 | [[po_kind_kiss_serial]] | [Kenwood](./kenwood) |
| Einen anderen TNC an USB oder Bluetooth | [[po_kind_kiss_serial]] | [KISS seriell](./kiss-serial) |
| Funkgerät mit USB-Ton oder USB-Soundkarte, kein TNC | [[po_kind_soundcard]] | [Soundkarte](./soundcard) |
| Einen fertigen Soundkarten-Port, der ein zweites Verfahren können soll | [[po_kind_soundcard_modem]] | [Verfahren und weitere Modems](./modems) |
| ARDOP oder VARA auf dem Rechner | [[po_kind_ext_modem]] | [Externes Modem](./external-modem) |

Du bist unsicher? Mit Funkgerät und USB-Kabel ist meist die **Soundkarte** richtig, mit einem Kenwood mit eingebautem TNC die Anbindung **KISS seriell**.

## Port anlegen

1. Öffne **[[set_ports]]** und geh zum Abschnitt **[[po_add_title]]**.
2. Wähle bei **[[po_kind]]** die Anbindung.
3. Gib unter **[[po_name]]** einen kurzen Namen ein, zum Beispiel „HAMNET“ oder „70 cm“. Er steht später in der Titelleiste und im Monitor.
4. Fülle die Felder der Anbindung aus. Die Anleitung dazu steht auf der Seite aus der Tabelle oben.
5. Lass alles andere auf den Vorgaben und klicke auf **[[po_add]]**.
6. Sieh in der Portliste nach, dass bei **[[po_calls]]** dein Rufzeichen angehakt ist.

::: warning Ohne Rufzeichen kein Betrieb
Steht beim Port „[[port_no_call]]“, lässt er sich beim Verbinden nicht verwenden. Setze das Häkchen bei **[[po_calls]]**. Dieselbe Zuordnung findest du unter **[[set_nav_callsign]]**, siehe [Rufzeichen einrichten](../start/callsign).
:::

## Was der Portstatus bedeutet

Jeder Port steht mit einem farbigen Punkt in der Titelleiste und mit seinem Zustand in der Portliste.

| Anzeige | Bedeutung | Was tun? |
|---|---|---|
| **[[port_up]]** (grün) | Der Port ist offen. | Nichts. |
| **[[port_up_quiet]]** (hohler grüner Punkt) | Nur bei AXUDP: Von der Gegenstelle kam noch nie etwas oder seit 10 Minuten nichts mehr. | Bei einem neuen Port normal. Sonst siehe [Fehlersuche](./troubleshooting#nothing-received). |
| **[[port_reconnecting]]** (gelb) | Gerät oder Programm ist gerade nicht erreichbar. | hamterm versucht es von selbst weiter. |
| **[[port_busy]]** (rot) | Ein anderes Programm verwendet den UDP-Port. | Das andere Programm beenden, dann **[[port_retry]]**. |
| **[[port_error]]** (rot) | Der Port lässt sich nicht öffnen. | Mit der Maus auf den Punkt zeigen: Dort steht der Grund. |
| **[[port_off]]** (grau) | Der Port ist ausgeschaltet. | Bei Bedarf einschalten. |

Bei einer Soundkarte wird der Punkt rot, solange hamterm sendet.

## Das Port-Menü

Ein Klick auf den Port in der Titelleiste öffnet ein Menü mit Adresse, Rufzeichen und den wichtigsten Befehlen. Den genauen Zustand siehst du, wenn du mit der Maus auf den Port zeigst.


- **[[port_reconnect]]** öffnet den Port neu, zum Beispiel nach dem Umstecken eines Kabels.
- **[[port_disable]]** und **[[port_enable]]** schalten den Port um. Das ist derselbe Schalter wie **[[po_active]]** in der Portliste.
- **[[port_settings]]** führt zu dieser Optionen-Seite.

![Port-Menü in der Titelleiste](/shots/de/port-menu.png)

## Port ändern, ausschalten, löschen

- **[[po_edit]]** lädt den Port in das Formular, die Überschrift wechselt zu **[[po_edit_title]]**. Änderungen gelten erst nach **[[po_save]]**.
- **[[po_active]]**: [[po_active_title]] Die Einstellungen bleiben erhalten.
- **[[po_delete]]** fragt mit **[[po_delete_confirm]]** nach und entfernt den Port beim zweiten Klick.

Änderungen an Gerät, PTT, Adresse oder Modem starten den Port neu und trennen dabei offene Verbindungen. Alles andere gilt [im laufenden Betrieb](./parameters#live). Beim Speichern und Löschen warnt hamterm in der Regel vorher:

> [[po_warn_one]]

Bei mehreren Verbindungen heißt es „[[po_warn_many]]“, mit der Anzahl anstelle von {n}. Laufen auf einer Soundkarte mehrere Modems, betrifft der Neustart alle: „[[po_warn_channel_one]]“ oder „[[po_warn_channel_many]]“. Mit **[[po_warn_confirm]]** wird die Änderung ausgeführt und die Verbindungen enden.

::: warning Beim Ausschalten keine Warnung
**[[po_active]]**, **[[port_disable]]** und **[[port_reconnect]]** trennen offene Verbindungen sofort. Nur bei einer Soundkarte mit mehreren Modems fragt hamterm auch hier nach.
:::

## Mehrere Ports gleichzeitig

Du kannst zum Beispiel HAMNET, einen TNC und eine Soundkarte nebeneinander betreiben. Zwei eingeschaltete Ports dürfen sich aber nichts teilen: nicht denselben lokalen UDP-Port, dieselbe serielle Schnittstelle, dasselbe Tongerät oder dieselbe PTT. Brauchst du zwei Einstellungen für dasselbe Gerät, lege zwei Ports an und schalte immer nur einen ein.

Hören zwei Ports dieselbe Frequenz, antwortet nur einer: der Port, über den die Verbindung läuft, bei einem Anruf der erste. Im MONITOR erscheint trotzdem jeder Frame an beiden Ports.

## Weiter

- [Parameter](./parameters): TX-Delay, Paketlänge und Zeichensatz
- [Fehlersuche](./troubleshooting): nach Anzeichen geordnet, mit allen Fehlermeldungen
