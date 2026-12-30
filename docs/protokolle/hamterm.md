# hamterm-Modus: Blockprotokoll (Version 3, Phase 5c)

Eigenes Protokoll zwischen zwei hamterm-Stationen über eine AX.25-Verbindung (I-Frames, Connected Mode). Es liegt im Nutzdatenstrom (Info-Feld) der Verbindung neben normalem Text. Umsetzung: `crates/hamterm-app/src/hmode/frame.rs`.

## 1. Blockformat (bytegenau)

```
Offset  Länge  Inhalt
0       2      Kennmarke 1A 68
2       1      H: Kanal (obere 4 Bit) | Art (untere 4 Bit)
3       1      L: Länge der Nutzdaten, 0..250
4       L      Nutzdaten
4+L     2      CRC-16, little-endian (erst CRC lo, dann CRC hi)
```

- Gesamtlänge eines Blocks: `6 + L` Byte (`OVERHEAD = 6`, `MAX_PAYLOAD = 250`).
- CRC: `hamterm_ax25::fcs::crc16_x25` (CRC-16/X-25, wie die AX.25-FCS) über die Bytes `H L Nutzdaten` (ohne Kennmarke, ohne die CRC selbst).
- Keine Maskierung (kein Byte-Stuffing): Länge und Prüfsumme begrenzen den Block. Nutzdaten dürfen jedes Byte enthalten, auch `1A 68`.
- Kanal 0..15, Art 0..15; Kodierer lehnt größere Werte und Nutzdaten über 250 Byte ab.

Beispiel: Kanal 2 (FILE), Art 3, Nutzdaten `01 02` ergibt `1A 68 23 02 01 02 <crc lo> <crc hi>`; CRC über `23 02 01 02`.

## 2. Kanäle

| Nr. | Name | Zweck |
|-----|------|-------|
| 0 | CTRL | Steuerung, Absprache |
| 1 | CHAT | Textdialog |
| 2 | FILE | Dateiübertragung |
| 3 | SEC | verschlüsselte Blöcke (ab Version 3, Abschnitt 9) |
| 4..15 | K4..K15 | reserviert |

Arten je Kanal (Datei-Kanal siehe Abschnitt 7):

| Kanal | Art | Name | Nutzdaten |
|-------|-----|------|-----------|
| 0 CTRL | 0 | BYE | leer (ab Version 3 nach dem Handshake nur das Prüfzeichen); die Gegenstelle beendet den Modus, beide Seiten sind danach wieder im Terminalbetrieb |
| 0 CTRL | 1..6 | HELLO, ENC_REQ, ENC_ACK, ENC_NO, ENC_OFF, CONFIRM | nur bei vereinbarter Version ≥ 3, Abschnitt 9 |
| 1 CHAT | 0 | TEXT | Text in UTF-8, Zeilenende CR; ein Block endet nur an Zeichengrenzen |
| 1 CHAT | 1 | TEXT_Z | nur bei vereinbarter Version ≥ 2: gepackter Text, `[Flag] ++ hzc1-Bitstrom` (Abschnitt 8); entpackt wie TEXT |
| 2 FILE | 0..6 | OFFER … ABORT_RX | siehe Abschnitt 7 |
| 3 SEC | 1, 2 | verschlüsselter CHAT- bzw. FILE-Block | nur bei vereinbarter Version ≥ 3, Abschnitt 9.7 |

Unbekannte Kanäle und Arten werden verworfen (Hinweis im Monitor-Debug).

## 3. Dekoder (Empfangsseite)

Der Empfangsstrom wird in Text und Blöcke zerlegt (`BlockDecoder`):

1. Bytes, die nicht zu einem Block gehören, sind Text und werden sofort weitergegeben; aneinandergrenzende Textstücke werden zusammengefasst.
2. Nach der Kennmarke werden `H` und `L` gelesen; der Block ist nach `6 + L` Byte vollständig (auch über mehrere Empfangspakete verteilt).
3. Stimmt die CRC nicht (oder ist `L > 250`), geht nur das erste Byte der Kennmarke (`1A`) als Text hinaus; die Suche läuft ab dem nächsten Byte weiter. Ein darin enthaltener echter Block wird so trotzdem gefunden.
4. Ein einzelnes `1A` am Ende eines Empfangspakets wird gehalten (es könnte der Anfang einer Kennmarke sein) und zählt wie ein angefangener Block.
5. Ein angefangener Block wird höchstens `HOLD_MS = 10000` ms gehalten (Frist ab dem ersten Halten, weitere Bytes verlängern sie nicht), sofern der Aufrufer die Frist nutzt; die Engine tut das nur im Nachlauf (Abschnitt 6), im laufenden Modus wartet sie ohne Frist auf den Rest. Danach ruft der Aufrufer `flush()` auf: Vom gehaltenen Anfang geht nur das erste Byte als Text hinaus, der Rest wird neu zerlegt (ein darin liegender echter Block geht nicht verloren, `flush()` liefert deshalb `Vec<Piece>`); danach ist nichts mehr gehalten, ein unvollständiger Rest wird als Text freigegeben.

## 4. Monitor

`describe(info)` liefert für Info-Felder, die mit einem gültigen Block beginnen, eine Kurzform: `hamterm <KANAL>/<Art> <L> B`, z. B. `hamterm CHAT/0 5 B`; Kanalnamen `CTRL`, `CHAT`, `FILE`, `SEC`, sonst `K<n>`. Gepackter Chat trägt `Z`, mit gesetztem Neuvorlade-Flag `Z reset`: `hamterm CHAT/1 Z 12 B`, `hamterm CHAT/1 Z reset 12 B`. Ab Version 3: Kanal 3 heißt `SEC`; die Zahl hinter `SEC/` ist der innere Kanal (steht offen im Kopf), Inhalt und innere Art werden nie gezeigt (`hamterm SEC/1 52 B`). CTRL-Arten 1..6 tragen ihren Namen: `hamterm CTRL/1 HELLO 143 B`, `hamterm CTRL/6 CONFIRM 8 B`, `hamterm CTRL/2 ENC_REQ 9 B`. Blöcke mit Prüfzeichen tragen kein eigenes Kennzeichen; L zählt das Prüfzeichen mit.

## 5. Absprache

Der Modus wird über Textzeilen im normalen Strom vereinbart (wie die übrigen `[hamterm…]`-Steuerzeilen; sie erscheinen nicht im Terminaltext). Voraussetzung: Die Kennzeile der Gegenstelle enthält die Fähigkeit `H`.

| Zeile | Bedeutung |
|-------|-----------|
| `[hamterm:mode? 3]` | Angebot mit eigener Höchstversion (1..255; hamterm 5b: 2, ab 5c: 3, bei gesperrtem Tresor 2) |
| `[hamterm:mode 3]` | Annahme mit vereinbarter Version = `min(eigene, angebotene)` |
| `[hamterm:mode -]` | Ablehnung |

Ablauf (Umsetzung in der Engine mit Task 4):

1. Nur die rufende Seite (`Session.incoming == false`) bietet an, sobald sie die Kennzeile der Zielstation mit `H` erkannt hat. Die angerufene Seite bietet nie an. Über Knoten gilt: Der Anrufer ist auf seiner Verbindung „rufend“, die Gegenstelle „angerufen“.
2. Die Gegenstelle antwortet mit Annahme (`min(eigene, angebotene)`) oder Ablehnung.
3. Ablehnung: Modus aus, `//COMP` bleibt an, die Übertragung läuft weiter (Version 0).
4. Die annehmende Seite schaltet nach dem Senden ihrer Zeile um, die anbietende nach deren Empfang. Danach laufen Blöcke nach Abschnitt 1.

Versionen außerhalb 1..255 und andere Zeichen als Ziffern machen die Zeile ungültig (sie gilt dann als normaler Text). Jede Zeile ist kürzer als das Zeilenbudget von 200 Byte.

Versionen:

| Version | Inhalt |
|---------|--------|
| 1 | Phase 5a: Blöcke, Chat roh (CHAT/0), Datei-Kanal ohne Kompression |
| 2 | Phase 5b: dazu gepackter Chat (CHAT/1, Wörterbuch v1, Abschnitt 8) und Datei-Kanal Version 2 (OFFER mit 45-Byte-Kopf, ACCEPT mit Offset, Deflate-Strom, Fortsetzen; Abschnitt 7) |
| 3 | Phase 5c: Version 2 + Sicherheit: Handshake mit Stationsschlüsseln, Prüfzeichen an jedem Block, Verschlüsselung auf Wunsch (Kanal 3 SEC); Abschnitt 9. Nur angeboten bzw. angenommen, wenn der eigene Stationsschlüssel verfügbar ist (Tresor entsperrt), sonst höchstens 2 |

Eine 5b-Station bietet 2 an. Eine 5a-Station (Höchstversion 1) nimmt mit 1 an bzw. bietet 1 an; dann gilt Version 1 für beide Seiten, und alles läuft wie in 5a (kein CHAT/1, Datei-Kanal im Format von Version 1). Die Wörterbuch-Version folgt aus der Modus-Version (Version 2 und 3 ⇒ Wörterbuch v1); die Absprache bleibt unverändert zwei Zeilen.

## 6. Betrieb im Modus (Engine)

Umsetzung: `crates/hamterm-app/src/engine/hmode/mod.rs`.

- Bedingungen für Angebot und Annahme: eigene Einstellung `[advanced] hamterm_mode` an, Kennzeile der Zielstation mit `H`, Modus aus, kein //COMP, keine laufende Dateiübertragung. Sonst wird ein Angebot abgelehnt. Angeboten wird die eigene Höchstversion zum Zeitpunkt des Angebots (3 nur mit verfügbarem Stationsschlüssel, 9.12); eine Annahme mit größerer Version als angeboten ist ungültig.
- Ab Version 3 folgt nach der Absprache der Handshake (9.3); Chat- und Datei-Blöcke tragen Prüfzeichen, die Stücke sind deshalb 8 Byte kleiner (9.5).
- Kein Angebot an eine Zielstation, die im Stationsverzeichnis als Mailbox eingetragen ist (Zuordnung wie im Verzeichnis: genauer Eintrag, sonst der ohne SSID), auch wenn ihre Kennzeile `H` nennt.
- Ohne Antwort innerhalb von `max(30 s, T1 × N2 + 10 s)` (`OFFER_TIMEOUT_MS` als Untergrenze, wie beim Nachlauf; Vorgabe 40 s) bleibt der Modus aus; es wird nichts wiederholt.
- Ein Angebot wird nur beantwortet, wenn sich die Gegenstelle vorher mit ihrer Kennzeile als hamterm ausgewiesen hat; sonst wird es ignoriert (keine ungefragten Zeilen an Boxen).
- Keine halben Zustände: Kommt eine Annahme ohne offenes Angebot (auch nach Ablauf der Frist), mit Version 0 oder größer als die angebotene, oder ist inzwischen //COMP an bzw. eine Übertragung gestartet, bleibt bzw. geht der Modus aus und es geht genau ein BYE hinaus, das die schon umgeschaltete Gegenstelle zurück ins Terminal holt. Zugleich beginnt der Nachlauf (siehe unten), damit Blöcke, die sie schon abgeschickt hat, nicht als Zeichensalat erscheinen. Eine Ablehnung ohne Angebot wird ignoriert.
- Stehen Annahmezeile und erste Blöcke im selben Paket (Knoten legen Pakete zusammen), wird nach dem Zeilenende umgeschaltet; der Rest geht schon durch den Blockdekoder.
- Eine empfangene `//COMP`-Zeile schaltet auch im Modus um (die Gegenstelle hat während ihres Angebots eine Übertragung mit //COMP begonnen; ihr BYE kommt dann gepackt).
- Eingaben des Nutzers werden in Stücke zu höchstens `min(250, paclen − 6)` Byte Klartext geteilt (nur an Zeichengrenzen; ein Block passt in ein Paket); auch eine getippte `//COMP`-Zeile ist dann Chattext. //COMP lässt sich im Modus nicht einschalten.
- Version 1: jedes Stück geht als CHAT/0. Version 2: jedes Stück wird einzeln gepackt (Abschnitt 8) und geht als CHAT/1, wenn das Ergebnis samt Flag-Byte kürzer ist als der Klartext, sonst roh als CHAT/0 (der nächste CHAT/1 lädt dann neu vor). Der Empfänger nimmt in Version 2 beide Arten an; CHAT/1 in Version 1 ist eine unbekannte Art und wird verworfen.
- Jede Seite hält je Richtung einen Packer bzw. Entpacker, beim Modusbeginn frisch (Verlauf = Wörterbuch). Ein neuer Modusbeginn (auch nach Neuaufbau des Links) beginnt wieder beim Wörterbuch.
- Lässt sich ein CHAT/1 nicht entpacken (ungültige Daten, unbekanntes Flag, Verlauf nach einem früheren Fehler nicht mehr synchron), endet der Modus mit BYE, Grund „Kompressionsfehler“ (Einzelheit im Monitor-Debug). Es gibt keinen Neuabgleich: Der Sender hat den Block schon in seinen Verlauf genommen, beide Verläufe passen nicht mehr zusammen.
- Zähler für die Info-Spalte: `chat_raw_*` = Klartext-Byte der Chat-Blöcke, `chat_sent_*` = deren Nutzdaten-Byte (CHAT/0 zählt in beiden gleich). Die Info-Spalte zeigt die Ersparnis über beide Richtungen zusammen: `(raw − sent) / raw` mit `raw = chat_raw_tx + chat_raw_rx`, `sent = chat_sent_tx + chat_sent_rx`.
- Eigene automatische Zeilen (Kennzeile, Stationsdaten) bleiben Klartext. Empfangener Text außerhalb von Blöcken läuft wie bisher (Knotenmeldungen, Steuerzeilen, Terminal).
- Der Modus endet bei Zielwechsel über einen Knoten (`*** connected to` / `*** reconnected to`), beim Neuaufbau des Links, beim Trennen und mit BYE der Gegenstelle. Gehaltene Bytes eines angefangenen Blocks werden dabei als Text ausgegeben. Ein eigenes BYE geht hinaus, wenn die eigene Seite den Modus bei bestehender Verbindung beendet, und nach einem Neuaufbau des Links (es geht nach dem neuen Verbindungsaufbau hinaus): Über einen Knoten merkt die Gegenstelle den Neuaufbau nicht und bliebe sonst im Modus; direkt verbunden ist sie selbst im Nachlauf und verwirft das BYE.
- Im laufenden Modus wird ein angefangener Block ohne Frist gehalten, bis der Rest kommt: Knoten teilen Blöcke auf, und AX.25 liefert das zweite Stück auch nach langen Wiederholungen (eine Frist machte daraus Zeichensalat). Freigegeben wird er erst beim Modusende bzw. im Nachlauf (dort mit `HOLD_MS`).
- Nachlauf (Blockfilter): Nach dem Modusende wird der Empfang noch `max(30 s, T1 × N2 + 10 s)` lang (T1 = `t1_init_ms`, N2 = `n2` des Links) weiter zerlegt: CHAT/TEXT-Blöcke erscheinen wie im Modus als Text (ein Chat, der BYE oder Neuaufbau gekreuzt hat, geht nicht verloren), FILE- und CTRL-Blöcke werden verworfen (Hinweis im Monitor-Debug), Text läuft unverändert durch. CHAT/1 wird im Nachlauf mit dem Entpacker des beendeten Modus weiter entpackt (Chat, der ein BYE gekreuzt hat). Endete der Modus durch Neuaufbau des Links oder Zielwechsel, können Daten fehlen oder doppelt sein: Der Entpacker geht dann gesperrt in den Nachlauf und nimmt nur noch Blöcke mit RESET an; ebenso nach einem Kompressionsfehler. Ein abgelehnter CHAT/1 (gesperrt, Fehler, oder kein Entpacker, etwa nach einer verworfenen Annahme) wird wie ein Dateiblock verworfen (Hinweis „… nachlaufende Blöcke verworfen“ im Monitor-Debug), nie als Text ausgegeben. Nach einem Neuaufbau wiederholt der Link unbestätigte Blöcke; die erscheinen so nicht als Zeichensalat. Beim Trennen und bei erneutem Modusbeginn endet der Nachlauf sofort.
- Text außerhalb von Blöcken läuft im Modus durch die übliche Erkennung: Eine AutoBIN-/DIDADIT-Kopfzeile bzw. YAPP-SI darin kann weiterhin einen klassischen Empfang starten (eine hamterm-Gegenstelle sendet das im Modus nicht).
- Andere Übertragungsverfahren (AutoBIN, DIDADIT, YAPP, auch mit //COMP) werden im Modus abgelehnt („Im hamterm-Modus nur Verfahren hamterm“), ebenso während der Absprache („hamterm-Modus wird gerade abgesprochen – bitte kurz warten“).

## 7. Datei-Kanal (Kanal 2 FILE)

Umsetzung: `crates/hamterm-app/src/hmode/filemsg.rs` (Nachrichten), `crates/hamterm-app/src/engine/hmode/file.rs` (Sende-/Empfangsplatz, Planer).

### Nachrichten

| Art | Name | Richtung | Nutzdaten |
|-----|------|----------|-----------|
| 0 | OFFER | Sender → Empfänger | Version 1: Größe u32 big-endian (4 Byte), SHA-256 der ganzen Datei (32 Byte), Dateiname UTF-8 (beim Senden auf `min(200, max − 36)` Byte gekürzt, `max = min(250, paclen − 6)`, an Zeichengrenze, Endung bleibt; der Block passt immer in ein Paket). Ab Version 2 siehe unten (Kopf 45 Byte) |
| 1 | ACCEPT | Empfänger → Sender | Version 1: leer. Ab Version 2: Offset u32 big-endian (4 Byte) = Byte im Strom, ab dem der Sender sendet (0 = neu) |
| 2 | REJECT | Empfänger → Sender | allgemeiner Grund in UTF-8 (≤ `max` Byte), z. B. „Empfang nicht möglich“, „Datei zu groß“, „Empfang läuft schon“, „Gegenstelle nimmt keine Dateien automatisch an“; nie Pfade oder Systemmeldungen (die stehen nur lokal in Meldung bzw. Debug). Der Sender zeigt ihn ohne Steuerzeichen und höchstens 250 Byte lang an |
| 3 | DATA | Sender → Empfänger | 1..250 Byte Dateiinhalt (ab Version 2: Strom-Byte), in Reihenfolge |
| 4 | END | Sender → Empfänger | leer; alle Daten gesendet |
| 5 | ABORT_TX | Sender → Empfänger | leer; Sender bricht ab |
| 6 | ABORT_RX | Empfänger → Sender | leer; Empfänger bricht ab |

Nachrichten mit falscher Länge (z. B. ACCEPT in Version 1 mit Nutzdaten bzw. in Version 2 nicht genau 4 Byte, OFFER ohne Namen, leeres DATA) oder unbekannter Art werden verworfen (Monitor-Debug). Welches Format gilt, folgt aus der vereinbarten Modus-Version.

### OFFER ab Version 2 (bytegenau)

| Byte | Inhalt |
|------|--------|
| 0–3 | Größe der Datei, u32 big-endian |
| 4–35 | SHA-256 der ganzen Datei |
| 36 | Flags: Bit 0 = Strom ist raw-Deflate (RFC 1951, ohne zlib-Kopf); andere Bits 0 (sonst wird das Angebot verworfen) |
| 37–40 | Stromgröße, u32 big-endian (ungepackt: gleich der Dateigröße) |
| 41–44 | Strom-Kennung: erste 4 Byte der SHA-256 über die Strom-Byte |
| 45– | Dateiname UTF-8, beim Senden auf `min(200, max − 45)` Byte gekürzt (`OFFER_HEAD_V2 = 45`) |

**Strom.** Der Sender liest die Datei (≤ 10 MB) und packt probeweise die ersten `min(64 KB, Größe)` Byte (raw-Deflate, Stufe 6). Ist das Ergebnis höchstens 90 % so groß, wird die ganze Datei gepackt (im Speicher; bei Dateien bis 64 KB ist die Probe schon das Ergebnis) und Bit 0 gesetzt; sonst ist der Strom die Datei selbst. DATA trägt die Strom-Byte, der Fortschritt (`TransferInfo.done`) wird auf die Originalgröße umgerechnet (`strom_done × size / stromgröße`).

### Ablauf

- Je Sitzung ein Sendeplatz und ein Empfangsplatz, gleichzeitig: Dateien können in beide Richtungen zugleich laufen. Der Sender ordnet ACCEPT, REJECT und ABORT_RX seinem Sendeplatz zu, der Empfänger OFFER, DATA, END und ABORT_TX seinem Empfangsplatz. Nachrichten ohne passenden Platz werden mit Hinweis verworfen.
- Jedes OFFER bekommt genau eine Antwort (ACCEPT oder REJECT), in Reihenfolge. Endet ein eigenes Angebot vor seiner Antwort (Abbruch, Zeitgrenze), zählt der Sender es mit und verwirft entsprechend viele der nächsten Antworten; eine verspätete Antwort wird so nie dem nächsten Angebot zugeschrieben. ABORT_RX vor der Annahme gehört zu einer früheren Übertragung und wird verworfen.
- Sender: OFFER, dann Warten auf ACCEPT/REJECT. Nach ACCEPT DATA-Blöcke, zuletzt END. Höchstens `FILE_WINDOW_BLOCKS = 2` Dateiblöcke (DATA bzw. END) sind beim Link unbestätigt; der nächste folgt erst nach der AX.25-Bestätigung eines früheren. Fertig (`Done`) bedeutet: END ist per AX.25 bestätigt; ob die Prüfsumme beim Empfänger stimmte, erfährt der Sender nicht.
- Chat hat Vorrang: Ein CHAT-Block geht sofort an den Link und steht damit höchstens hinter zwei Dateiblöcken. Die Übertragung sperrt das Senden von Text nicht.
- Empfänger bei OFFER: Ablehnung (REJECT mit Grund), wenn der automatische Empfang aus ist („Gegenstelle nimmt keine Dateien automatisch an“), die Größe über der Grenze (10 MB) liegt, schon ein Empfang läuft oder die Datei nicht anlegbar ist. Sonst wird die Datei im Download-Ordner unter einem freien Namen angelegt und ACCEPT gesendet.
- END: Länge und SHA-256 werden geprüft; die Datei bleibt auch bei falscher Prüfsumme (Meldung). Mehr Daten als angekündigt → ABORT_RX.
- Abbruch durch den Nutzer je Richtung (`AbortTransfer` mit Richtung; ohne Richtung beide): ABORT_TX bzw. ABORT_RX; die Gegenstelle meldet „Gegenstelle hat abgebrochen“. Die andere Richtung läuft weiter. Beim Empfänger wird die Teildatei dann gelöscht.
- Zeitgrenze: 120 s (`TRANSFER_TIMEOUT_MS`) ohne Bestätigung bzw. ohne Daten → Fehlschlag, die Gegenstelle bekommt ABORT_TX/ABORT_RX.
- Modusende (BYE, Neuaufbau, Zielwechsel, Trennen): beide Plätze scheitern mit diesem Grund, es wird nichts mehr gesendet; eine angefangene Empfangsdatei bleibt liegen.
- Kompression: in Version 1 nur ohne. Ab Version 2 packt hamterm selbst (Strom, siehe oben). ZIP oder //COMP im Dialog wird beim Verfahren hamterm in beiden Versionen abgelehnt.

### Fortsetzen (ab Version 2)

- Teildatei: Der Empfänger schreibt die Strom-Byte in `<Ziel>.part` mit Begleitdatei `<Ziel>.part.json` (`{"protocol":"hamterm","size":…,"md5":null,"sha256":"<hex>","stream_size":…,"stream_tag":"<hex>","deflate":true|false}`, Hex klein). Das Ziel ist ein freier Name im Download-Ordner (`unique_path`).
- Bei jedem OFFER (Version 2) löscht der Empfänger zuerst hamterm-Teildateien samt Begleitdatei, deren Begleitdatei älter als 7 Tage ist (Änderungszeit); Teildateien anderer Verfahren (DIDADIT, YAPP) bleiben. Ein fortgesetzter Empfang schreibt die Begleitdatei neu (gilt dann als frisch).
- Danach sucht er eine Teildatei mit gleichem Verfahren, gleicher Größe, gleicher SHA-256, gleicher Stromgröße und gleicher Strom-Kennung, unabhängig vom Namen, mit `0 < vorhanden < Stromgröße` und nicht gerade von einem anderen Empfang offen. Treffer: ACCEPT mit den vorhandenen Byte, der Empfang hängt an. Sonst neue Teildatei, ACCEPT 0. Passt die Kennung nicht (anderer Strom, z. B. andere Sender-Version), beginnt der Empfang neu; die alte Teildatei bleibt unberührt.
- Sender: ACCEPT mit Offset `k ≤ Stromgröße` → DATA ab Strom-Byte `k`. Größer → ABORT_TX, Meldung „Fortsetzen nicht möglich“.
- Prüfungen beim Empfänger (Daten der Gegenstelle): Dateigröße ≤ 10 MB, Stromgröße ≤ 11 MB, ungepackt Stromgröße = Dateigröße (sonst REJECT „Datei zu groß“ bzw. „Empfang nicht möglich“); mehr Strom-Byte als angekündigt → ABORT_RX, Teildatei weg.
- END: Stromlänge prüfen (zu kurz → Fehlschlag, Teildatei weg). Gepackt: in das Ziel entpacken (Strom-weise, höchstens Dateigröße; mehr → Fehlschlag, Ziel und Teildatei weg); sonst umbenennen. Ist das Ziel inzwischen belegt, wird ein freier Name gewählt. Danach Größe und SHA-256 der Datei prüfen (falsch: Datei bleibt mit Meldung wie in Version 1), Teil- und Begleitdatei löschen.
- Die Teildatei bleibt (`TransferInfo.resumable = true`, „Teildatei verwerfen“ in der Oberfläche) bei Abbruch durch den Sender (ABORT_TX), Modusende, Zeitgrenze und Trennen; sie wird gelöscht beim Abbruch durch den Empfänger selbst (auch beim Ausschalten des Modus). Ein späteres Angebot derselben Datei setzt sie fort, auch in einer neuen Verbindung.
- Version 1 (5a-Gegenstelle): Datei direkt unter ihrem Namen, keine Teil- oder Begleitdatei, kein Fortsetzen; beim Abbruch (durch wen auch immer) wird die angefangene Datei gelöscht.
- Zustellmeldungen der Dateiblöcke erreichen die Oberfläche nicht; der Stand kommt als `Transfer`-Ereignis mit Verfahren `hamterm` (Fortschritt höchstens alle 500 ms, Anfang und Ende immer). Die Blöcke zählen in den Modus-Zählern mit.

### Bilder

- Bilder sind normale Dateien: Kein eigenes Nachrichtenformat, keine Kennung im Strom. Der Sender bereitet sie vorher auf (progressives JPEG ohne Metadaten), der Empfänger erkennt sie nur am Namen (`.jpg`/`.jpeg`).
- Vorschau beim Empfang (nur lokal, nichts auf der Funkstrecke): Die Oberfläche liest bei einem ungepackten Strom höchstens alle 2 s den bisherigen Inhalt von `<Ziel>.part` (bzw. am Ende `<Ziel>`), hängt `FF D9` an, falls es fehlt, und zeigt ihn als Bildkarte. Gepackte Ströme zeigt sie erst am Ende.
- Endet ein Empfang einer JPEG-Datei ohne Erfolg (Abbruch, Modusende, Zeitgrenze) bei ungepacktem Strom mit vorhandenen Byte, legt der Empfänger zusätzlich `<Stamm> (unvollständig).jpg` (Inhalt der Teildatei plus `FF D9`, freier Name) im Download-Ordner ab (`TransferInfo.incomplete`); die Teildatei bleibt bzw. wird wie oben behandelt.

## 8. Gepackter Chat (CHAT/1, ab Version 2)

Umsetzung: `crates/hamterm-app/src/hmode/zchat.rs` (Blöcke, Verlauf, Neuvorladen), `crates/hamterm-app/src/hmode/hzc.rs` (Codec „hzc1“).

### Nutzdaten (bytegenau)

```
Offset  Länge  Inhalt
0       1      Flag: Bit 0 = RESET (0x01), Bits 1..7 müssen 0 sein
1       n      hzc1-Bitstrom einer Nachricht (siehe unten), n ≥ 1
```

- Die Nutzdaten bleiben ≤ 250 Byte (Abschnitt 1). Der Sender schickt CHAT/1 nur, wenn `1 + n` kleiner ist als der Klartext des Stücks.
- Ein Block mit unbekannten Flag-Bits oder ohne Flag-Byte ist ein Fehler (Abschnitt 6: Modusende).

### Verlauf und Vorladen

- Beide Seiten führen je Richtung einen Verlauf. Er beginnt mit dem **Wörterbuch v1** (`crates/hamterm-app/src/hmode/dict/v1.txt`, 29 863 Byte UTF-8, Zeilenende CR, eingefroren: SHA-256 `af191f2f25857d72e46997742b52a5b5d177f0bc1685c9ac37f3cbd293138be4`). Die erste Zeile des Wörterbuchs nennt noch „deflate“; das stammt aus dem ersten Entwurf (Deflate wurde durch hzc1 ersetzt) und ist ohne Bedeutung, die Bytes gehören unverändert zum Wörterbuch.
- Jeder entpackte Block wird an den Verlauf angehängt; Verweise beziehen sich auf Wörterbuch + bisherigen Verlauf dieser Richtung.
- **RESET** (Flag 0x01): Vor dem Entpacken wird der Verlauf auf das Wörterbuch zurückgesetzt („neu vorladen“). Der Sender setzt RESET
  - beim ersten CHAT/1 nach einem roh gesendeten Stück (CHAT/0, oder ein Stück, das nicht gepackt wurde),
  - wenn der Klartext seit dem letzten Vorladen zusammen mit dem neuen Stück `RESET_AFTER = 16384` Byte überschreiten würde,
  - ab hamterm 0.10.3 auch beim ersten CHAT/1 nach Modusbeginn und beim ersten Stück, das mindestens 15 Minuten nach dem letzten Vorladen gesendet wird. So können Stationen, die später dazukommen oder ein Paket verpasst haben, bald mitlesen.
- Der Empfänger muss RESET jederzeit annehmen. Der erste Block nach Modusbeginn braucht kein RESET (beide Seiten beginnen beim Wörterbuch); ältere Versionen senden ihn ohne.
- Nach einem Fehler nimmt der Entpacker nur noch Blöcke mit RESET an (Sperre); die Engine beendet den Modus ohnehin beim ersten Fehler.

### Codec hzc1 (Bitstrom)

LZ77 über das Fenster Wörterbuch ‖ Verlauf mit **festen** kanonischen Huffman-Codes; es gibt keinen Tabellenkopf je Nachricht.

- Bits werden **MSB zuerst** gelesen und geschrieben (Bit 7 des ersten Byte zuerst). Huffman-Codewörter stehen mit ihrem ersten Bit vorn, Zusatzbits als Zahl mit dem höchstwertigen Bit vorn.
- Literal/Länge-Alphabet, 281 Symbole: 0..255 Literal-Byte, 256 Nachrichtenende (EOM), 257..280 Länge (Deflate-Längencodes 257..280: Basis `3 4 5 6 7 8 9 10 11 13 15 17 19 23 27 31 35 43 51 59 67 83 99 115`, Zusatzbits `0 0 0 0 0 0 0 0 1 1 1 1 2 2 2 2 3 3 3 3 4 4 4 4`; Länge 3..130).
- Nach jedem Längensymbol samt Zusatzbits folgt ein Abstandssymbol, Alphabet 30 Symbole (Deflate-Abstandscodes 0..29: Basis `1 2 3 4 5 7 9 13 17 25 33 49 65 97 129 193 257 385 513 769 1025 1537 2049 3073 4097 6145 8193 12289 16385 24577`, Zusatzbits `0 0 0 0 1 1 2 2 3 3 4 4 5 5 6 6 7 7 8 8 9 9 10 10 11 11 12 12 13 13`; Abstand 1..32768).
- Ein Verweis (Länge L, Abstand D) kopiert L Byte ab D Byte vor dem aktuellen Ende des Verlaufs (überlappend erlaubt, wie Deflate). D darf 32768 und die Länge des Verlaufs (inkl. Wörterbuch) nicht überschreiten.
- Nach EOM wird mit 0-Bits auf volle Byte aufgefüllt; danach folgt nichts mehr.
- Der Empfänger lehnt ab: ungültiges Codewort oder Datenende vor EOM, Abstand außerhalb, mehr als 1000 Byte Klartext je Block (`4 × 250`), Verlauf über Wörterbuch + 16384 Byte, ein ganzes Byte oder mehr nach EOM, Auffüllbits ≠ 0. Bei Ablehnung bleibt sein Verlauf unverändert.
- Wie der Sender eine Nachricht zerlegt (Suche, Wahl der Verweise), ist frei; hamterm zerlegt kostenoptimal (Hash-Ketten über 3 Byte, höchstens 128 Kandidaten, dynamische Programmierung über die Bitkosten).

### Huffman-Tabellen v1

- Beide Codes sind kanonisch wie in Deflate (RFC 1951, 3.2.2): Codewörter aufsteigend nach (Länge, Symbol) vergeben, Längen 1..15, jedes Symbol hat ein Codewort.
- Normativ sind die **Codelängen**: 281 Längen des Literal/Länge-Codes, dann 30 Längen des Abstandscodes, je ein Byte; SHA-256 über diese 311 Byte: `615b7795b8194a2d6aa2141b8a3835fe05e680aa6b29cbb3766712a7a9180120` (Test `tables_are_frozen`).
- Ableitung (beide Seiten berechnen sie einmal je Programmlauf aus dem Wörterbuch, deterministisch):
  1. Ausgangspunkt die Deflate-Festtabelle (Literal 0..143: 8 Bit, 144..255: 9, 256..279: 7, 280: 8; Abstand: 5 Bit).
  2. Das Wörterbuch wird an der ersten CR-Grenze ab der Dreiviertelmarke (`⌊3·len/4⌋`) geteilt: der Teil davor ist Verlauf, der Rest wird zeilenweise (je Zeile mit CR) als Nachrichten mit den aktuellen Tabellen zerlegt, wie es der Sender tut. Gezählt werden alle Literal-, Längen- und Abstandssymbole und je Zeile ein EOM; jedes Symbol erhält zusätzlich +1.
  3. Aus den Häufigkeiten wird je Alphabet ein Huffman-Baum gebaut (Gleichstand nach Symbolnummer, innere Knoten nach den Blättern nummeriert). Ist ein Codewort länger als 15 Bit, werden alle Häufigkeiten halbiert (mindestens 1) und neu gebaut.
  4. Schritte 2 und 3 laufen zweimal; das Ergebnis des zweiten Durchgangs sind die Tabellen v1.
- Weil die Ableitung von der Zerlegung des Senders abhängt, muss eine fremde Umsetzung nicht ableiten: Sie darf die Codelängen als feste Tabelle übernehmen (Prüfung über den Hash oben).
- Die Codelängen v1 vollständig (normativ; Test `doc_lists_frozen_code_lengths` prüft, dass diese Tabelle der eingebauten entspricht). Symbol 256 ist EOM, 257..280 die Längencodes:

```
Literal/Länge (Symbole 0..280, je Zeile 16):
11 11 11 11 11 11 11 11 11 11 11 11 11 5 11 11
11 11 11 11 11 11 11 11 11 11 11 11 11 11 11 11
9 10 11 11 11 11 11 10 11 11 11 11 7 8 5 11
11 9 10 9 10 10 11 9 10 11 8 11 11 11 11 8
11 9 8 10 11 10 11 9 8 9 10 10 11 9 9 10
9 11 10 8 10 10 11 9 11 10 11 11 11 11 11 11
11 6 6 8 6 6 9 9 8 7 9 8 7 7 7 6
8 11 7 6 7 7 9 8 9 8 9 11 11 11 11 11
11 11 11 11 10 11 11 11 11 11 11 11 11 11 11 11
11 11 11 11 11 11 11 11 11 11 11 11 11 11 11 11
11 11 11 11 10 11 11 11 11 11 11 11 11 11 11 11
11 11 11 11 11 11 11 11 11 11 11 11 11 11 11 11
11 11 11 10 11 11 11 11 11 11 11 11 11 11 11 11
11 11 11 11 11 11 11 11 11 11 11 11 11 11 11 11
11 11 11 11 11 11 11 11 11 11 11 11 11 11 11 11
11 11 11 11 11 11 11 11 11 11 11 11 11 11 11 11
4 4 4 3 4 4 4 6 5 6 7 8 8 8 11 10
11 11 11 11 11 11 10 10 10

Abstand (Symbole 0..29):
9 9 9 9 6 6 4 5 4 5 5 6 5 6 5 6
5 5 5 5 5 5 4 4 4 4 4 4 4 7
```

### Mitlesen: Kompression ist keine Verschlüsselung

- Gepackter Chat hat keinen Schlüssel, kein Geheimnis und keine Daten je Verbindung. Wörterbuch, Codetabellen und Verfahren stehen vollständig in diesem Abschnitt; jede Station, die eine Verbindung mithört, kann den Text wiederherstellen. Die Signatur (Version 3) hängt nur ein Prüfzeichen an, der Inhalt bleibt lesbar. Inhalte verbirgt allein die gesondert freizuschaltende Notfall-Verschlüsselung (Kanal SEC, Abschnitt 9.6).
- Der Monitor von hamterm entpackt gepackten Chat für eigene und fremde Verbindungen allein aus den beobachteten Frames (`crates/hamterm-app/src/monitor_chat.rs`): je Richtung (Port, Quelle, Ziel) ein Verlauf wie beim Empfänger. I-Frames gehen in der Reihenfolge von N(S) ein; Wiederholungen (gleiche N(S) und gleicher Inhalt) ändern den Verlauf nicht und zeigen den schon entpackten Text. SABM/UA/DISC/DM und eine Annahmezeile des Modus setzen beide Richtungen auf das Wörterbuch zurück. Fehlt ein Frame, warten die folgenden, bis es wiederholt wird. Bestätigt die Gegenseite mit N(R) ein Frame, das der Monitor nicht gehört hat, kommt es nicht mehr: Der Verlauf gilt dann als verloren. N(S) zählt nur modulo 8; ohne diese Prüfung hielte der Monitor nach verpassten Frames ein neues Frame für das erwartete und zeigte falschen Text. Nach einem verlorenen Verlauf und beim Einstieg mitten in einer Verbindung wartet er auf den nächsten Block mit RESET. Ein Block wird zuerst ganz entpackt (Version 2), sonst ohne die letzten 8 Byte (Prüfzeichen, Version 3); hzc1 lehnt Daten nach dem Nachrichtenende ab, die beiden Fälle sind eindeutig.
- Anzeige: Die Zeile des Frames zeigt die Nutzdaten des Blocks so, wie sie über die Luft gehen (gepackt bzw. Dateidaten unverändert); bei gepacktem Chat steht im selben Eintrag darunter der Klartext (`MonitorEntry.plain`) bzw. „Verlauf fehlt“ (`plain_missing`). Dateien (FILE) zeigt der Monitor nur als übertragene Bytes; ihr Inhalt ist Standard-Deflate (raw, RFC 1951) bzw. ungepackt.

## 9. Sicherheit (Version 3)

**Wozu Verschlüsselung (Inhaltsschutz)?** Im Amateurfunk dürfen Aussendungen grundsätzlich nicht verschlüsselt werden; daran ändert hamterm nichts. Im Not- und Katastrophenfall kann es aber nötig sein, Patientendaten, Personenlisten oder Lagemeldungen mit personenbezogenen Angaben zu übermitteln. Dann kann der Datenschutz verlangen, dass diese Inhalte nicht für jeden lesbar sind. Für genau diesen Fall gibt es den Inhaltsschutz: ab Werk aus, erst nach Bestätigung eines Rechtshinweises freigeschaltet und hier vollständig beschrieben. Ob und wann er zulässig ist, regeln die Bestimmungen des jeweiligen Landes; die Verantwortung liegt bei der sendenden Station. Die Signatur ist keine Verschlüsselung und immer aktiv.

Gilt nur bei vereinbarter Version ≥ 3 (Abschnitt 5). Mit einer Gegenstelle auf Version 2 oder 1 läuft alles wie dort, ohne Signatur und ohne Verschlüsselung (Hinweis siehe 9.9). Bausteine: Ed25519 (`ed25519-dalek` 2, Prüfung mit `verify_strict`), X25519 (`x25519-dalek` 2), SHA-256, HKDF-SHA256, HMAC-SHA256, ChaCha20-Poly1305, Argon2id. Zufall nur aus dem Betriebssystem (`OsRng`). Alle Zahlen big-endian. `‖` = Aneinanderhängen, `00` = ein Byte 0x00.

### 9.1 Rufzeichen, Stationsschlüssel, Fingerabdruck, Prüfcode

- **Rufzeichen** in HELLO und Signaturen: ohne SSID, Großbuchstaben, nur `A–Z 0–9`, 1..6 Zeichen (AX.25-Adressfeld). `OE2WAO-8` → `OE2WAO`.
  - **gemeldetes Rufzeichen** = das eigene Rufzeichen der Verbindung (bei mehreren eigenen Rufzeichen das, mit dem diese Verbindung läuft, seit 0.8.0), von der Station selbst im HELLO angegeben und mit dem Stationsschlüssel dieses Rufzeichens signiert;
  - **gesehenes Rufzeichen** = wie die eigene Seite die Gegenstelle auf der Verbindung sieht: die Gegenadresse des Links bzw. nach einer Weiterverbindung über einen Knoten das gemeldete Ziel (`*** connected to …`), jeweils ohne SSID. Über Knoten kann das ein anderes Rufzeichen sein (Knoten- oder Ausweichrufzeichen).
  - Vertrauen, Anzeige und Prüfcode beziehen sich immer auf das **signierte gemeldete** Rufzeichen der Gegenstelle.
- **Stationsschlüssel:** ein Ed25519-Schlüsselpaar je eigenem Rufzeichen ohne SSID. Öffentlicher Schlüssel = `id` (32 Byte).
- **Fingerabdruck:** `SHA-256(id)[0..8]`, Anzeige hex klein in Vierergruppen: `a1b2 c3d4 e5f6 0718`.
- **Prüfcode** (vorlesbar, für ein Paar auf beiden Seiten gleich): je Schlüssel ein Teil
  ```
  h_0     = SHA-256("hamterm-pruefcode-v1" ‖ pk)
  h_i     = SHA-256(h_(i−1) ‖ pk)      für i = 1 … 65535   (insgesamt 2^16 SHA-256-Durchläufe)
  Teil(pk) = h_65535[0..8] als u64 mod 10^16, 16 Dezimalziffern mit führenden Nullen
  ```
  Prüfcode = `Teil(min(pkA, pkB)) ‖ Teil(max(pkA, pkB))` (min/max byteweise verglichen), Anzeige 8 Gruppen à 4 Ziffern: `1234 5678 9012 3456 7890 1234 5678 9012`. Je Schlüssel ein eigener Teil: Ein Mann in der Mitte muss für jede Seite gezielt den Teil eines fremden Schlüssels treffen (zweites Urbild) statt nur irgendein Paar gleicher Codes für seine beiden eigenen Schlüssel zu finden (Geburtstag). Restliche Stärke: ein Teil hat ≈ 2^53 Werte, mit 2^16 Durchläufen je Versuch kostet ein Treffer im Mittel ≈ 2^69 SHA-256-Berechnungen (plus 2^53 Schlüsselerzeugungen) je Seite. Kosten für den Nutzer: einmal ≈ 2^16 Hashes je Anzeige (auf dem Pi etwa 0,1 s).

### 9.2 Steuerblöcke (Kanal 0 CTRL, ab Version 3)

| Art | Name | D (Nutzdaten ohne Prüfzeichen) | L |
|-----|------|--------------------------------|---|
| 0 | BYE | leer | 0 vor, 8 nach dem Handshake |
| 1 | HELLO | siehe 9.3 (ohne Prüfzeichen) | 133..143 bzw. 205..215 |
| 2 | ENC_REQ | Auswahl: `01` = Stationsschlüssel, `02 ‖ Kennung (4)` = Gruppenschlüssel | 9 bzw. 13 |
| 3 | ENC_ACK | Auswahl der beantworteten ENC_REQ (unverändert zurück) | 9 bzw. 13 |
| 4 | ENC_NO | Grund (1): 1 Notfallfunktionen aus, 2 Schlüssel strittig, 3 Gruppe unbekannt, 4 abgelehnt durch Nutzer, 5 keine Antwort | 9 |
| 5 | ENC_OFF | leer | 8 |
| 6 | CONFIRM | leer (Schlüsselbestätigung der annehmenden Seite, 9.3) | 8 |

Falsche Längen, unbekannte Auswahl- oder Grundwerte und Arten über 6 werden verworfen (Monitor-Debug). Monitor siehe Abschnitt 4.

### 9.3 Handshake

Rollen: **A** = anbietende Seite (sendet `[hamterm:mode? 3]`), **B** = annehmende Seite. `v_off` = Version in A's Angebotszeile, `v_agr` = vereinbarte Version in B's Annahmezeile (hier 3), je 1 Byte.

HELLO-Nutzdaten (CTRL/1, ohne Prüfzeichen), `c1`, `c2` ∈ 1..6:

```
Länge  Inhalt
1      Flags: Bit 0 = KEYCHANGE folgt; Bits 1..7 müssen 0 sein
1      c1
c1     gemeldetes eigenes Rufzeichen
1      c2
c2     gesehenes Rufzeichen der Gegenstelle (9.1)
32     eph: flüchtiger öffentlicher X25519-Schlüssel (je Handshake neu)
32     id: öffentlicher Ed25519-Stationsschlüssel
8      nur mit Bit 0: old_fp = Fingerabdruck des bisherigen Stationsschlüssels
64     nur mit Bit 0: sig_old (Schlüsselwechsel, 9.9)
64     sig: Ed25519-Signatur mit id (siehe unten)
```

Länge `131 + c1 + c2` (ohne KEYCHANGE, 133..143) bzw. `203 + c1 + c2` (mit, 205..215); bei 6-stelligen Rufzeichen 143 bzw. 215 Byte. `HELLO_x⁻` = Nutzdaten ohne die letzten 64 Byte (`sig`).

Signierte Daten (`'A'` = `41`, `'B'` = `42`):

```
sig_B über  "hamterm-hello-v1" ‖ 'B' ‖ v_off ‖ v_agr ‖ HELLO_B⁻
sig_A über  "hamterm-hello-v1" ‖ 'A' ‖ v_off ‖ v_agr ‖ HELLO_A⁻ ‖ HELLO_B
```

`HELLO_B` in `sig_A` vollständig, samt `sig_B`. Damit deckt `sig_B` B's gemeldetes Rufzeichen und das von B gesehene Rufzeichen von A, `sig_A` A's gemeldetes Rufzeichen, das von A gesehene von B sowie (über HELLO_B) B's gemeldetes und B's gesehenes Rufzeichen von A. Die Versionen in der Signatur verhindern, dass ein Angreifer ein Angebot unbemerkt auf eine niedrigere Version ≥ 3 herabsetzt; KEYCHANGE ist mit unterschrieben.

Ablauf:

1. B sendet direkt hinter seiner Annahmezeile `[hamterm:mode 3]` im selben Paket HELLO_B.
2. A prüft HELLO_B: Länge, Flags, Rufzeichenformat, `sig_B` (mit `id_B`, eigenem `v_off`, empfangenem `v_agr`), ggf. KEYCHANGE. Fehler → BYE (ohne Prüfzeichen), Modus aus, Grund „Authentisierung fehlgeschlagen“, Verbindung bleibt als Terminal. Sonst erzeugt A `eph_A`, sendet HELLO_A und leitet die Sitzungsschlüssel ab (9.4). Prüfzeichen trägt A erst ab dem Abschluss (gültiges CONFIRM, Punkt 4); bis dahin sendet A außer HELLO_A höchstens ein BYE ohne Prüfzeichen.
3. B prüft HELLO_A ebenso (inkl. seines eigenen HELLO_B in `sig_A`). Fehler → BYE ohne Prüfzeichen, Grund wie oben. Sonst leitet B ab und sendet sofort **CONFIRM** (CTRL/6, nur Prüfzeichen, Zähler B>A = 0). Für B ist die Gegenstelle ab hier authentisiert.
4. Für A ist die Gegenstelle erst nach einem gültigen CONFIRM authentisiert (vorher Anzeige „Authentisierung läuft“, keine Echtheitsanzeige, keine ENC_REQ, kein Eintrag im Vertrauensspeicher). Der erste Block von B nach HELLO_B muss CONFIRM mit gültigem Prüfzeichen für Zähler 0 sein (hier kein Fenster nach 9.5). Ein anderer Block, ein falsches Prüfzeichen oder kein CONFIRM innerhalb der Absprache-Zeitgrenze `max(30 s, T1 × N2 + 10 s)` → BYE ohne Prüfzeichen, Modus aus, Grund „Authentisierung fehlgeschlagen“ bzw. „Authentisierung: keine Antwort“. Ebenso bei B, wenn HELLO_A nicht innerhalb dieser Frist kommt.

Rufzeichen-Abgleich (nach erfolgreicher Prüfung, beide Seiten): Weicht das eigene gesehene Rufzeichen der Gegenstelle von ihrem gemeldeten ab, läuft der Modus weiter mit dem sichtbaren Hinweis „Gegenstelle meldet sich als <gemeldet>, verbunden über <gesehen>“. Weicht das von der Gegenstelle gesehene eigene Rufzeichen vom eigenen gemeldeten ab, Hinweis „Gegenstelle sieht dich als <gesehen>“. Beides ist über Knoten möglich und kein Abbruchgrund; vertraut wird dem signierten gemeldeten Rufzeichen.

- CONFIRM ist die Schlüsselbestätigung: Ein wiederholtes (aufgezeichnetes) HELLO_B hat eine gültige Signatur, aber wer es einspielt, kennt den geheimen Teil von `eph_B` nicht und kann kein gültiges CONFIRM bilden. In der Gegenrichtung schützt `sig_A` über das frische `eph_B`.
- Bis zum Abschluss (A: gültiges CONFIRM, B: CONFIRM gesendet) sendet keine Seite CHAT- oder FILE-Blöcke; Eingaben warten so lange in der Warteschlange und gehen danach mit Prüfzeichen hinaus. Die Engine meldet für eine wartende Eingabe sofort eine Platzhalter-Sende-Id; `Delivered` kommt später mit dieser Id. Endet der Modus vor dem Abschluss (Fehler, Zeitgrenze, BYE), gehen wartende Eingaben als normaler Terminaltext hinaus (die Gegenstelle ist nach dem BYE wieder im Terminalbetrieb). Dateien lassen sich vor dem Abschluss nicht senden („hamterm-Modus wird gerade abgesprochen – bitte kurz warten“).
- Vor dem Abschluss nimmt jede Seite nur den erwarteten Handshake-Block an (A: HELLO_B, dann CONFIRM; B: HELLO_A) und ein BYE; jeder andere Block (auch CHAT, FILE, SEC, andere CTRL-Arten) → BYE ohne Prüfzeichen, Grund „Authentisierung fehlgeschlagen“. Fristen (je `max(30 s, T1 × N2 + 10 s)`): A für HELLO_B ab der Annahmezeile, für CONFIRM ab dem Senden von HELLO_A; B für HELLO_A ab dem Senden von HELLO_B.
- Ein HELLO oder CONFIRM nach abgeschlossenem Handshake wird verworfen (Debug; ohne gültiges Prüfzeichen zählt es in `tag_failures`). Jeder neue Modusbeginn (auch in derselben Verbindung) macht einen neuen Handshake mit neuen flüchtigen Schlüsseln; eine Sitzung wird nie in einen neuen Modus übernommen, Zähler beginnen dort wieder bei 0 unter neuen Schlüsseln.
- Vor dem Abschluss des Handshakes wird ein BYE ohne Prüfzeichen (L = 0) angenommen. Ein eigenes BYE vor dem Abschluss geht immer ohne Prüfzeichen hinaus, danach immer mit.
- Version: A erwartet HELLO_B nur, wenn die Annahmezeile `v_agr ≥ 3` nennt (`v_agr ≤ v_off` wie in Abschnitt 6); B sendet HELLO_B nur bei `v_agr ≥ 3`, sonst gilt Version ≤ 2 ohne Handshake. Ist bei B der Stationsschlüssel nicht verfügbar, nimmt B höchstens mit 2 an.
- **Budget** (6-stellige Rufzeichen, Paketlänge 256; Blöcke = 6 + L):
  - A→B: Angebotszeile 18 B (Paket 1) + HELLO_A 149 B (Paket 2) = 167 B; mit KEYCHANGE 18 + 221 = 239 B.
  - B→A: Annahmezeile 17 B + HELLO_B 149 B = 166 B (Paket 1), CONFIRM 14 B (Paket 2) = 180 B; mit KEYCHANGE 17 + 221 = 238 B in Paket 1, gesamt 252 B.
  - Gemessen in der Nachbildung (1200 Baud, `radio_v3_handshake_budget`, erster Kontakt, ohne KEYCHANGE): A→B 2 Pakete, 167 B; B→A 2 Pakete, 180 B; keine Wiederholungen. 40-Zeichen-Chat mit Prüfzeichen: 34 B Info-Feld.
  - Grenzen ≤ 400 B (bekannt) bzw. ≤ 600 B (erster Kontakt), ≤ 2 Pakete je Richtung: eingehalten. Paket 1 von B bleibt auch mit KEYCHANGE ≤ 256 B (deshalb nur Fingerabdruck statt ganzem alten Schlüssel). Bei kleinerer Paketlänge teilt der Link den HELLO-Block (der Dekoder setzt ihn zusammen, Abschnitt 3); die Byte bleiben, die Paketzahl steigt.

### 9.4 Schlüsselableitung

```
dh  = X25519(eph_eigen_geheim, eph_Gegenstelle)     alles 0 → „Authentisierung fehlgeschlagen“
th  = SHA-256(HELLO_B ‖ HELLO_A)                     vollständige Nutzdaten beider HELLO
k_x = HKDF-SHA256(salt = th, ikm = dh, info = "hamterm-v3 " ‖ x), 32 Byte
x ∈ { "mac A>B", "mac B>A", "enc A>B", "enc B>A", "group" }
```

- `k_group` ist nur Eingangsmaterial für Gruppen-Sitzungsschlüssel (9.8), damit `dh` nicht aufgehoben werden muss.
- Die geheimen flüchtigen Schlüssel und `dh` werden sofort nach der Ableitung gelöscht (Vorwärtssicherheit). `th` bleibt für 9.8, die Schlüssel `k_*` bis zum Ende des Nachlaufs (Abschnitt 6), dann werden sie gelöscht.

### 9.5 Prüfzeichen

Nach dem Handshake trägt **jeder** Block der eigenen Richtung außer SEC (also CTRL, CHAT, FILE) am Ende ein Prüfzeichen; der erste ist bei B das CONFIRM, bei A der erste Block nach HELLO_A.

```
Nutzdaten = D ‖ T          L = |D| + 8 ≤ 250
T = HMAC-SHA256(k_mac der Senderichtung, Zähler (u64) ‖ H ‖ D)[0..8]
```

- **Zähler** je Richtung ab 0, gemeinsam für Blöcke mit Prüfzeichen und SEC-Blöcke: Jeder gesendete Block verbraucht genau einen Wert seiner Richtung, auch CONFIRM und ENC_*. Kein Zurücksetzen innerhalb einer Sitzung.
- **Prüfen beim Empfang** (erwarteter Zähler `r`): Für `c = r, r+1, …, r+7` (`TAG_WINDOW = 8`) wird T in Konstantzeit verglichen; beim ersten Treffer gilt der Block als bestätigt und `r = c + 1`. Kein Treffer: Block „nicht bestätigt“, `r` bleibt. So bringt ein eingeschleuster Block die folgenden echten Blöcke nicht aus dem Tritt, und ältere Zählerstände (Wiederholung aufgezeichneter Blöcke) werden nie angenommen.
- **Zählerlücke** (Treffer mit `c > r`): Auf einer Verbindung mit Reihenfolge und Vollständigkeit ist das nie normal – `c − r` echte Blöcke fehlen oder wurden ersetzt. Folgen: sichtbare Systemzeile „<c − r> Blöcke fehlen“, `tag_failures` steigt um `c − r` abzüglich der seit dem letzten bestätigten Block schon als nicht bestätigt gezählten Blöcke (mindestens 0), ein laufender Dateiempfang endet mit ABORT_RX (Grund lokal „Daten fehlen“, Teildatei bleibt fortsetzbar), und der Chat-Entpacker der Richtung wird gesperrt (siehe unten).
- Ein Block wird erst nach dem Prüfen ausgewertet. **Nicht bestätigt** heißt je Kanal:
  - CHAT/0: Text erscheint markiert („nicht bestätigt“). CHAT/1: wird probeweise mit dem aktuellen Verlauf entpackt, ohne den Verlauf zu ändern, und markiert angezeigt (nicht entpackbar → Systemzeile „nicht lesbarer Block“).
  - FILE: Block verworfen, sonst nichts (ein eingeschleuster Block ohne Lücke bricht keine Übertragung ab). Fehlt dadurch ein echter Block, zeigt das der nächste bestätigte Block als Zählerlücke (Abbruch siehe oben).
  - CTRL: verworfen, außer BYE: Ein BYE beendet den Modus auch ohne gültiges Prüfzeichen (sicherer Ausfall, dadurch wird nichts vertrauenswürdiger), Systemzeile „Modus beendet (nicht bestätigt)“ (die Oberfläche hält das als dauerhaftes Abzeichen am Tab fest). Ein BYE mit gültigem Prüfzeichen, aber D ≠ leer gilt ebenso als nicht bestätigt. ENC_REQ/ENC_ACK/ENC_NO/ENC_OFF ohne gültiges Prüfzeichen ändern nie den Zustand.
  - SEC ohne vereinbarte Verschlüsselung (kein angenommener Schlüssel, 9.6 Punkt 7): nicht lesbar, ohne Öffnungsversuch; zählt wie ein nicht bestätigter Block (auch für den Lückenzuschlag).
  - Jeder nicht bestätigte Block zählt in `tag_failures` (Info-Spalte).
- **Eingeschleust oder verfälscht:** Ein eingeschleuster Block verbraucht keinen Zählerwert des Senders; die echten Blöcke danach kommen ohne Lücke. Ein verfälschter echter Block dagegen hat seinen Wert beim Sender verbraucht: Der nächste echte Block trifft mit Lücke 1 (ohne weiteren Zuschlag, der verfälschte ist schon gezählt), es folgen Systemzeile, ggf. Abbruch des Dateiempfangs und Sperre des Entpackers wie bei jeder Lücke. War der verfälschte Block gepackter Chat, endet der Modus deshalb beim nächsten CHAT/1 ohne RESET mit „Kompressionsfehler“.
- **Gepackter Chat und Zählerlücke:** Nach einer Lücke kann ein CHAT/1-Block fehlen, den der Sender schon in seinen Verlauf genommen hat. Der Entpacker der Richtung wird deshalb gesperrt und nimmt nur noch CHAT/1 mit RESET an (Abschnitt 8); ein bestätigter CHAT/1 ohne RESET beendet dann den Modus mit „Kompressionsfehler“. Ohne Lücke (der falsche Block war eingeschleust) bleibt der Verlauf unberührt. So zeigt hamterm nie mit gültigem Prüfzeichen einen Text an, der aus einem abweichenden Verlauf entpackt wurde.
- **Text außerhalb von Blöcken** (Knotentext, eingestreute Zeilen) ist nicht signiert und erscheint im Modus mit Version 3 (auch während des Handshakes) entsprechend markiert, nie unter der Echtheitsanzeige der Station.
- **Nachlauf:** Blöcke im Nachlauf (Abschnitt 6) werden mit der Sitzung des beendeten Modus geprüft bzw. entschlüsselt; was nicht passt, wird wie oben markiert bzw. verworfen (eine Lücke sperrt den Entpacker des Nachlaufs). SEC-Blöcke erscheinen nie als Text. Endete der Modus vor dem Abschluss des Handshakes, gibt es keine Sitzung: Chat-Blöcke im Nachlauf werden dann verworfen, nie als Text gezeigt (ihre letzten 8 Byte wären ein Prüfzeichen).
- **Größen:** Chat-Stücke und FILE-Blöcke (DATA, und `max` für den Dateinamen im OFFER, Abschnitt 7) haben in Version 3 höchstens `min(250, paclen − 6) − 8` Byte D, unter Verschlüsselung höchstens `min(250, paclen − 6) − 17` Byte innere Nutzdaten (9.7). Maßgeblich ist der Zustand beim Senden des einzelnen Blocks; wird mitten in einer Übertragung umgeschaltet, sind die folgenden DATA-Blöcke entsprechend kleiner bzw. größer.

### 9.6 Verschlüsselung: Ablauf

Nur mit eingeschalteten Notfallfunktionen beider Seiten, nur nach abgeschlossenem Handshake (bei A nach CONFIRM) und nur zu einem nicht strittigen Schlüssel.

1. Die anfragende Seite sendet ENC_REQ mit der Auswahl (Stationsschlüssel oder Gruppen-Kennung). Je Seite ist höchstens eine Anfrage offen.
2. Die Gegenstelle antwortet automatisch mit ENC_NO, wenn ihre Notfallfunktionen aus sind (1), sie den Schlüssel der anfragenden Seite als strittig führt (2) oder die Gruppe nicht kennt (3). Sonst fragt sie den Nutzer („OE2WAO möchte verschlüsseln“ [Annehmen] [Ablehnen]) bzw. nimmt mit „Verschlüsselung automatisch annehmen“ sofort an. Ablehnen → ENC_NO 4; keine Entscheidung in 60 s → ENC_NO 5 (beide Oberflächen melden „keine Antwort“). Annehmen → ENC_ACK mit derselben Auswahl.
3. Die annehmende Seite verschlüsselt ab dem Block nach ihrem ENC_ACK, die anfragende ab dem Empfang des ENC_ACK. Ein ENC_ACK ohne offene Anfrage oder mit anderer Auswahl wird verworfen. Die anfragende Seite gibt nach `60 s + max(30 s, T1 × N2 + 10 s)` ohne Antwort auf (Meldung „keine Antwort“) und sendet ENC_OFF, damit eine Gegenstelle, deren ENC_ACK unterwegs ist, wieder ausschaltet; ein späteres ENC_ACK wird verworfen.
4. Kreuzen sich zwei ENC_REQ, gilt die von A: B zieht seine eigene zurück und beantwortet die von A, A verwirft die von B.
5. ENC_OFF (jede Seite) beendet die Verschlüsselung für beide: die sendende Seite ab dem Block nach ENC_OFF, die andere ab dem Empfang. Danach bleibt bei der empfangenden Seite das Eingabefeld gesperrt mit „Verschlüsselung beendet – Klartext senden?“, bis der Nutzer bestätigt. Gleiches gilt, wenn der Modus endet, während die Verschlüsselung an war. Ein Wechsel des Schlüssels geht über ENC_OFF und eine neue ENC_REQ.
6. Verschlüsselt werden CHAT- und FILE-Blöcke (auch mitten in einer Übertragung, ab dem nächsten Block); CTRL bleibt Klartext mit Prüfzeichen.
7. **Empfangszustand je Richtung** (Gegenstelle → eigene Seite): `Klartext`, `Station` oder `Gruppe G`. Er wechselt am eigenen Umschaltpunkt (ENC_ACK gesendet bzw. empfangen, ENC_OFF gesendet bzw. empfangen). Angenommen wird nur der Zustand, der für den jeweiligen Block gilt:
   - Vor dem eigenen Umschaltpunkt nur der bisherige Zustand.
   - Ab dem eigenen Umschaltpunkt der neue; der bisherige nur noch für Blöcke, die die Umschaltung gekreuzt haben, also bis zum ersten Block der Gegenstelle im neuen Zustand (die Reihenfolge ist gesichert), längstens bis zur Absprache-Zeitgrenze `max(30 s, T1 × N2 + 10 s)` nach dem eigenen Umschaltpunkt. Danach wird der alte Zustand nie mehr angenommen.
   - Ein SEC-Block unter einem anderen als dem angenommenen Schlüssel (z. B. Stationsschlüssel, nachdem eine Gruppe gewählt wurde) gilt als nicht lesbar (9.7) und wird nie als verschlüsselt angezeigt. Ein bestätigter Klartext-Block, während `Station` oder `Gruppe` gilt, erscheint mit Warnung „unverschlüsselt empfangen“ – auch ein gekreuzter (im Kreuzungsfenster angenommen, aber trotzdem gewarnt). Die Warnung gilt nur für CHAT- und FILE-Blöcke, nie für CTRL (Steuerblöcke bleiben immer Klartext mit Prüfzeichen).
   - **ENC_ACK-Wettlauf:** Hat die anfragende Seite wegen Zeitablauf selbst ENC_OFF gesendet (Punkt 3), öffnet sie SEC-Blöcke unter dem angefragten Schlüssel noch bis zum ersten Klartextblock der Gegenstelle, verwirft sie mit Systemzeile und zählt `r` weiter (so entsteht keine Kaskade „Blöcke fehlen“).
8. Der Empfänger kennzeichnet **jeden Block einzeln** mit dem tatsächlich verwendeten Schlüssel: „verschlüsselt (Stationsschlüssel)“, „verschlüsselt (Gruppe <Name>)“ oder unverschlüsselt.

Präzisierungen (Umsetzung `crates/hamterm-app/src/engine/hmode/enc.rs`):

- **Vertrauen** wird bei jeder Entscheidung frisch aus dem Vertrauensspeicher gelesen (eigene Anfrage senden, ENC_REQ beantworten, Annehmen nach der Rückfrage), nie aus dem Stand beim Handshake. Ohne Speicher bzw. Eintrag gilt vorsichtig „strittig“. Wird der Schlüssel während der Verschlüsselung strittig (Nutzerentscheidung), sendet die eigene Seite ENC_OFF und sperrt die Eingabe; eine offene Anfrage der Gegenstelle bekommt ENC_NO 2, eine eigene wird aufgegeben (ENC_OFF wie in Punkt 3).
- **Eine Anfrage** ist nur möglich, wenn die Verschlüsselung in keiner Richtung läuft und keine Anfrage (eigene oder der Gegenstelle) offen ist. Eine ENC_REQ, während die Verschlüsselung läuft oder schon eine Anfrage der Gegenstelle auf die Entscheidung wartet, wird verworfen. Gekreuzte Anfragen (Punkt 4): B zieht seine zurück, ohne ENC_OFF (sie wurde nie angenommen).
- **ENC_OFF ohne laufende Verschlüsselung** zieht eine wartende Anfrage der Gegenstelle zurück (Rückfrage schließt); sonst wird es ignoriert.
- **Notfallfunktionen ausgeschaltet:** laufende Verschlüsselung → ENC_OFF; wartende Anfrage der Gegenstelle → ENC_NO 1; eigene offene Anfrage → aufgeben (ENC_OFF). Die eigene Seite sperrt dabei nicht (der Nutzer hat selbst ausgeschaltet), die Gegenstelle schon (Punkt 5).
- **Automatische Zeilen** (Kennzeile, Stationsdaten, Login- und SysOp-Automatik) gehen nie verschlüsselt hinaus und sind von der Sperre nicht betroffen; verschlüsselt werden nur CHAT- und FILE-Blöcke.
- **Sperre** (Punkt 5): gilt für Eingaben und Dateien (beide werden mit „Verschlüsselung beendet – Klartext senden?“ abgewiesen, es geht nichts hinaus). Eine laufende eigene Dateiübertragung hält an: Solange die Sperre gilt, sendet der Sender keine DATA- oder END-Blöcke (Systemzeile „Dateiübertragung angehalten – Verschlüsselung beendet“); nach der Bestätigung läuft sie im Klartext weiter. Läuft dabei die Frist der Übertragung ab (Abschnitt 7), endet sie wie sonst mit ABORT_TX; der Empfänger behält die Teildatei, ein erneutes Senden setzt fort (ab Version 2). Sie entsteht bei ENC_OFF der Gegenstelle, beim Modusende während laufender Verschlüsselung (gleich wodurch) und wenn der Schlüssel strittig wird; nie nach einem eigenen ENC_OFF. Sie gilt auch nach dem Modusende weiter und endet nur mit der Bestätigung des Nutzers („Klartext senden“).
- **Kreuzungsfenster:** Es beginnt am eigenen Umschaltpunkt und dauert bis zum ersten SEC-Block der Gegenstelle unter dem neuen Schlüssel bzw. (beim Ausschalten) bis zu ihrem ersten bestätigten Klartext-CHAT/FILE-Block, längstens `max(30 s, T1 × N2 + 10 s)`. Mehrere Schlüssel werden in der Reihenfolge aktueller Zustand, bisheriger Zustand (nur im Fenster), Wettlauf-Schlüssel versucht; ein Block, der unter keinem öffnet, zählt genau einmal als nicht bestätigt.
- **ENC_ACK-Wettlauf:** Der Wettlauf endet beim ersten bestätigten Klartext-CHAT/FILE-Block der Gegenstelle oder mit einer neuen Vereinbarung (nicht schon mit einer neuen Anfrage). Für `max(30 s, T1 × N2 + 10 s)` nach dem Aufgeben ist keine neue eigene Anfrage möglich, damit ein verspätetes ENC_ACK der alten Anfrage nicht der neuen zugeschrieben wird. Lässt sich ein eigenes ENC_ACK nicht senden, bleibt die Anfrage der Gegenstelle offen (Rückfrage, nach Ablauf ENC_NO 5). Ein verspätetes ENC_ACK (ohne offene Anfrage) wird verworfen; die Gegenstelle schaltet mit dem schon gesendeten ENC_OFF aus und sperrt ihre Eingabe.
- **Warnung „unverschlüsselt empfangen“:** je Chat-Block an der Ausgabe; für Dateiblöcke höchstens einmal je Empfangszustand als Systemzeile („Dateiblock unverschlüsselt empfangen“), damit eine Übertragung nicht hunderte Zeilen erzeugt.
- **Gruppenschlüssel:** Die Engine liest den Schlüssel versiegelt aus dem Stationsverzeichnis und öffnet ihn mit dem lokalen Tresor ohne Entsperr-Abfrage; fehlt er oder ist er auf diesem Rechner nicht lesbar, gilt die Gruppe als unbekannt (eigene Anfrage: Fehler; Antwort: ENC_NO 3). Die Gruppen-Sitzungsschlüssel (9.8) werden beim Senden bzw. Beantworten der Anfrage in der Sitzung abgeleitet.
- **Nachlauf:** SEC-Chat-Blöcke, die das Modusende gekreuzt haben, werden mit dem Verschlüsselungszustand des beendeten Modus geöffnet (dieselben Kandidaten, gekennzeichnet wie im Modus); SEC-Dateiblöcke und nicht lesbare SEC-Blöcke werden verworfen, nie als Text gezeigt.

### 9.7 Verschlüsselung: Kanal 3 SEC (bytegenau)

```
H         = 0x3k, k = innerer Kanal: 1 CHAT, 2 FILE
Nutzdaten = C ‖ T16        L = 1 + n + 16 ≤ 250  (n ≤ 233)
C ‖ T16   = ChaCha20-Poly1305(K, Nonce = 00 00 00 00 ‖ Zähler (u64), AAD = H,
                              Klartext = innere Art (1) ‖ innere Nutzdaten (n))
```

- Kein HMAC-Prüfzeichen; das 16-Byte-AEAD-Kennzeichen ersetzt es. Die innere Art bleibt verschlüsselt (welche FILE-Nachricht läuft, ist nicht sichtbar). Aufwand: `L = n + 17` gegenüber `n + 8` signiert, also **+9 Byte gegenüber der signierten Nachricht** und +17 gegenüber Version 2 ohne Signatur. Die Vorgabe „Verschlüsselung ≤ 16 Byte zusätzlich je Nachricht“ gilt gegenüber der signierten Nachricht, weil in Version 3 die Signatur immer an ist.
- `K` = `k_enc` der Senderichtung (Stationsschlüssel) bzw. Gruppen-Sitzungsschlüssel der Richtung (9.8), je nach Empfangszustand (9.6, Punkt 7). Der Zähler ist derselbe wie in 9.5, beim Empfang gilt dasselbe Fenster (`r … r+7`) und dieselbe Lückenregel. Weil der Zähler einer Richtung nur steigt, kommt eine Nonce unter einem Schlüssel nie zweimal vor.
- Innere Arten wie in Abschnitt 2 bzw. 7; gepackter Chat (CHAT/1) wird vor dem Verschlüsseln gepackt. Ein Block mit unbekannter innerer Art wird nach dem Öffnen verworfen.
- Lässt sich ein SEC-Block nicht öffnen (auch: unter einem nicht angenommenen Schlüssel): verworfen, Systemzeile „verschlüsselter Block nicht lesbar“, `tag_failures` + 1; Zähler und Lücken wie in 9.5.

### 9.8 Gruppenschlüssel

- Gruppenschlüssel `G`: 32 Byte Zufall mit Name (UTF-8, 1..64 Byte). Kennung = `SHA-256(G)[0..4]`.
- **Im Terminal** (nach ENC_REQ/ENC_ACK mit Kennung): `K_dir = HKDF-SHA256(salt = th, ikm = G ‖ k_group, info = "hamterm-v3 group enc A>B"` bzw. `"hamterm-v3 group enc B>A")`, 32 Byte. Je Sitzung neu: Auch wenn viele Paare dieselbe Gruppe nutzen, wiederholt sich keine Nonce unter demselben Schlüssel.
- **Austauschtext:** `hamterm-group:v1:<N>:<K>:<P>` mit `N` = base32(Name), `K` = base32(G) (52 Zeichen), `P` = base32(`SHA-256("hamterm-group-v1" ‖ Name ‖ 00 ‖ G)[0..4]`) (7 Zeichen); base32 nach RFC 4648, Großbuchstaben, ohne `=`. Leser: Leerzeichen und Zeilenumbrüche entfernen, Groß-/Kleinschreibung egal; falsche Prüfsumme → „Gruppenschlüssel fehlerhaft (Tippfehler?)“.
- Datei `<Name>.hamterm-group` mit genau diesem Text (und Zeilenende); QR-Code (SVG) mit demselben Text.

### 9.9 Vertrauen, Schlüsselwechsel, Herabstufung

- **Vertrauen** (je signiertem gemeldetem Rufzeichen, erst nach erfolgreichem Handshake): unbekanntes Rufzeichen → Schlüssel gespeichert, „unbestätigt“; bekannter Schlüssel → dessen Status; neuer Schlüssel zu bekanntem Rufzeichen ohne gültigen KEYCHANGE → „strittig“ (Warnung, rot, keine Verschlüsselung) bis zur Nutzerentscheidung [Prüfcode vergleichen] [Zusätzlich annehmen] [Ersetzen] [Später]. Ein Schlüssel mit Status „ersetzt“ gilt beim erneuten Auftauchen als strittig.
- **Schlüsselwechsel (KEYCHANGE):** `sig_old` = Ed25519 mit dem alten Schlüssel über `"hamterm-keychange-v1" ‖ call ‖ 00 ‖ id_neu`, `call` = gemeldetes eigenes Rufzeichen (9.1, wie im HELLO).
  - Senden: nach einem Wechsel 30 Tage lang in jedem eigenen HELLO (damit auch selten gehörte Gegenstellen ihn erhalten). Alle früheren geheimen Schlüssel bleiben als Liste im Tresor (`StationKeyOld`), auch über die 30 Tage hinaus, um ältere an sie verschlüsselte Mails zu öffnen; ein alter Schlüssel unterschreibt nur seinen direkten Nachfolger.
  - Empfangen: `old_fp == Fingerabdruck(id)` → ignoriert. Sonst angewendet, wenn für das Rufzeichen genau ein gespeicherter Schlüssel mit diesem Fingerabdruck existiert, dieser „unbestätigt“ oder „bestätigt“ ist (nicht „strittig“, nicht „ersetzt“) und `sig_old` mit ihm stimmt: Der neue Schlüssel übernimmt den Status, der alte wird „ersetzt“. Ist `id_neu` schon mit diesem Status bekannt, ändert sich nichts. In allen anderen Fällen wird der KEYCHANGE ignoriert und der neue Schlüssel gilt wie ohne KEYCHANGE. Ein ungültiger KEYCHANGE beendet den Handshake nicht.
- **Herabstufung:** hamterm merkt sich je Rufzeichen ohne SSID, ob es schon einen Schlüssel (nicht „ersetzt“) gespeichert hat oder die Kennzeile mit `H` von dort schon einmal gesehen hat. Der Merker „`H` gesehen“ gilt dem **gesehenen** Rufzeichen (Transport, 9.1), der Vertrauensspeicher dem **gemeldeten**. Trifft eines zu, und kommt in der Verbindung kein Modus mit Version 3 zustande – Modus mit Version < 3, Ablehnung, Zeitgrenze, oder keine Kennzeile mit `H` innerhalb der Absprache-Zeitgrenze nach Verbindungsaufbau bzw. Zielwechsel –, zeigt hamterm sichtbar „Gegenstelle ohne Signatur“ (Tab, Info-Spalte, Systemzeile). Die Verbindung läuft weiter (legitim z. B. bei gesperrtem Tresor, abgeschaltetem hamterm-Modus oder einem anderen Programm der Station); ohne Version 3 gibt es nie eine Echtheitsanzeige. Ein Herabsetzen auf eine niedrigere Version ≥ 3 erkennt die Signatur (9.3).
  - **Umsetzung:** Ob das Ziel bekannt ist, wird beim Verbindungsaufbau bzw. Zielwechsel festgestellt (Stand vor dieser Verbindung; eine erste Kennzeile mit `H` in derselben Verbindung zählt noch nicht, sonst bekäme jede 5b-Station beim ersten Kontakt den Hinweis). Der Hinweis kommt sofort bei Annahme bzw. Angebot mit Version < 3, bei Ablehnung und bei Zeitablauf des eigenen Angebots, sonst spätestens nach `2 × max(30 s, T1 × N2 + 10 s)` (Kennzeile, Angebot und Handshake); läuft dann gerade Absprache oder Handshake, wird die Frist verlängert. Höchstens einmal je Verbindung bzw. Ziel; ein erfolgreicher Handshake hebt ihn auf. Nur wenn die eigene Seite Version 3 kann (hamterm-Modus an, Stationsschlüssel verfügbar); sonst fehlt die Signatur aus eigenem Grund, und es erscheint nie eine Echtheitsanzeige. Ein gescheiterter Handshake zeigt zuerst seinen eigenen Grund („Authentisierung fehlgeschlagen“ bzw. „… keine Antwort“); kommt danach in der Verbindung kein Modus mit Version 3 mehr zustande, folgt der Hinweis mit der Frist.
  - **Grenze:** Bei einem Rufzeichen, von dem hamterm noch nie `H` oder einen Schlüssel gesehen hat, gibt es keinen Hinweis; ein Angreifer, der dort von Anfang an Kennzeile bzw. Angebot unterdrückt, bleibt unbemerkt – es erscheint dann aber auch nie „Station echt“. Der Hinweis zeigt, dass die Signatur fehlt, nicht warum.

### 9.10 Export des Stationsschlüssels (`.hamterm-key`)

```json
{"v":1,"call":"OE2WAO","kdf":{"m":65536,"t":3,"p":1},"salt":"<base64>","nonce":"<base64>","ct":"<base64>"}
```

- `salt` 16 Byte, `nonce` 12 Byte (Zufall), base64 nach RFC 4648 mit `=`.
- Schlüssel = Argon2id(Passwort UTF-8, salt, m = `kdf.m` KiB, t = `kdf.t`, p = `kdf.p`, 32 Byte); hamterm schreibt m = 65536, t = 3, p = 1. Leser lehnen m > 262144, t > 10, p > 4 und Werte unter den geschriebenen ab. Passwort mindestens 8 Zeichen.
- `ct` = ChaCha20-Poly1305(Schlüssel, nonce, AAD, Klartext = geheimer Schlüssel (32) ‖ öffentlicher Schlüssel (32)), 80 Byte, mit `AAD = "hamterm-key-v1" ‖ v (1) ‖ Länge call (1) ‖ call ‖ m (u32) ‖ t (u32) ‖ p (u32)`.
- Import: entschlüsseln (Fehler → „Passwort falsch oder Datei beschädigt“), öffentlichen Schlüssel aus dem geheimen nachrechnen und vergleichen, `call` muss das eigene Rufzeichen ohne SSID sein.

### 9.11 Verschlüsselte Mail

Text der Mail (7 Bit):

```
Secure hamterm message from <CALL>, readable with hamterm

-----BEGIN HAMTERM-----
<base32, RFC 4648, Großbuchstaben, ohne =, Zeilen à 64 Zeichen>
-----END HAMTERM-----
```

Die Kopfzeilen sind nur Hinweis; der Leser wertet nur den Teil zwischen den Markierungen aus, entfernt dort Leerzeichen und Zeilenumbrüche (auch CRLF) und wandelt in Großbuchstaben. Unbekannte Version → „Nachricht einer neueren hamterm-Fassung“.

Inhalt (binär):

```
Offset  Länge  Inhalt
0       1      Version = 1
1       1      Art: 1 Person, 2 Gruppe
Person:
2       32     eph: flüchtiger öffentlicher X25519-Schlüssel
34      …      ChaCha20-Poly1305-Chiffrat ‖ Kennzeichen (16)
Gruppe:
2       4      Kennung des Gruppenschlüssels
6       12     Nonce (Zufall)
18      …      ChaCha20-Poly1305-Chiffrat ‖ Kennzeichen (16)
```

- **Person:** `K = HKDF-SHA256(salt = eph ‖ id_Empfänger, ikm = X25519(eph_geheim, X25519 aus id_Empfänger), info = "hamterm-mail-v1 person")`, Nonce = 12 × `00`, AAD = Byte 0..33 (Version ‖ Art ‖ eph). `eph` wird für jede Nachricht und jeden erneuten Versand neu erzeugt (die Nonce 0 ist nur deshalb zulässig; ein gespeicherter Umschlag wird nie neu verschlüsselt, sondern unverändert wiederholt). Umrechnung mit `ed25519-dalek` 2: öffentlicher Schlüssel des Empfängers `VerifyingKey::to_montgomery()` → `x25519_dalek::PublicKey`; eigener geheimer Schlüssel beim Lesen `SigningKey::to_scalar_bytes()` → `x25519_dalek::StaticSecret`. DH-Ergebnis alles 0 → Fehler. Beim Lesen werden der aktuelle und alle alten Stationsschlüssel (`StationKeyOld`) versucht.
- **Gruppe:** `K = HKDF-SHA256(salt = Kennung, ikm = G, info = "hamterm-mail-v1 group")`, AAD = Byte 0..17 (Version ‖ Art ‖ Kennung ‖ Nonce).
- **Klartext** (beide Arten):

```
Offset  Länge  Inhalt
0       32     id des Absenders (Ed25519)
32      64     sig des Absenders
96      4      Zeitpunkt, u32 Unix-Sekunden
100     1      Länge a des Absender-Rufzeichens (1..6), dann a Byte (Format 9.1)
…       1      Länge e der Empfänger-Adresse (1..32), dann e Byte (Rufzeichen bzw. Rubrik, ASCII, Großbuchstaben)
…       …      raw-Deflate (RFC 1951) von Betreff (UTF-8) ‖ 00 ‖ Text (UTF-8)
```

- `sig` = Ed25519 über `"hamterm-mail-v1" ‖ Version ‖ Art ‖ R ‖ Klartext ab Offset 96`, mit `R` = `id_Empfänger ‖ eph` (Person) bzw. `Kennung ‖ Nonce` (Gruppe). So kann ein Empfänger die Nachricht nicht als „an dich“ an Dritte weiterverschlüsseln, und ein Gruppenmitglied kann keine Nachricht im Namen eines anderen bilden.
- Leser: entschlüsseln (Fehler → „Nicht für diesen Schlüssel“ bzw. „Gruppenschlüssel fehlt“), Signatur prüfen (Fehler → „Absender nicht bestätigt“), Entpacken höchstens 1 MB. Absender = signiertes Rufzeichen; Status aus dem Vertrauensspeicher: Schlüssel bekannt → dessen Status (bestätigt / unbestätigt / strittig, „ersetzt“ gilt als strittig); Rufzeichen bekannt, Schlüssel nicht → „strittig“ (Warnung wie im Terminal); Rufzeichen unbekannt → „unbekannt“. Hinweise, wenn der Absender der Box (From, ohne SSID) oder die Kopfzeile vom signierten Rufzeichen abweicht oder die Empfänger-Adresse von der tatsächlichen; der signierte Zeitpunkt wird angezeigt. Eine Mail trägt nie Schlüssel in den Vertrauensspeicher ein (sonst ließe sich ein falscher Schlüssel vor dem ersten Funkkontakt unterschieben).
- Der Mail-Spiegel speichert zusätzlich die verschlüsselte Rohfassung.

Umsetzung (`crates/hamterm-app/src/mail/crypt.rs` Format, `mail/secure.rs` Schlüssel und Vertrauen):

- **Box-Betreff:** Gesendet wird `Secure Message <ID>` (7 Bit), `<ID>` = die ersten 4 Byte von SHA-256 über die Umschlag-Bytes als Hex, `XXXX-XXXX` (z. B. `Secure Message 7F3A-91C2`). Der echte Betreff steht nur verschlüsselt im Inhalt und lokal im Postausgang/Gesendet. Die Box darf den Betreff ändern. Bis hamterm 0.6.3 lauteten Betreff `Verschluesselt (hamterm)` und Kopfzeile `Verschlüsselte hamterm-Nachricht von <CALL>, lesbar mit hamterm` / `Encrypted hamterm message from <CALL>, readable with hamterm`; Leser erkennen beide Fassungen.
- **Postausgang/Gesendet:** Die fertige Mail (Kopfzeilen und Rüstung) liegt im Zeichensatz der Box als Rohtext (`raw_body`) und wird unverändert gesendet, auch bei „Trotzdem senden“; sie ist nicht bearbeitbar (sonst müsste sie neu verschlüsselt werden). Lokal steht daneben der eigene Klartext (Spalte `body`), weil der Absender eine Mail an eine Person nicht mehr öffnen kann.
- **Empfangen:** `body` bleibt die Rohfassung; der Leser entschlüsselt bei jedem Öffnen neu (der Klartext wird nicht gespeichert; Suche findet deshalb nur den Box-Betreff). Merker `encrypted` je Mail (Rüstung im Text bzw. verschlüsselter Postausgang).
- **Person oder Rubrik:** Empfänger, deren Adressteil vor `@` ein Rufzeichen nach 9.1 mit Buchstabe und Ziffer ist, gelten als Person (Stationsschlüssel), sonst als Rubrik (nur mit Gruppenschlüssel). Mit Gruppenschlüssel lässt sich an jede Adresse senden; die Oberfläche bietet ihn für Rubriken an.
- **Schlüsselwahl an eine Person:** aus dem Vertrauensspeicher (signiertes Rufzeichen ohne SSID) die nicht ersetzten Schlüssel; ist einer davon strittig, gar keiner (erst entscheiden); sonst der zuletzt gesehene (bei Gleichstand der jüngere Eintrag). Das Format kennt genau einen Empfänger.
- **Notfallfunktionen:** Das Backend lehnt Verschlüsseln ab, wenn sie aus sind oder der Rechtshinweis fehlt; Lesen empfangener verschlüsselter Mail geht immer.
- **Falsche Signatur:** Inhalt wird nicht angezeigt, nur „Absender nicht bestätigt“. Ist der eigene Stationsschlüssel nicht lesbar (Passwortspeicher): „Stationsschlüssel nicht verfügbar“.
- **Antworten** auf verschlüsselte Mails zitieren nicht (die Antwort könnte unverschlüsselt hinausgehen).

### 9.12 Umsetzung in der Engine (Ereignisse)

Umsetzung: `crates/hamterm-app/src/engine/hmode/sec.rs` (Ablauf), `crates/hamterm-app/src/hmode/sec.rs` (Kryptographie).

- **Version wählen:** Angebot bzw. Annahme mit Version 3 nur, wenn der eigene Stationsschlüssel ohne Entsperr-Abfrage aus dem Tresor lesbar ist und das gesehene Rufzeichen dem Format 9.1 entspricht; sonst höchstens 2 (Debug „kein Stationsschlüssel verfügbar“). Der Schlüssel des Angebots wird bis zur Annahme gehalten und nach HELLO_A freigegeben.
- **`Event::Hamterm`** (`HamtermInfo`) trägt ab Version 3 zusätzlich: `authenticating` (Handshake läuft, keine Echtheitsanzeige), `security` (erst nach dem Abschluss: `peer_call` = signiertes gemeldetes Rufzeichen, `peer_fingerprint`, `trust` `unconfirmed|confirmed|disputed`, `check_code`, `tag_failures`, `encryption`, `keychange`, `new_key`, `other_keys`) und `no_signature` (9.9). Ohne Vertrauensspeicher bzw. bei einem Fehler darin gilt vorsichtig `disputed`. Alle drei fehlen im JSON, solange sie leer bzw. falsch sind (ältere Ereignisse bleiben gleich). Änderungen von `tag_failures` gehen mit der nächsten Zählermeldung hinaus (höchstens alle 1000 ms).
- **`Event::SessionData`** hat `unverified: true` für nicht bestätigte Chat-Blöcke (9.5) und für Text außerhalb der Blöcke im Modus mit Version 3; sonst fehlt das Feld. Verschlüsselt empfangener Chat trägt `encryption` = `{method: "station"|"group", group?, group_id?}` (Schlüssel dieses Blocks, 9.6 Punkt 8), Klartext-Chat während der Verschlüsselung `unencrypted: true`; beide fehlen sonst.
- **Verschlüsselung in `SecurityInfo`:** `encryption` = eigener Sendezustand (`null` = Klartext), `enc_pending` = eigene offene Anfrage, `enc_request` = Anfrage der Gegenstelle, die auf die Entscheidung wartet (Rückfrage „<CALL> möchte verschlüsseln“). `HamtermInfo.plaintext_locked` = Sperre nach 9.6 Punkt 5 (auch nach dem Modusende). Befehle: `EncryptionRequest {session, group}`, `EncryptionAnswer {session, accept}`, `EncryptionOff {session}` (beendet bzw. zieht die eigene Anfrage zurück), `ConfirmPlaintext {session}`.
- **Systemzeilen der Verschlüsselung** (`Event::HamtermNote`): `EncOn {by, encryption}` „Verschlüsselung ein (von <by>)“ (`by` = anfragende Station), `EncOff {by}` „Verschlüsselung aus (von <by>)“, `EncEnded` (Modusende bei laufender Verschlüsselung), `EncRefused {reason}` „Verschlüsselung abgelehnt: <Grund>“ (1..5; bei Grund 5 auf beiden Seiten), `SecDiscarded` (Wettlauf), `UnencryptedFile`.
- **`Event::HamtermNote`** meldet Systemzeilen (die Oberfläche formuliert sie, DE/EN): `BlocksMissing {count}` „<count> Blöcke fehlen“, `EndedUnverified` „Modus beendet (nicht bestätigt)“, `UnreadableBlock` „nicht lesbarer Block“, `SecUnreadable` „verschlüsselter Block nicht lesbar“, `CallMismatch {declared, seen}` „Gegenstelle meldet sich als <declared>, verbunden über <seen>“, `SeenAs {seen}` „Gegenstelle sieht dich als <seen>“, `NoSignature` „Gegenstelle ohne Signatur“.
- Der Vertrauensspeicher wird nur nach erfolgreicher Authentisierung beschrieben (A: nach gültigem CONFIRM, B: nach geprüfter `sig_A`), nie bei einem Fehlschlag; der Prüfcode wird dabei einmal berechnet.
- Ein Dateiempfang, der wegen einer Zählerlücke endet, meldet `Failed` mit „Daten fehlen“ und bleibt fortsetzbar (`resumable`).
