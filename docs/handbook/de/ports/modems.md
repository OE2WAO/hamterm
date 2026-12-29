# Verfahren und weitere Modems

Diese Seite gilt für [Soundkarten-Ports](./soundcard). Hier stellst du ein, **wie** gesendet wird. Beide Seiten einer Verbindung müssen dasselbe Verfahren mit derselben Geschwindigkeit verwenden.

## Welche Einstellung?

| Betrieb | [[po_md_mode]] | [[po_md_baud]] | Anschluss am Funkgerät |
|---|---|---|---|
| UKW, üblicher Packet-Betrieb und APRS | [[po_md_mode_afsk]] | 1200 | Mikrofon/Lautsprecher, Datenbuchse oder USB |
| Kurzwelle | [[po_md_mode_afsk]] | 300 | Einseitenband mit Datenmodus |
| UKW, schnelle Einstiege | [[po_md_mode_fsk]] | 9600 | nur 9600er-Datenanschluss |
| Eigene Strecken | beide | 2400, 4800 oder [[po_md_baud_other]] | nach Absprache |

::: warning 9600 Baud braucht den richtigen Anschluss
FSK mit 9600 Baud geht nicht über Mikrofon und Lautsprecher, weil deren Filter das Signal verformen. Nimm die Datenbuchse und stelle das Funkgerät auf 9600.
:::

## Die Felder

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_md_mode]] | Zwei Töne (AFSK) oder direkte Frequenzumtastung (FSK) | [[po_md_mode_afsk]] | |
| [[po_md_baud]] | Geschwindigkeit auf dem Funkweg | 1200 | 300, 1200, 2400, 4800, 9600 |
| [[po_md_baud_value]] | erscheint bei „[[po_md_baud_other]]“ | | 50 bis 19200, bei FSK höchstens 9600 |
| [[po_md_mid]] | nur AFSK: Mitte zwischen beiden Tönen | 1700 | Töne 100 bis 6000 Hz |
| [[po_md_shift]] | nur AFSK: Abstand der beiden Töne | 1000, bei 300 Baud 200 | Töne 100 bis 6000 Hz |
| [[po_md_scrambler]] | nur FSK. [[po_md_scrambler_d]] | ein | ein, aus |
| [[po_md_fx25]] | siehe unten | [[po_md_fx25_off]] | aus, 16, 32, 64 |

Bei 300 und 1200 Baud trägt hamterm die üblichen Töne selbst ein. Darunter steht, was daraus wird: „[[po_md_tones]]“, bei 1200 Baud also 1200 Hz und 2200 Hz. Bei anderen Geschwindigkeiten gibt es keinen festen Standard, daher der Hinweis: [[po_md_hint_tones]]

## [[po_md_fx25]] {#fx25}

FX.25 hängt Prüfdaten an jedes Paket. Der Empfänger kann damit einzelne Fehler ausbessern, statt das Paket neu anzufordern. Das hilft bei schwachen oder gestörten Strecken.

> [[po_md_fx25_d]]

| Auswahl | [[po_paclen]]: höchstens | Wann? |
|---|---|---|
| [[po_md_fx25_off]] | 256 | gute Strecke oder Gegenstelle ohne FX.25 |
| 16 Prüfbyte | 200 | leichte Störungen |
| 32 Prüfbyte | 180 | mittlere Störungen |
| 64 Prüfbyte | 150 | starke Störungen |

In der Liste steht dabei auch die Wirkung: „[[po_md_fx25_on]]“. Ist die Paketlänge zu groß, warnt hamterm:

> [[po_md_fx25_paclen]]

Die Paketlänge änderst du unter [Parameter](./parameters#ax25).

## Weiteres Modem auf derselben Soundkarte {#second}

Mit **[[po_kind_soundcard_modem]]** hört und sendet hamterm auf demselben Kanal in einem zweiten Verfahren, zum Beispiel 1200 Baud AFSK und 9600 Baud FSK gleichzeitig. Stationen mit beiden Verfahren erreichen dich dann ohne Umschalten.

![Formular für ein weiteres Modem](/shots/de/form-modem.png)

1. Richte zuerst einen Soundkarten-Port fertig ein. Er ist der **[[po_md_base]]**.
2. Lege einen neuen Port an, **[[po_kind]]**: **[[po_kind_soundcard_modem]]**.
3. Wähle bei **[[po_md_base]]** den ersten Port. Steht dort „[[po_md_base_none]]“, fehlt Schritt 1.
4. Stelle Verfahren, Geschwindigkeit und Sendepegel ein und klicke auf **[[po_add]]**.

> [[po_md_hint]]

Das bedeutet in der Praxis:

- Jedes Modem hat einen eigenen **[[po_sc_tx_level]]** sowie ein eigenes TX-Delay und TX-Tail. [[po_md_tnc_hint]]
- Schaltest du den Grundport aus, ist auch das weitere Modem aus. hamterm zeigt dann „[[port_base_off]]“.
- Änderst du an einem der Ports Gerät, PTT oder Verfahren, starten alle Modems auf dieser Soundkarte neu. Pegel und Zeiten gelten [ohne Neustart](./parameters#live).
- Der Grundport lässt sich erst löschen, wenn kein weiteres Modem mehr daran hängt.

FSK klingt bei gleichem Regler leiser als AFSK. Stelle den Pegel deshalb für jedes Modem getrennt ein.

## Was ist erprobt?

- 1200 Baud am IC-705 über USB
- 1200, 2400, 4800 und 9600 Baud an einem weiteren Funkgerät
- FX.25 im Austausch mit Direwolf über Tondateien, noch nicht auf dem Funkweg
