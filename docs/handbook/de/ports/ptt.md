# PTT: den Sender einschalten

Bei einem [Soundkarten-Port](./soundcard) muss hamterm dem Funkgerät sagen, wann es senden soll. Das stellst du bei **[[po_sc_ptt]]** ein. Bei einem [externen Modem](./external-modem#ptt) gilt diese Seite nur, wenn hamterm den Sender schalten soll.

::: danger Sendezeitbegrenzer einschalten
Schalte am Funkgerät den Sendezeitbegrenzer (TOT) ein, zum Beispiel auf eine Minute. Er beendet das Senden auch dann, wenn Rechner, Kabel oder Programm ausfallen.
:::

## Welche Art passt?

| Deine Ausrüstung | Auswahl |
|---|---|
| Icom mit USB oder CI-V-Kabel | [[po_sc_ptt_civ]] |
| USB-Interface mit CM108/CM119 oder AIOC-Kabel | [[po_sc_ptt_cm108]] |
| Interface mit serieller Schnittstelle | [[po_sc_ptt_rts]], sonst [[po_sc_ptt_dtr]] |
| Interface, das selbst auf Ton schaltet | [[po_sc_ptt_none]] |

Nimm VOX nur, wenn nichts anderes geht. Sie schaltet verzögert und kann Paketanfänge abschneiden.

![Auswahl der PTT](/shots/de/form-ptt.png)

## [[po_sc_ptt_rts]] und [[po_sc_ptt_dtr]] {#serial}

Das Interface schaltet den Sender über eine Leitung der seriellen Schnittstelle.

1. Wähle **[[po_sc_ptt_rts]]**. Das ist die häufigere Leitung.
2. Wähle bei **[[po_sc_ptt_device]]** die Schnittstelle des Interfaces, zum Beispiel `COM7` oder `/dev/ttyUSB0`.
3. Speichere und teste, siehe unten. Schaltet der Sender nicht, versuche **[[po_sc_ptt_dtr]]**.

Unter Linux braucht dein Benutzer die Gruppe `dialout`, siehe [KISS seriell](./kiss-serial).

## [[po_sc_ptt_civ]] {#civ}

hamterm sendet dem Icom-Gerät den Befehl zum Senden.

1. Wähle **[[po_sc_ptt_civ]]**.
2. Wähle bei **[[po_sc_ptt_device]]** die CI-V-Schnittstelle. Der IC-705 meldet **zwei** Schnittstellen. Geht die erste nicht, nimm die andere.
3. Trage bei **[[po_sc_civ_addr]]** die Adresse deines Geräts ein. Sie steht dort im Menü bei den CI-V-Einstellungen. Der IC-705 hat ab Werk `A4`.
4. Stelle **[[po_sc_civ_baud]]** wie am Gerät ein.

| Feld | Vorgabe | Erlaubt |
|---|---|---|
| [[po_sc_civ_addr]] | A4 | zwei Zeichen, 0 bis 9 und A bis F |
| [[po_sc_civ_baud]] | 115200 | 1200 bis 115200 |

## [[po_sc_ptt_cm108]] {#cm108}

Der Chip der USB-Soundkarte schaltet den Sender selbst. Eine serielle Schnittstelle ist nicht nötig.

1. Wähle **[[po_sc_ptt_cm108]]**.
2. Wähle bei **[[po_sc_ptt_hid]]** die Soundkarte. Fehlt sie, klicke auf **[[po_rescan]]**.
3. Lass **[[po_sc_gpio]]** auf 3, außer die Anleitung deines Interfaces nennt einen anderen Pin. Möglich sind 1 bis 8.

> [[po_sc_cm108_hint]]

- **„[[po_sc_cm108_none]]“:** Die Soundkarte hat einen anderen Chip oder unter Linux fehlt die Berechtigung. Stecke den USB-Stecker neu an.
- **„[[po_sc_cm108_missing]]“:** Das Gerät steckt an einer anderen USB-Buchse als beim Einrichten. Wähle es neu aus oder stecke es zurück.

::: info Stand der Erprobung
Diese PTT-Art ist bisher nur mit einem nachgebildeten Gerät geprüft, noch an keinem echten Interface.
:::

## [[po_sc_ptt_none]] {#vox}

hamterm schaltet nichts. Das Funkgerät oder Interface muss den Ton selbst erkennen und senden. Erhöhe dann **[[po_tnc_txdelay]]** auf 500 ms oder mehr, damit der Sender vor den Daten bereit ist.

## Testen

1. Schließe eine Antenne oder besser einen Abschlusswiderstand an und stelle geringe Leistung ein.
2. Speichere den Port und baue eine Verbindung zu deinem eigenen Rufzeichen mit anderer SSID auf.
3. Das Funkgerät muss kurz auf Senden gehen und **sofort danach wieder auf Empfang**. Der Punkt des Ports in der Titelleiste wird dabei rot.
4. Weil niemand antwortet, wiederholt hamterm den Ruf in immer größeren Abständen. Das ist richtig so. Beende den Versuch mit `Strg` + `D`.

Bleibt der Sender an, schalte das Funkgerät aus und wähle eine andere Leitung oder Schnittstelle.

## Häufige Probleme

- **Der Sender geht schon beim Einstecken oder Starten an:** Der Treiber oder ein anderes Programm schaltet die Leitungen RTS und DTR ein. Lass das Funkgerät aus, bis der Port in hamterm offen ist: Dann sind beide Leitungen aus. Lege für dieselbe Schnittstelle keinen Port mit **[[po_kind_kiss_serial]]** an, denn der schaltet beide Leitungen dauernd ein.
- **Der Sender schaltet, es kommt aber kein Ton:** Prüfe **[[po_sc_output]]** und am Funkgerät, ob der Ton vom USB- oder Datenanschluss genommen wird.
- **Die Schnittstelle ist belegt:** Ein anderes Programm oder ein anderer Port verwendet sie. Jede PTT gehört genau einem Port.
