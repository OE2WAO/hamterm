# Soundkarte

Mit der Anbindung **[[po_kind_soundcard]]** ist hamterm selbst der TNC. Es erzeugt und liest die Töne, das Funkgerät überträgt sie. Du brauchst weder einen TNC noch ein weiteres Programm.

> [[po_sc_hint]]

## So hängt alles zusammen

![Rechner und Funkgerät sind über Empfangston, Sendeton und PTT verbunden](/diagrams/soundcard-de.svg)

Drei Wege müssen stimmen: der **Ton vom Funkgerät** zum Rechner, der **Ton zum Funkgerät** und die **PTT**, die den Sender einschaltet. Richte sie in dieser Reihenfolge ein.

## Was du brauchst

Eine dieser Möglichkeiten:

- **Funkgerät mit eingebauter USB-Soundkarte**, zum Beispiel IC-705. Ein USB-Kabel genügt für Ton und PTT.
- **USB-Interface für Funkgeräte** mit Soundkarte und PTT, zum Beispiel mit CM108-Chip oder ein AIOC-Kabel.
- **Normale USB-Soundkarte** mit Kabeln zum Datenanschluss des Funkgeräts, dazu eine PTT-Schaltung an einer seriellen Schnittstelle.

## Schritt 1: Port anlegen

![Formular für die Soundkarte](/shots/de/form-soundcard.png)

1. Wähle **[[po_kind]]**: **[[po_kind_soundcard]]** und gib einen Namen ein.
2. Wähle bei **[[po_sc_input]]** das Tongerät, das vom Funkgerät **empfängt**. Bei Geräten mit USB heißt es oft „USB Audio CODEC“. Steckst du es erst jetzt an, erscheint es nach wenigen Sekunden von selbst; sonst hilft **[[po_rescan]]**.
3. Wähle bei **[[po_sc_output]]** das Tongerät, das zum Funkgerät **sendet**, meist mit demselben Namen.
4. Lass **[[po_md_mode]]** auf **[[po_md_mode_afsk]]** und **[[po_md_baud]]** auf 1200. Das ist auf UKW am weitesten verbreitet.
5. Stelle **[[po_sc_ptt]]** vorerst auf **[[po_sc_ptt_none]]**. So kannst du den Empfang einstellen, ohne dass etwas gesendet wird.
6. Klicke auf **[[po_add]]**.

Steht in der Liste „[[po_sc_none_found]]“, ist kein Tongerät angeschlossen oder das Betriebssystem erkennt es nicht.

Steckst du eine USB-Soundkarte an eine andere Buchse oder an einen Hub, gibt Windows ihr oft einen neuen Namen. Wähle dann beide Geräte neu.

Meldet hamterm, dass das Gerät belegt ist, verwendet es ein anderes Programm. Schon ein offenes Fenster der Toneinstellungen genügt dafür.

::: warning VOX am Funkgerät ausschalten
Ist am Funkgerät VOX eingeschaltet, sendet es auch ohne PTT, sobald Ton kommt.
:::

## Schritt 2: Empfang einstellen

1. Stelle das Funkgerät auf eine Frequenz mit Packet-Betrieb.
2. Öffne den Port mit **[[po_edit]]**. Die Anzeige **[[po_sc_level]]** bewegt sich. (Fehlt sie: „[[po_sc_level_hint]]“)
3. Warte auf ein Signal und stelle die Lautstärke ein. [[po_sc_level_help]]
4. Öffne den **[[nav_monitor]]**: Empfangene Pakete erscheinen dort mit Rufzeichen.

![Pegelanzeige im grünen Bereich](/shots/de/level.png)

| Anzeige bei Empfang | Bedeutung | Abhilfe |
|---|---|---|
| unter −30 dBFS | zu leise | Lautstärke am Funkgerät oder Aufnahmepegel im Betriebssystem erhöhen |
| −20 bis −6 dBFS | richtig | nichts ändern |
| über −6 dBFS | zu laut, der Ton verzerrt | Lautstärke verringern |

Der Punkt **[[po_sc_dcd]]** leuchtet, wenn hamterm ein Datensignal erkennt: „[[po_sc_dcd_title]]“. Solange er leuchtet, wartet hamterm mit dem Senden. Während des eigenen Sendens erscheint **[[po_sc_tx]]**.

::: tip Rauschsperre
Eine offene Rauschsperre stört hamterm nicht: Rauschen allein gilt nicht als belegter Kanal. Offen gehen auch keine Paketanfänge verloren.
:::

### Tonverarbeitung ausschalten

Das Betriebssystem darf den Ton nicht verändern. Unter Windows:

1. Öffne die Toneinstellungen und dort die Eigenschaften des Aufnahmegeräts.
2. Schalte alle **Audioverbesserungen** aus, auch Rauschunterdrückung und automatische Verstärkung.
3. Wiederhole das beim Wiedergabegerät.
4. Verwende das Tongerät des Funkgeräts nicht als Standardgerät. Sonst sendest du Windows-Klänge.

## Schritt 3: PTT einrichten

Wähle jetzt, wie hamterm den Sender einschaltet. Dafür gibt es eine [eigene Anleitung](./ptt).

## Schritt 4: Sendepegel einstellen

1. Beginne mit **[[po_sc_tx_level]]** 30 % und niedriger Sendeleistung.
2. Baue eine Verbindung auf und höre mit einem zweiten Empfänger zu.
3. Erhöhe den Pegel, bis Gegenstellen dich zuverlässig hören. Klingt der Ton verzerrt oder deutlich lauter als bei anderen Stationen, geh zurück.

[[po_sc_tx_level_hint]] Ein **zu hoher** Pegel ist der häufigste Grund, warum man nicht gehört wird: Der Sender begrenzt, und die Töne werden unlesbar.

Der neue Wert gilt nach **[[po_save]]** ab der nächsten Aussendung. Offene Verbindungen bleiben bestehen.

## Die Felder

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_sc_input]] | Tongerät für den Empfang | leer | je Port ein eigenes |
| [[po_sc_output]] | Tongerät für das Senden | leer | je Port ein eigenes |
| [[po_sc_channel]] | Welcher Kanal eines Stereo-Eingangs verwendet wird: [[po_sc_ch_mono]], [[po_sc_ch_left]] oder [[po_sc_ch_right]]. Nur ändern, wenn das Interface den Ton auf einer Seite liefert. | [[po_sc_ch_mono]] | siehe Bedeutung |
| [[po_sc_tx_level]] | Lautstärke des Sendetons | 50 % | 0 bis 100 % |
| [[po_sc_ptt]] | siehe [PTT](./ptt) | [[po_sc_ptt_rts]] | fünf Arten |
| [[po_md_mode]], [[po_md_baud]] und weitere | siehe [Verfahren und weitere Modems](./modems) | AFSK, 1200 | |
| [[po_tnc]] | siehe [Parameter](./parameters). [[po_sc_tnc_hint]] | | |

## Beispiel: IC-705 über USB

Damit ist hamterm mit 1200 Baud erprobt.

1. Verbinde den IC-705 per USB und installiere bei Bedarf den USB-Treiber von Icom.
2. Wähle am Gerät **FM-D** (FM mit Datenmodus).
3. Wähle in hamterm bei Eingang und Ausgang „USB Audio CODEC“.
4. Stelle **[[po_sc_ptt]]** auf **[[po_sc_ptt_civ]]**, Adresse `A4`, siehe [PTT](./ptt#civ).
5. Pegel am Gerät: im Menü `SET › Connectors` mit „ACC/USB AF Output Level“ für den Empfang und „USB MOD Level“ für das Senden.

Höhere Geschwindigkeiten als 1200 Baud gelingen mit dem IC-705 bisher nicht, vermutlich wegen seiner internen Filter.

## Gut zu wissen

- **Gleiche Abtastrate:** Eingang und Ausgang müssen dieselbe Abtastrate anbieten. Sonst meldet der Port einen Fehler, der beide nennt. Stelle dann im Betriebssystem beide auf 48 000 Hz.
- **Zwei gleiche Soundkarten** mit demselben Namen kann hamterm nicht unterscheiden.
- **Sendezeit:** Ein Durchgang dauert höchstens 20 Sekunden, dann schaltet hamterm den Sender aus.
- **Raspberry Pi und 32-Bit-PC:** Die Soundkarte ist dort noch nicht an echter Hardware erprobt.
