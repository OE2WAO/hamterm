# Parameter

Die Vorgaben passen für die meisten Stationen. Ändere hier nur etwas, wenn du einen Grund hast, und immer nur **einen Wert auf einmal**. So siehst du, was geholfen hat.

## Was soll ich ändern?

| Anzeichen | Wert | Richtung |
|---|---|---|
| Gegenstelle hört dich, versteht aber nur manche Pakete | [[po_tnc_txdelay]] | größer |
| Du sendest oft gleichzeitig mit anderen | [[po_tnc_persist]] | kleiner |
| Letzte Pakete kommen bei der Gegenstelle verstümmelt an | [[po_tnc_txtail]] | größer |
| Viele Wiederholungen auf schlechter Strecke | [[po_paclen]] | kleiner |
| Viele Wiederholungen auf stark belegtem Kanal | [[po_maxframe]] | kleiner |
| Umlaute erscheinen bei der Gegenstelle falsch | [[po_charset]] | siehe [Zeichensatz](#charset) |

## [[po_tnc]] {#tnc}

Sie bestimmen, wann und wie lange der Sender eingeschaltet wird. Es gibt sie bei KISS und Soundkarte, nicht bei AXUDP.

**Bei KISS** ist **[[po_tnc_device]]** eingeschaltet: [[po_tnc_device_d]] Schalte das nur aus, wenn hamterm die Werte vorgeben soll. Auslesen kann hamterm sie im Gerät nicht. Für eigene Werte gilt:

> [[po_tnc_hint]]

**Bei der Soundkarte** gelten die Werte immer, denn hamterm ist selbst der TNC.

| Feld | Bedeutung | Vorgabe | Wirkung |
|---|---|---|---|
| [[po_tnc_txdelay]] | Wartezeit vom Einschalten des Senders bis zu den Daten | 300 | **größer:** sicherer, wenn Sender oder Empfänger langsam umschalten<br>**kleiner:** schneller, aber Paketanfänge können fehlen |
| [[po_tnc_txtail]] | So lange bleibt der Sender nach den Daten an | 10, Soundkarte 50 | **größer:** Paketende geht sicher hinaus<br>**kleiner:** spart Zeit |
| [[po_tnc_duplex]] | Sendet, ohne auf einen freien Kanal zu warten | aus | siehe Warnung |

Zeiten gehen von 0 bis 2550 ms. **[[po_tnc_persist]]** und **[[po_tnc_slottime]]** findest du weiter unten unter [[po_advanced]], siehe [Kanalzugriff](#access).

::: warning [[po_tnc_duplex]] nur bei getrennten Frequenzen
Schalte das nur ein, wenn du auf einer Frequenz sendest und auf einer anderen empfängst. Sonst sendest du in fremde Aussendungen hinein.
:::

**Gutes TX-Delay finden:** Beginne mit 300 ms. Klappt alles, verringere in Schritten von 50 ms, bis Wiederholungen auftreten, und geh dann zwei Schritte zurück.

Meldet ein Kenwood-Gerät beim Öffnen des Ports Werte, zeigt das Formular sie an: „[[port_dev_title]]“.

## [[po_radio_baud]]

Dieses Feld gibt es bei KISS. [[po_radio_baud_hint]] Es stellt den TNC **nicht** um. Ausnahme sind die [Kenwood-Geräte](./kenwood), dort setzt hamterm damit auch die Geschwindigkeit am Gerät.

## [[po_charset]] {#charset}

[[po_charset_hint]] Der Empfang ist davon nicht betroffen.

| Auswahl | Wann? |
|---|---|
| [[cs_Utf8]] | Vorgabe bei neuen Ports. Für aktuelle Programme, auch für Emojis und andere Schriften |
| [[cs_Windows1252]] | wenn Umlaute bei der Gegenstelle als zwei falsche Zeichen erscheinen |
| [[cs_Cp437]] | ältere Mailboxen und DOS-Programme |

## [[po_advanced]] {#ax25}

Klappe den Abschnitt am Ende des Formulars auf. Diese Werte steuern, wie Verbindungen Daten übertragen und Fehler ausgleichen.

![Erweiterte Einstellungen](/shots/de/form-advanced.png)

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_paclen]] | Länge eines Pakets. Kurze Pakete kommen auf schlechten Strecken eher durch, lange sind auf guten schneller. | 256 | 1 bis 256 |
| [[po_maxframe]] | So viele Pakete gehen hinaus, bevor hamterm auf eine Bestätigung wartet | 4 | 1 bis 7 |
| [[po_n2]] | So oft wird ohne Antwort wiederholt, bevor die Verbindung als gescheitert gilt | 10 | ab 1 |
| [[po_t1]] | Wartezeit auf eine Bestätigung, bis es Messwerte gibt | 3000 | zwischen Minimum und Maximum |
| [[po_t1min]] | Kürzeste Wartezeit | 1000 | ab 1000 |
| [[po_t1max]] | Längste Wartezeit | 30000 | bis 30000 |
| [[po_t3]] | Nach dieser Stille fragt hamterm nach, ob die Gegenstelle noch da ist | 180000 | ab 10000 |

**[[po_defaults]]** stellt die Vorgaben wieder her.

### Ändern bei laufender Verbindung {#live}

Du musst eine Verbindung nicht trennen, um Werte auszuprobieren: [[po_live_hint]]

| Was du änderst | Ab wann es gilt |
|---|---|
| Werte in der Tabelle oben | sofort, auch für laufende Verbindungen |
| Persistenz, Slot-Zeit, [[po_tnc_txdelay]], [[po_tnc_txtail]], [[po_sc_tx_level]] | ab der nächsten Aussendung |
| Gerät, PTT, Adresse, Modem samt FX.25 | der Port startet neu, offene Verbindungen enden. hamterm warnt vorher |

Eine Ausnahme gibt es bei KISS: Schaltest du **[[po_tnc_device]]** wieder ein, startet der Port neu, denn gesendete Werte lassen sich nicht zurücknehmen. Je nach TNC musst du ihn danach selbst neu starten, damit wieder seine eigenen Werte gelten.

Beim externen Modem gilt das nur für [[po_paclen]]; die übrigen Einstellungen starten den Port neu.

### Kanalzugriff: Persistenz und Slot-Zeit {#access}

Diese beiden Werte gibt es bei KISS und Soundkarte. Bei KISS sind sie anfangs gesperrt: [[po_access_device]]

Bei weiteren Modems einer Soundkarte fehlen die Felder: [[po_access_base]]

> [[po_access_hint]]

| Feld | Bedeutung | Vorgabe | Wirkung |
|---|---|---|---|
| [[po_tnc_persist]] | Wie bereitwillig auf einem freien Kanal gesendet wird | 63 | **größer:** sendet früher, mehr Zusammenstöße<br>**kleiner:** wartet öfter, rücksichtsvoller |
| [[po_tnc_slottime]] | Pause, bevor erneut geprüft wird, ob gesendet werden darf | 100 | **größer:** ruhiger<br>**kleiner:** reagiert schneller |

Der Wert 63 bedeutet: Auf freiem Kanal wird bei jeder Prüfung mit etwa 25 % Wahrscheinlichkeit gesendet. 255 heißt: sofort.

| Einsatz | Persistenz | Slot-Zeit |
|---|---|---|
| APRS und Einstiege mit mehreren Stationen | 63 | 100 ms |
| ruhiger Kanal, wenige Stationen | 128 | 50 bis 100 ms |
| nur du und eine Gegenstelle | 192 | 20 bis 30 ms |

hamterm regelt diese Werte nicht selbst nach. Mit hoher Persistenz auf einem geteilten Kanal fallen sich Stationen öfter ins Wort, und jede Wiederholung kostet mehr Zeit, als du gewinnst.

### Das meiste regelt hamterm selbst

- **Wartezeit T1:** hamterm misst, wie lange Antworten dauern, und passt die Wartezeit laufend an. Der Startwert gilt nur für die ersten Pakete. Bei der Soundkarte steht die Wartezeit still, solange der Kanal belegt ist; fremder Verkehr verlängert sie höchstens auf etwa das Doppelte. Länger als 30 Sekunden wird sie nie.
- **Zahl der Pakete:** Gehen Pakete verloren, sendet hamterm weniger auf einmal und steigert sich danach wieder bis **MAXFRAME**.

### Empfehlungen

| Strecke | PACLEN | MAXFRAME |
|---|---|---|
| HAMNET (AXUDP) | 256 | 4 bis 7 |
| 9600 Baud, gute Strecke | 256 | 4 bis 7 |
| 1200 Baud, gute Strecke | 256 | 4 |
| 1200 Baud, schwach oder stark belegt | 64 bis 128 | 1 bis 2 |
| 300 Baud, Kurzwelle | 32 bis 64 | 1 bis 2 |

Das sind Richtwerte zum Ausprobieren.
