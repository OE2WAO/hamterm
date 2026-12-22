# 7plus v2.x Format: Implementierungsreferenz für Rust (hamterm)

Quelle: 7PLUS v2.25 Quellcode von DG1BBQ (Axel Bauda), Verzeichnis `7plsrc.225` im Archiv
https://sourceforge.net/projects/linfbb/files/7plus/7plus.tar.bz2/download (LinFBB-Sammlung).
Benötigte Dateien: `encode.c decode.c correct.c rebuild.c utils.c 7plus.h globals.h 7plus.c format.def`.
Der Code ist ein Vorbild; in Rust selbst nachbauen (Lizenz des Originals vorher prüfen: `read_me.1st`, Kopf von `7plus.c`).

Kennzeichnung: **[Q]** direkt aus dem C-Quelltext gelesen. **[B]** von mir berechnet (Python-Referenz `ref7plus.py`, Encoder und Decoder aus dem C-Code nachgebaut, Rundlauftest bestanden). **[I]** Annahme, nicht aus der Quelle.

WICHTIG: Die Testvektoren stammen aus meiner Nachbildung, NICHT aus einem Lauf des Original-Programms (nichts Heruntergeladenes wurde ausgeführt). Vor Freigabe gegen echte 7plus-Mails bzw. das Original gegenprüfen: Decoder mit echten .7pl/.p01 testen, Encoder-Ausgabe vom Original dekodieren lassen.

---
## 1. Zeichensatz, Zeilenaufbau, CRC

### 1.1 Zeichentabelle (radix 216) [Q utils.c init_codetab]
216 Bytewerte, Index 0..215 in dieser Reihenfolge:
0x21..0x29 (9), 0x2B..0x7E (84), 0x80..0x90 (17), 0x92 (1), 0x94..0xFC (105) = 216.
Ausgelassen: 0x00-0x20, 0x2A (`*`), 0x7F, 0x91, 0x93, 0xFD-0xFF. `decode[b]` ist die Umkehrung, alle anderen Bytes sind ungültig (255).
Rust: `(0x21..=0x29).chain(0x2B..=0x7E).chain(0x80..=0x90).chain([0x92]).chain(0x94..=0xFC)`.
Viele Codebytes liegen im Bereich >= 0x80. Der Transport muss 8-bit-transparent sein (rohe Bytes, kein UTF-8-Umkodieren). Der Original-Decoder bricht ab (Code 9, "Bit 8 stripped"), wenn `B0 B1` im Header fehlt.

### 1.2 CRC-16 [Q utils.c init_crctab, 7plus.h crc_calc]
Tabelle: für n in 0..255: r=0; für m in 0..7 (mask = 0x80 >> m): wenn n & mask, dann r ^= B[m]; crctab[n] = r, mit
`B = [0x9188, 0x48C4, 0x2462, 0x1231, 0x8108, 0x4084, 0x2042, 0x1021]` (CCITT-Polynom 0x1021, Init immer 0, kein Endxor).
Update je Byte, 16 Bit:
`crc = crctab[crc >> 8] ^ (((crc & 0xFF) << 8) | byte)`
Das ist die Variante "Byte wird unten eingeschoben, Tabelle über das Oberbyte". Tabelle und Formel wörtlich so übernehmen, nicht durch eine andere CRC-16-Routine ersetzen.

### 1.3 Datenzeile: genau 69 Zeichen plus Zeilenende [Q encode.c]
- 62 Binärbytes pro Zeile = 2 Gruppen zu 31 Byte = 16 Werte zu 31 Bit.
- Aufbau: 64 Datenzeichen (16 x 4) + 3 Zeichen "Zeilennummer+CRC1" + 2 Zeichen CRC2.
- Je Gruppe (31 Byte, hinten mit 0 aufgefüllt, EOF liefert 0):
  1. 8 Longs: af[0..6] je 4 Byte big-endian (erstes Byte = MSB), af[7] = 3 Byte big-endian.
  2. Umordnen in 8 Werte zu je 31 Bit, in genau dieser Reihenfolge:
     ```
     af7 = af7 | ((af6 & 127) << 24)
     af6 = (af6 >> 7) | ((af5 & 63) << 25)
     af5 = (af5 >> 6) | ((af4 & 31) << 26)
     af4 = (af4 >> 5) | ((af3 & 15) << 27)
     af3 = (af3 >> 4) | ((af2 & 7)  << 28)
     af2 = (af2 >> 3) | ((af1 & 3)  << 29)
     af1 = (af1 >> 2) | ((af0 & 1)  << 30)
     af0 =  af0 >> 1
     ```
     (entspricht einem MSB-first-Bitstrom, 31 Bit je Wert.)
  3. Jeder Wert v wird zu 4 Zeichen, niederwertigste Ziffer zuerst: `code[v%216], code[(v/216)%216], code[(v/216^2)%216], code[v/216^3]`.
  Die 16 Werte (Gruppe 1, dann Gruppe 2) ergeben 64 Zeichen.
- CRC1: CRC-16 über die 64 Datenzeichen (Index 0..63 vorwärts), `& 0x3FFF`.
- Zeichen 64..66: `v = ((zeilennr & 0x1FF) << 14) | crc1`, 3 Zeichen LSB-first: `code[v%216], code[(v/216)%216], code[v/216^2]`. Zeilennummer 0..511, zählt je Teildatei neu ab 0.
- CRC2 (Zeichen 67, 68): CRC-16 über Zeichen 66 abwärts bis 0 (rückwärts), `& 0x7FFF`; `code[c2%216], code[c2/216]`.
- Nullauffüllung ergibt das Zeichen `!` (0x21 = code[0]). Die echte Länge der letzten Zeile folgt aus `size` im Header (Rest `size % 62`, bei 0 gilt 62).
- Decoder [Q decode.c decode_n_write, utils.c crc_n_lnum]: prüft nur CRC1: CRC-16 über Zeichen 0..63, `& 0x3FFF`, gegen `(decode[l64] + 216*decode[l65] + 46656*decode[l66]) & 0x3FFF`. Zeilennummer = dieser Wert `>> 14`. CRC2 wird nur im Reparaturmodus (rebuild.c: ein Zeichen fehlt/zu viel/verfälscht, Zeichen raten) benutzt, ist optional.
  Rückrechnung: je 4 Zeichen `v = ((d3*216 + d2)*216 + d1)*216 + d0` (d_i = decode[Zeichen i]); dann, mit 32-Bit-Maskierung:
  ```
  af0=(af0<<1)|(af1>>30); af1=(af1<<2)|(af2>>29); af2=(af2<<3)|(af3>>28); af3=(af3<<4)|(af4>>27);
  af4=(af4<<5)|(af5>>26); af5=(af5<<6)|(af6>>25); af6=(af6<<7)|(af7>>24); af7=(af7<<8)
  ```
  Ausgabe je Gruppe: af0..af6 je 4 Byte big-endian, af7 nur die oberen 3 Byte = 31 Byte.
- Zeilenende: Standard `\n`; Option `-p` schreibt `\r`. Decoder akzeptiert CR, LF, CRLF [Q my_fgets]; er liest höchstens 80 Zeichen je Zeile.
- Der Decoder behandelt jede Zeile zwischen Start- und Stopzeile, die nicht mit Leerzeichen beginnt, als Codezeile; Zeilen mit falscher CRC1 werden verworfen bzw. repariert.

---
## 2. Kopf- und Fußzeilen

Start-, Langnamen- und Stopzeile haben dieselbe Struktur: Text, dann Marker `B0 B1 B2` + Erweiterungszeichen, dann Mini-CRC-Zeichen, dann 2 CRC2-Zeichen.

### 2.1 Startzeile (je Teildatei) [Q encode.c]
```
" go_7+. %03d of %03d %-12s %07ld %04X %03X (7PLUS v2.2) " + B0 B1 B2 + EXT
```
- `%03d` Teilnummer, `%03d` Teilezahl (dezimal), `%-12s` Name 8.3 in GROSS, links ausgerichtet auf 12 aufgefüllt, `%07ld` Originalgröße in Byte (dezimal), `%04X` Zeichen je Teil `((blocksize+61)/62)*64` (hex; bei der letzten Teildatei aus deren Restgröße), `%03X` Zeilen je vollem Teil `blocklines` (hex; bleibt auch bei der letzten Teildatei der Wert der ersten).
- Text `(7PLUS v2.2)` ist fest einkodiert, unabhängig von der Programmversion.
- Länge bis einschließlich EXT: 66 Zeichen. EXT = `*` (0x2A, Langnamen-Variante, Build mit LFN) oder 0xDB (nur 8.3).
- Index 66 = Mini-CRC: `code[ CRC16(Bytes 0..65 vorwärts) % 216 ]`. Dann CRC2 (Index 67, 68) wie in 1.3 (über Index 66..0 rückwärts, `& 0x7FFF`). Gesamtlänge 69.
- Marker-Bytes B0 B1 B2 (CP437: Schattenblöcke). Der Decoder sucht `B0 B1` und prüft den Mini-CRC an Fundstelle+4.
- Decoder: sucht Zeile mit Prefix `" go_7+. "` (7 Zeichen verglichen), danach `sscanf(line+8, "%d %s %d %s %ld %s %s %s %s %s")`: part, "of", parts, Name, size, Zeichen/Teil (hex), Zeilen/Teil (hex), "(7PLUS", "v2.2)", Marker-Token. Im letzten Token ist `token[3] == '*'` das Zeichen für "Langname folgt". Alles vor der Startzeile (Mailkopf, Freitext) wird übersprungen.

### 2.2 Zusatzzeile mit langem Dateinamen (nur EXT = `*` und Teil 1) [Q]
Direkt nach der Startzeile von Teil 1: 62 mal `/`, dann `B0 B1 B2 *`, Mini-CRC, CRC2. Ab Index 1 wird der Originalname (max. 60 Zeichen, Groß/Klein wie im Original, ohne Pfad) über die Schrägstriche geschrieben, also `/hallo.txt///...///` + `B0B1B2*` + crc. Decoder: `sscanf(line, "/%60[^/]")` (Name darf keinen `/` enthalten); bei falschem Mini-CRC wird der 8.3-Name genommen. Bei EXT = 0xDB gibt es diese Zeile nicht.
8.3-Name im Header [Q utils.c strip/build_DOS_name]: kleingeschrieben; Zeichen <32 oder >126 sowie ` <>=,';:*?&[]{}|^()/.\"~+@` werden `_`; Name auf 8, Erweiterung auf 3 gekürzt; beim Schreiben in Großbuchstaben.

### 2.3 Stopzeile (je Teildatei) [Q]
Text, mit Leerzeichen auf 62 Zeichen aufgefüllt, dann `B0 B1 B2 DB`, Mini-CRC (Index 66), CRC2:
- mehrteilig: `" stop_7+. (%s.P%02X/%02X) [%lX]"` mit 8.3-Stamm in GROSS, Teilnr (hex), Teilezahl (hex), Zeitstempel (hex GROSS, ohne führende Nullen).
- einteilig: `" stop_7+. (%s.7PL) [%lX]"`.
- Zeitstempel = MS-DOS-Dateizeit, 32 Bit: Bits 0-4 Sekunde/2, 5-10 Minute, 11-15 Stunde, 16-20 Tag, 21-24 Monat, 25-31 Jahr-1980. Unbekannt = 0. Rein informativ (Setzen der Dateizeit).
- Decoder: Zeile mit Prefix `" stop_7+."` (8 Zeichen) beendet die Teildatei; Zeitstempel per `" stop_7+. %s [%lx]"`, nur wenn Mini-CRC stimmt.

**Eine Gesamt-Datei-CRC in der Fußzeile gibt es in 7plus v2.x nicht** [Q]. Integrität: CRC1 je Zeile, CRC2, Mini-CRC der Sonderzeilen, Größe im Header (und der Zeitstempel-Abgleich bei Korrekturen). Eine Gesamtprüfsumme existiert nur in .err/.cor (Abschnitt 4).

### 2.4 Mailkopf/Nachspann ("format.def") [Q encode.c read_tb/top_bottom, format.def]
Optionaler Text vor der Startzeile (`@@top`) und nach der Stopzeile (`@@bottom`) mit Platzhaltern: `%o`/`%O` Originalname klein/GROSS, `%n`/`%N` Teildateiname klein/GROSS (`hallo.p01` bzw. `HALLO.7PL`), `%p`/`%P` Teilnr dezimal / `%02X`, `%q`/`%Q` Teilezahl dezimal / `%02X`, `%%`. Beispiel der mitgelieferten `format.def`:
```
@@top
s ibm @dl #365 %O %P/%Q 7+
...
@@bottom
...
***end
```
Das ergibt den typischen Mailkopf: Sendebefehl mit Betreff `NAME.EXT 01/05 7+` (Teil/Teile hex 2-stellig, Suffix `7+`). Das ist Konvention der Beispieldatei [Q], kein Teil des Dekodierformats (der Decoder sucht nur `go_7+.`). Gängige Betreff-Konventionen in OpenBCM-Netzen sind aus der Quelle nicht belegbar [I]; für hamterm sinnvoll: Betreff `<NAME.EXT> <NN>/<MM> 7+` (Teil/Teile hex) erzeugen, beim Empfang aber nur am Inhalt (`go_7+.`) erkennen.

---
## 3. Teilen und Benennung [Q encode.c, 7plus.c]
- Standard: 138 Zeilen x 62 = 8556 Byte je Teil. `-s n` = n Zeilen/Teil, Maximum 512 Zeilen = 31 744 Byte (Zeilennummer 9 Bit). Kleinere Datei = 1 Teil.
- Max. 255 Teile.
- Namen: einteilig `NAME.7PL`; mehrteilig `NAME.P01` .. `NAME.PFF` (Teilnr hex, 2-stellig; beim Schreiben klein). Der Stamm ist der 8.3-Stamm; die Originalerweiterung steht nur im Header bzw. der Langnamenzeile.
- Teile 1..n-1 haben je `blocklines` Zeilen, der letzte den Rest. Zeilennummern je Teil ab 0.
- Option `-j` / `.upl`: alle Teile in eine Datei; der Decoder liest jede `go_7+.`-Gruppe einzeln, Teile müssen in Reihenfolge der Teilnummer geliefert werden (sonst Fehler 4 "does not contain part").
- Konsistenzprüfung im Decoder: Teilezahl, 8.3-Name, Größe und Zeilen/Teil müssen in allen Teilen übereinstimmen, sonst "Header is corrupted".

---
## 4. Fehlerbericht (.err) und Korrekturdatei (.cor), optional [Q decode.c w_index_err, utils.c write_index/crc_file, encode.c, correct.c]
### ERR (Empfänger an Sender)
```
 go_text. NAME.ERR
7PLUS error report: NAME 08A /Langname.ext/ 0000123456
<Teil hex 2-stellig>
<Zeilennr hex 3-stellig> <...>     (18 Einträge je Zeile, durch Leerzeichen getrennt)
FFF
<nächster Teil hex>
...
FFF
[ZEITSTEMPEL_HEX]
00
________
 stop_text.
```
Kopfzeile: `7PLUS error report: <NAME8 GROSS> <Zeilen je Teil %03X> [/<Langname>/ nur wenn ungleich 8.3] <Länge dezimal>`. Die acht Unterstriche werden nachträglich durch `CRC %04X` überschrieben. CRC-16 über die Zeilen ab der Zeile mit Prefix `7P` bis einschließlich der Zeile `00`, je Zeile alle Zeichen ohne Zeilenende plus Byte 0x0A. Die Liste verwendet absolute Zeilen aufgeteilt in (Teil = Zeile/splitsize + 1, Zeile im Teil = Zeile % splitsize). Der Zeitstempel in `[...]` ist der DOS-Zeitstempel aus der Stopzeile.
### COR (Sender an Empfänger)
Erzeugt vom Sender mit `7plus datei.err` (Original + ERR als Eingabe). Dateien `NAME.COR` (+ `.C01`, `.C02` ... bei Überlauf; Teilgröße etwa 9940 Byte).
```
 go_text. NAME.COR
7PLUS correction: NAME.EXT <Länge dezimal> <splitsize %03X> [ZEITSTEMPEL]
 P01:
 L00A:
<69-Zeichen-Codezeile, enthält Zeilennummer 0x00A>
 L00B:
<Codezeile>
 P02:
 L000:
...
 P00:
________
 stop_text.
```
Codezeilen exakt wie in 1.3. Zuordnung beim Empfänger: absolute Zeile = (P-1)*splitsize + L, Byteposition = Zeile*62. Die Unterstriche werden durch `CRC %04X` ersetzt (CRC ab der Zeile `7PLUS correction:` bis einschließlich ` P00:`, sonst wie beim ERR). Als Phase-später/optional einstufen. Für den Decoder sinnvoll: Liste fehlender Zeilen merken, damit später ein .err erzeugt werden kann. Als Reparaturquelle taugt auch ein späteres `.pNN`: der Empfänger übernimmt dort fehlende Zeilen anhand der Zeilennummer im Code.

---
## 5. Testvektoren [B]
Berechnet mit meiner Python-Nachbildung (`ref7plus.py`), nicht mit dem Original. Parameter: Datei `hallo.txt`, Inhalt `48 61 6C 6C 6F 0A`, DOS-Zeitstempel 2024-05-17 13:45:30 = 0x58B16DAF, Standardblock, EXT=`*`, Zeilenende `\n`.

Zeile 1 (Start, 69 Byte): Text `" go_7+. 001 of 001 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) "` + `B0 B1 B2 2A` + Mini-CRC `52` + CRC2 `55 5C`
(also Index 66 = 0x52 `R`, Index 67/68 = `55 5C`).

Zeile 2 (Langname, 69 Byte): `"/hallo.txt"` + 52 mal `/` + `B0 B1 B2 2A` + Mini-CRC `57` + CRC2 `78 9A`.

Zeile 3 (Daten, Zeilennr 0, 69 Byte): `48 D3 57 5E C5 56 50 50` + 56 mal `21` + `86 63 21` + `57 A9`
(Zeichen 64..66 = `86 63 21` kodieren Zeilennr 0 und CRC1; CRC2 = `57 A9`).

Zeile 4 (Stop): `" stop_7+. (HALLO.7PL) [58B16DAF]"` auf 62 Zeichen mit Leerzeichen aufgefüllt + `B0 B1 B2 DB` + Mini-CRC `4A` + CRC2 `37 BA`.

Zweiter Vektor `byte256.bin` (Bytes 0..255): Startzeile `" go_7+. 001 of 001 BYTE256.BIN  0000256 0140 005 (7PLUS v2.2) "` + `B0 B1 B2 2A BD D3 76`; 5 Datenzeilen (letzte mit `!`-Auffüllung); Stopzeile `" stop_7+. (BYTE256.7PL) [58B16DAF]"` + `B0 B1 B2 DB C8 2D 2C`. Mehrteil-Beispiel (200 Byte, 2 Zeilen/Teil, EXT=DB): `" go_7+. 001 of 002 MULTI.BIN    0000200 0080 002 (7PLUS v2.2) "` + `B0 B1 B2 DB 4D D3 89`; Stop Teil 2: `" stop_7+. (MULTI.P02/02) [58B16DAF]"`. Alle weiteren Zeilen mit `python -I ref7plus.py`.
Rundlauftests (1 Byte, "Hallo\n", 0..255, 62-Byte-Grenzen, 20 000 Zufallsbytes, Blockgrößen 5/138/512 Zeilen, beide EXT-Varianten) bestätigen nur die Konsistenz Encoder<->Decoder meiner Nachbildung.
Referenzimplementierung: `tools/ref7plus.py`.

---
## 6. Hinweise für den Rust-Decoder/-Encoder
1. Alles auf Byte-Ebene (`Vec<u8>`), nie als UTF-8-String. Mailtext (POP3/NNTP) als rohe Bytes lesen; Mailer/Boxen, die den Zeichensatz umkodieren, machen 7plus unbrauchbar (Codes >= 0x80).
2. Decoder tolerant: Zeilen vor `go_7+.` ignorieren, CR/LF/CRLF, Zeilen auf 69 Zeichen kürzen. Zeilen mit falscher CRC1 als fehlend markieren (nicht abbrechen); Zeilennummern auf Monotonie prüfen; Lücken mit Nullen füllen und merken (für .err).
3. Letzte Zeile: nur `size - 62*(zeilen-1)` Byte verwenden.
4. Endname: Langname aus Zeile 2, wenn Mini-CRC stimmt, sonst 8.3-Name aus dem Header.
5. Es gibt keine Gesamt-CRC: nach dem Dekodieren nur Länge == `size` prüfen und keine fehlenden Zeilen.
6. Encoder: Mini-CRC und CRC2 zwingend wie oben berechnen; sonst meldet Original-7plus "Header is corrupted".
7. Beim Reparaturmodus (rebuild.c) wird `code[215]` (0xFC) vorübergehend auf Leerzeichen gesetzt; das deutet darauf hin, dass 0xFC in der Praxis manchmal als Leerzeichen verstümmelt ankommt. Optional.
8. Nicht geprüft: ältere 7plus-v1.x-Formate, andere Kodierer (z. B. Varianten außerhalb von DG1BBQs Programm), echte Mails aus OpenBCM.
