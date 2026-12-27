# DIDADIT – Implementierungsreferenz (byte-genau)

Legende: **[V]** = aus Quellcode/Spezifikation verifiziert (Quelle angegeben), **[I]** = abgeleitet/vermutet, **[T]** = per Python-Nachbau der C-Logik berechnet (Testvektoren).

## Quellen

- **[Q1] OpenBCM** `didadit.cpp`, `didadit.h`, `crc.cpp`, `crc.h`, `crctab.h`, `fileio.cpp`, `read.cpp`, `send.cpp`, `filesurf.cpp`, `sysop.cpp`, `alter.cpp`, `changes.txt`, `msg/help.*`, `msg/messages.gb`, `makefile`
  Repo: https://github.com/oe5hpm/openBCM (Commit 65b7f71, Dateien im Repo-Wurzelverzeichnis, z. B. https://raw.githubusercontent.com/oe5hpm/openBCM/master/didadit.cpp).
  Autor der DIDADIT-Implementierung: DH3MB (Spec 0.9.1), Weiterentwicklung DH8YMB, DG4IAD, DK2UI.
- **[Q2] Spezifikation 0.9.1 ("The DIDADIT Protocol, aka R")**, 1409.org, nur noch im Internet Archive:
  https://web.archive.org/web/20021230072241/http://www.1409.org/papers/didadit.html
  (Projektseite: https://web.archive.org/web/20021207070633/http://www.1409.org/projects/didadit/; das PS-Paper `ftp://ftp.1409.org/pub/misc/didadit-da.ps` war im Archiv nicht abrufbar.)
  Hinweis der Autoren: DIDADIT ist (c) 1409.org; Nennung in der Doku erbeten.
- Weitere Implementierungen laut Projektseite: LinKT (GPL), WinSTOP, BayBox, Paxon, WPP, GP (geplant). Quellcode von LinKT/BayBox wurde nicht gefunden/gelesen.
- Gegenprobe: `andreaspeters/flexpacket` `src/filetransfer/udidadit.pas` (Pascal) benutzt **1 Byte** Typ und CRC **big-endian** – weicht von Spec und OpenBCM ab, vermutlich nicht interoperabel; **nicht als Referenz verwenden**. `ve7fet/linuxax25` `axgetput` (rget/rput) ist nur ein Stub ("not implemented").

## 1. Rahmenformat

**[V Q2 Abschn. 1-3, App. D; Q1 `tx_block`/`rx_block`]**

- Alle Binärzahlen little-endian, Strings ISO-8859-1.
- Ein Block auf dem Draht:

```
FEND  stuff( TYPE(2, LE) [MD5(16 Byte binär)] DATA... CRC(2, LE) )  FEND
```

- Stuffing (SLIP/KISS): `FEND=0xC0`, `FESC=0xDB`, `TFEND=0xDC`, `TFESC=0xDD`.
  TX: `C0 -> DB DC`, `DB -> DB DD`. RX: `DB DC -> C0`, `DB DD -> DB`. Gilt für den gesamten Block inkl. Typ, MD5, CRC.
  `[V Q1 tx_stuffed/rx_stuffed]`
- Der Empfänger beendet einen Block bei jedem (unescapten) `0xC0`. Ein Start-FEND ist nur ein leerer Block davor; Blöcke mit < 2 Byte nach Entstuffing (Typ + CRC) werden verworfen. OpenBCM sendet je Block `FEND ... FEND` (also bei Folgeblöcken doppelte FEND, was problemlos ist). `[V]`
- Ungültige Escape-Sequenz (`DB` + anderes als DC/DD) macht den Block ungültig (verworfen). `[V]`
- Ungültige/zu lange/CRC-fehlerhafte Blöcke werden **stillschweigend verworfen**; OpenBCM's `rx_block` wartet dann einfach auf den nächsten Block (kein NAK, keine Fehlermeldung). `[V]`
- **CRC**: abgedeckt sind TYPE (2 Byte) + MD5 (falls vorhanden) + DATA, **nicht** die CRC selbst, **nicht** die FEND. CRC wird als 2 Byte **LE** (low byte zuerst) vor dem Stuffing angehängt. `[V Q1 tx_block: tx_stuffed(crc%256); tx_stuffed(crc/256)]`
- **CRC-Algorithmus "CRC-THP"** (wie AutoBIN und 7plus-Zeilen-CRC): Polynom 0x1021, Init 0x0000, tabellengetrieben, **ohne** Reflexion, **ohne** XorOut:
  `[V Q1 crc.cpp, crctab.h; Q2: "same polynome as AutoBIN"]`

```c
crc = 0;
for each byte b: crc = tab[crc >> 8] ^ (((crc << 8) | b) & 0xFFFF);   // tab = Standard-CCITT-Tabelle (tab[i] = CRC-Schleife 0x1021 über i<<8)
```

  Das ist die "augmented" Form ohne angehängte Nullen. Zusammenhang **[T]**: `THP(data || 00 00) == CRC-16/XMODEM(data)`. Das Ergebnis von `THP(data)` allein ist also **nicht** der normale XMODEM-Wert (z. B. `THP("123456789") = 0xBEEF`, XMODEM = 0x31C3). Die Tabelle in `crctab.h` wurde gegen die selbst berechnete 0x1021-Tabelle geprüft (256 Einträge identisch) **[T]**.
  Wichtig: OpenBCM kompiliert mit `-funsigned-char` (makefile). Mit signed char wäre die Berechnung bei Bytes >= 0x80 anders; die Referenz verhält sich wie unsigned. `[V makefile]`
- Maximale Blocklänge: Kein Feld im Block enthält eine Gesamtlänge. Grenzen in OpenBCM `[V didadit.h/.cpp]`:
  - `DEFAULT_BLOCKSIZE 4096`, `MAX_BLOCKSIZE 8192` (Nutzdaten je DATA-Block).
  - Empfangspuffer für INFO: 4096 Nutzbytes; für Phase nach START: `MAX_BLOCKSIZE + 6` = 8198 Bytes DATA-Nutzlast (Offset+Länge+Daten); Überschreitung -> Block verworfen. Beim **Senden** wartet die Box auf START mit nur **1000 Byte** Puffer (`alloc_blockmem(1000)`): START/ECHOREQ-Blöcke müssen klein bleiben (typisch ~50 Byte).
  - Spec: TAG=VALUE max. 512 Byte, ERR-String max. 80 Byte. `[V Q2]`

## 2. Blocktypen

**[V Q1 didadit.h; Q2 Appendix C]** (Typ ist 16 Bit LE; "MD5" = ob 16 Byte MD5 direkt nach Typ folgen)

| Code | Name | MD5 laut Spec | MD5 laut OpenBCM rx_block | Antwort |
|---|---|---|---|---|
| 1 | INFO | nein | nein | START oder ERR |
| 2 | START | nein | nein | DATA oder FIN |
| 3 | ERR | ja | ja | Disconnect/Ende |
| 4 | DATA | ja | ja | keine |
| 5 | FIN | ja | ja | REQ oder FINACK |
| 6 | REQ | ja | ja | DATA oder ERR |
| 7 | FINACK | ja | ja | Ende |
| 8 | (nicht definiert) | – | nein | – |
| 9 | ECHOREQ | nein | nein | ECHOREP |
| 10 | ECHOREP | nein | nein | – |
| 11 | ABORT | **nein** | **ja** | je nach Implementierung |
| 12 | CHAT | nein | nein (Typ nicht behandelt) | – |

- Achtung FIN/REQ: Der OpenBCM-Header kommentiert, nach Spec 0.9.1 seien REQ=5/FIN=6, benötigt werde aber FIN=5, REQ=6 ("required by the current LinKT"). Die archivierte Spec (Appendix C) nennt ebenfalls **FIN=5, REQ=6** mit Warnung "this has changed recently". **Verwende FIN=5, REQ=6.** `[V]`
- **ABORT-Abweichung**: Spec sagt "MD5: no", OpenBCM sendet ABORT **mit** 16-Byte-MD5 (`tx_block(R_BLOCK_ABORT, 1, ...)`) und erwartet beim Empfang MD5. Empfehlung `[I]`: Beim Empfang tolerant sein (Nutzlast 0 oder 16 Byte = ABORT); beim Senden wie OpenBCM mit MD5 (die Box versteht das sicher) oder ohne (dann parst OpenBCM 0 Datenbytes als "zu kurz" -> Block wird verworfen!). Also **mit MD5 senden**, wenn Gegenstelle OpenBCM.
- Unbekannte Typen: OpenBCM behandelt sie als Block ohne MD5 mit Daten; im Empfangszustand führt ein unerwarteter Typ zu ABORT bzw. Abbruch (siehe 3).

### MD5-Feld in den Blöcken

- Zweck laut Spec: Mithörende Dritte können die Datei identifizieren. Inhalt = **binärer MD5 (16 Byte) der kompletten Datei**, auch beim Fortsetzen ab `OFFSET=n`. `[V Q1 tx_block: md5.readfile(f->fullname, f->offset); md5.getdigest]`
- `f->offset` ist in OpenBCM **nicht** der `OFFSET` aus START (der heißt dort `resume_offset`), sondern die Stelle, an der die Binärdaten in der Maildatei beginnen (`read.cpp`, `sendbin`: `fio.set_offset(fpos)`; sonst 0). Gelesen wird ab `f->offset + startbyte`. `[V Q1 send_file_data, _tx]`
- Paxon verwirft DATA-Blöcke, deren MD5-Feld nicht zum MD5 aus INFO passt (Paxon NT bis 4.0.4047).
- OpenBCM **prüft den empfangenen MD5 nirgends** (nur eingelesen in `bl->md5hash`), obwohl die Spec ERR 102 vorsieht. Beim OpenBCM-Empfang (Upload zur Box) berechnet die Box den MD5 für ihre MD5-tragenden Blöcke (REQ/FINACK/ERR/ABORT) aus der lokalen Zieldatei (u. U. unvollständig), nicht aus der INFO-MD5. `[V]`
- Empfehlung `[I]`: Eigene MD5-Felder korrekt (Hash der Gesamtdatei) senden; empfangene MD5-Felder nicht strikt als Fehler werten, sondern höchstens zur Kontrolle protokollieren.

## 3. Inhalt von INFO und START (Text-Blöcke)

**[V Q1 tx_INFO/tx_START/parse_*; Q2 3.1/3.2]** Zeilen `TAG=WERT\r` (CR = 0x0D, **kein** LF). Parser: erstes `=` und erstes `CR` im Rest; Zeilen ohne `=`/CR beenden das Parsen; Tags case-insensitiv; unbekannte Tags ignoriert.

INFO, exakt wie OpenBCM sie sendet (Reihenfolge):

```
FILENAME=<name>\r PATH=<serverpfad>\r SIZE=<dez>\r MD5=<32 hex lowercase>\r TIME=<unix-epoch dez>\r BLOCKSIZE=4096\r VERSION=0.9.1\r
```

- FILENAME: OpenBCM-Empfänger schneidet alles bis zum letzten `/` ab (nur Basisname). Dateiname maximal 50 Zeichen (FNAMELEN=50, Box kürzt längere unter Erhalt der Endung, `help.dl`/`help.gb` "BINARY/DIDADIT"). `[V]`
- PATH: wird von OpenBCM beim Empfang **ignoriert** (Zeile im Parser auskommentiert), beim Senden steht ein Serverpfad drin. Beim eigenen Senden leer lassen (`PATH=\r`) oder weglassen. `[V]/[I]`
- SIZE: Bytes der (ggf. unkomprimierten) Datei. TIME: Unix-Sekunden (Box setzt Dateizeit). MD5: Hex der Gesamtdatei, lowercase (`sprintf "%02x"`). `[V md2md5.cpp]`
- BLOCKSIZE: Vorschlag des Senders. VERSION: "0.9.1". Spec kennt zusätzlich `FEATURES` (derzeit nur `CHAT`) und `COMPRESS` (siehe 6). OpenBCM sendet/versteht beide nicht.

START (Empfänger -> Sender), OpenBCM sendet:

```
OFFSET=<dez>\r [BLOCKSIZE=<dez>\r] VERSION=0.9.1\r
```

- OFFSET = Resume-Position (0 für neu). Spec: Ist OFFSET = SIZE, muss der Sender sofort FIN senden. `[V Q2]`
- BLOCKSIZE: OpenBCM-Empfänger antwortet mit `min(INFO.BLOCKSIZE, 8192)`; OpenBCM-Sender übernimmt START.BLOCKSIZE nur wenn `0 < bs < 4096`, sonst 4096. -> Als Sender nie > 4096 erwarten/annehmen; als Empfänger BLOCKSIZE <= 4096 zurückgeben. `[V]`
- PART_MD5: Spec nennt das Tag **`PARTMD5`** (MD5 der Datei von 0 bis OFFSET), OpenBCM parst **`PART_MD5`** (mit Unterstrich). Der OpenBCM-Empfänger sendet PART_MD5 **nicht** (auskommentiert: "in der Variablen is nur Schrott"). Der OpenBCM-Sender vergleicht PART_MD5 (falls vorhanden und OFFSET > 0) mit dem Hex-MD5 der **Gesamtdatei** `f->md5str` und bricht bei Ungleichheit mit ERR ab (praktisch also unbrauchbar) bzw. bei PART_MD5 ohne OFFSET ebenfalls. **Empfehlung:** PART_MD5 beim Senden an OpenBCM **weglassen**. `[V]` (Schlussfolgerung zur Unbrauchbarkeit `[I]`)

## 4. Ablauf, Resume, Quittierung, Timeouts

**[V Q2 Abschn. 3-5; Q1 `_tx`/`_rx`]**

### Start des Transfers
- Sender: `\r#DIDADIT#\r` (OpenBCM: `"\n#DIDADIT#\n"`, d. h. LF; Spec schreibt `<cr>`; AX.25-Terminals sehen ohnehin Zeilenenden) gefolgt **sofort** vom INFO-Block.
- Empfänger antwortet mit `\r#OK#\r` (OpenBCM: `"\n#OK#\n"`) und danach dem START-Block, oder `\r#ABORT#\r` falls nicht DIDADIT-fähig/ablehnend. `[V Q2 Abschn. 4; Q1]`
- OpenBCM-Sender liest Zeilen (leere werden ignoriert); eine Zeile, die nicht mit `#OK#` beginnt, wird **als nachfolgendes Benutzerkommando gemerkt** (`next_cmd`, z. B. bei `R 4;ps`), die nächste Zeile muss dann `#OK#` sein. Alles andere -> Box sendet ABORT-Block, "aborted". `[V]`

### Datenphase
- Sender sendet DATA-Blöcke **ohne Fenster/Einzelquittung** in Dateireihenfolge: Nutzlast `OFFSET(4 LE) LEN(2 LE) DATA`. OpenBCM wartet nach jedem Block nur auf Pufferleerung (`waitfor(e_ticsfull)`), prüft keine Rückmeldungen. `[V]`
- Danach FIN (5, mit MD5, keine Daten). Empfänger prüft auf Lücken und antwortet **FINACK** (7) oder **REQ** (6) mit Liste `(OFFSET u32 LE, LEN u32 LE)`-Paaren. Der Sender sendet die angeforderten Bereiche (in Blöcke <= Blocksize zerlegt), dann wieder FIN; Wiederholung bis FINACK. Nur ein REQ je FIN. `[V]`
- Empfangslogik OpenBCM (relevant, wenn man DATA mit Lücken/Wiederholungen schickt): Ist `offset > pos` (Lücke), wird die Lücke mit `*` aufgefüllt und `(pos,len)` in eine REQ-Liste + `.r`-Indexdatei geschrieben; ist `offset < pos`, wird der Block ignoriert (nur Vorwärts!). Die Länge wird aus dem Block (`blocklen - 6`), nicht aus dem LEN-Feld genommen. Daher: **DATA immer streng in aufsteigender Reihenfolge senden**; Spec Abschn. 5: "Send data in original order" ist verbindlich. `[V]`
- Empfänger-Antwort auf FIN bei vollständiger Datei: FINACK (MD5-Feld), danach "DIDADIT-RX OK ..." Statusmeldung der Box als Text. `[V]`

### Resume
- **OpenBCM als Empfänger (Upload zur Box)**: Existiert unter dem INFO-Dateinamen im Zielpfad schon eine Datei, wird `OFFSET = Dateigröße` gesendet und angehängt. Es wird **kein** Hash verglichen (PART_MD5 wird nicht gesendet), d. h. gleicher Name = gleiche Datei. Gibt es zusätzlich `<name>.r` (Lückenliste: 32 Byte MD5-Hex, LF, dann 8-Byte-Paare), wird die REQ-Liste daraus geladen. `[V]` (Nebenwirkung `[I]`: bei Resume wird intern `f->size` auf die vorhandene Dateigröße gesetzt und bei FIN als Dateiende genommen -> OpenBCM kann bei Resume eine unvollständige Datei vorzeitig für komplett halten; eigene Sendelogik muss nach FIN auf FINACK bzw. REQ achten.)
- **OpenBCM als Sender (Download)**: akzeptiert beliebigen `OFFSET` aus START und sendet ab dort (`send_file_data(resume_offset, size-resume_offset, blocksize)`). Ohne PART_MD5 keine Prüfung. -> Für Resume-Download: vorhandene Teildatei messen, `OFFSET=<Größe>` senden, **ohne** PART_MD5. Am Ende selbst MD5/Größe gegen INFO prüfen. `[V]`
- Spec-Variante: PARTMD5 nur wenn der Empfänger nicht entscheiden kann, ob es dieselbe Datei ist; bei Abweichung startet der Sender bei Offset 0. `[V Q2]`

### Timeouts, Abbruch
- Spec: Jeder Nicht-DATA-Block verlangt eine Antwort; ohne Reaktion nach implementierungsabhängiger Zeit wird der Block wiederholt, nach **5 Wiederholungen** wird die Verbindung getrennt. `[V Q2]`
- OpenBCM implementiert **keine** Timeouts/Retries in `didadit.cpp`; es blockiert in `rx_block()` (Abbruch nur über Disconnect). ECHOREQ wird nur im START-Warte- bzw. FIN-Warte-Zustand beantwortet. `[V]`
- Abbruch: ABORT-Block (11) jederzeit; ERR-Block (3) mit Text `"<code> <text>"`; Fehlercodes: 100 Unexpected block type, 101 REQ out of range, 102 MD5 validation error, 103 PARTMD5 format error, 104 Invalid offset/blocksize, 150 Unknown block type (nicht fatal), 200-206/208 Fehler in INFO/START, 300 Datei nicht anlegbar. Zweite Ziffer < 5 = fatal. `[V Q2 App. B]`
- OpenBCM-Eigenheit: `tx_ERR()` sendet nicht den übergebenen Text, sondern den Inhalt von `b->line` (Bug) -> ERR-Text von OpenBCM ist unzuverlässig, nur den Typ 3 auswerten. `[V]`
- OpenBCM-Sender reagiert auf unerwartete Blöcke (nicht START/ECHOREQ/ERR) mit ERR "100 Unexpected block type" und Abbruch; Empfänger bei unerwartetem Typ (nicht DATA/FIN) mit ABORT-Block. `[V]`

## 5. Auslösung mit OpenBCM in der Praxis

**[V Q1 read.cpp, send.cpp, filesurf.cpp, sysop.cpp, alter.cpp, msg/help.*]**

Download (Box -> Nutzer):
- Der Nutzer stellt mit **`ALTER BINMODE DIDADIT`** (`A B DIDADIT`; Alternativen AUTOBIN | YAPP) den Binärmodus ein. Danach löst ein normales **`READ`/`R <nr>`** auf eine Mail mit `#BIN#`-Kopf DIDADIT aus (`read.cpp: if u->binmode == BINMODE_DIDADIT`). Die Box gibt einen Hinweistext aus ("Starting DIDADIT-Download", `msg/messages.gb:364`, übersetzbar) und sendet dann `\n#DIDADIT#\n` + INFO-Block. Dateiname = Name aus dem `#BIN#`-Header (nach dem letzten `#`).
- Im Dateiserver (Filesurf): **`FS DGET <datei>`** (laut Hilfe "DGet"; im `help.dl` für Upload auch "DPet" – Tippfehler, korrekt `DPUT`). Sysop: `RDIDADIT`/`WDIDADIT` (`RD`/`WD` in der Hilfe).
- Ablauf: Box `\n#DIDADIT#\n` + INFO -> Client `\n#OK#\n` + START -> Box DATA... FIN -> Client FINACK/REQ. Danach ggf. `next_cmd`, anschließend Prompt. Nach Erfolg schreibt die Box eine Meldung "DIDADIT-TX OK ... bit/s" (Text `m_txok`).
- Vor `#DIDADIT#` kann Klartext (Hinweiszeile, Leerzeilen) kommen. Der Client sollte auf die Zeile `#DIDADIT#` warten und erst danach Blöcke parsen (Block-Start = erstes `C0` danach).
- Das Programm muss während der Binärphase den AX.25-Stream als reinen Bytestrom behandeln (kein Zeilen-/Textparser, `0x0D/0x0A` sind Daten).

Upload (Nutzer -> Box):
- Als Mail: normal `S <rufzeichen>`, Betreff, Text wie üblich; **eine Textzeile `#DIDADIT#`** (am Zeilenanfang, `send.cpp: linestart && !strncmp(line,"#DIDADIT#",9)`) startet den Empfang. Die Box antwortet `\n#OK#\n`, erwartet **sofort den INFO-Block** (die Header-Zeile wurde schon gelesen, `set_waitforheader(0)`), antwortet mit START (OFFSET=0 oder Resume), empfängt, sendet FINACK, speichert die Datei als AutoBIN-Mail (Conttype 'B', Header `#BIN#<size>#|<crc16>#$<dostime>#<name>`) und gibt `DIDADIT-RX OK <crc>/<hex>h, <n> bit/s` aus. Nicht bei Forward-Zielen FBB/SMTP/NNTP/HTTP (dort wird die Zeile entschärft). Mail-Upload braucht also nur ein Textprotokoll-Detail: zuerst Zeile `#DIDADIT#`, **dann** Block-INFO.
- Im Dateiserver: **`FS DPUT`** ohne Argument (mit Argument -> Syntaxhilfe). Die Box wartet dort "Waiting for DIDADIT file" (`m_filewaiting`), ignoriert Leerzeilen und erwartet die Zeile `#DIDADIT#` (sonst `m_filenotstored`), danach `\n#OK#\n`, INFO usw. Zieldatei darf nicht existieren (`!fileexists`) – das Resume über vorhandene Datei greift über den Dateinamen aus INFO im Filesurf-Pfad.
- Sysop: `WDIDADIT [pfad]`.

Grenzen/Eigenheiten:
- Dateiname <= 50 Zeichen (BIN-Header), sonst gekürzt mit Erhalt der Endung.
- Leere Dateien (`size == 0`) werden beim Senden abgelehnt.
- Die Box schreibt fehlende Bereiche vorläufig als `*` und führt eine `.r`-Datei; für Interop nicht relevant, aber Dateien können vorübergehend Platzhalterbytes enthalten, falls DATA-Blöcke fehlten.
- In `changes.txt`: "DIDADIT/YAPP/BIN-Empfangsmeldungen (z. B. von WPP, Winstop) werden als Boxkommando ignoriert"; "#ABORT# beim Binärauslesen: Puffer wird abgeräumt (viele #OK# -> RNR)"; "#BIN# und #DIDADIT# in HTTP-Sessions ignoriert".
- Keine Tests gegen eine laufende Box durchgeführt – alles aus Quelltext.

## 6. Kompression

- **Spec Appendix A** `[V Q2]`: Optionale Erweiterung (WinSTOP, DL8NJY). Sender ergänzt in INFO eine Zeile `COMPRESS=Type1,Length1[,Type2,Length2]...` (Type = LZH wie bei FBB-Forwarding oder gzip; Length = komprimierte Größe). Unterstützt der Empfänger einen Typ, schreibt er `COMPRESS=Type` in den START-Block; danach wird komprimiert übertragen; SIZE bleibt die unkomprimierte Größe, die Offsets/Größen im Datenstrom beziehen sich auf die komprimierte Länge. Fehler 208 "Compression type not supported". Features-Tag `FEATURES=CHAT` für Chat (Block 12).
- **OpenBCM** `[V]`: **keine** Unterstützung (`grep -i compress|FEATURES didadit.cpp` ohne Treffer; INFO enthält kein COMPRESS/FEATURES, Parser kennt sie nicht). OpenBCM überträgt immer unkomprimiert. Gegenüber OpenBCM daher: kein COMPRESS-Tag senden (Tags werden zwar ignoriert, aber der Sender würde unkomprimiert liefern).

## 7. Testvektoren

**[T]** – berechnet mit einem Python-Nachbau der C-Logik (CRC-THP, Stuffing, LE-Felder), Tabelle gegen `crctab.h` verifiziert. Nicht gegen reale Gegenstelle geprüft. Alle Werte hex, vollständige Frames inkl. FEND.

Konstanten: Datei `hello` (5 Byte "hello"), MD5 binär `5d41402abc4b2a76b9719d911017c592`.

- CRC-THP: `crc("123456789") = 0xBEEF`; `crc(00 06) = 0x0600` (Typ 6 allein); CRC-16/XMODEM("123456789") = 0x31C3 = THP("123456789"||0000).
- ECHOREQ (Typ 9, kein MD5, keine Daten): `c009000009c0` (Typ `09 00`, CRC `00 09`).
- ABORT (11, mit MD5): `c00b005d41402abc4b2a76b9719d911017c592c639c0`
- FIN (5, MD5, keine Daten): `c005005d41402abc4b2a76b9719d911017c592f8e8c0`
- FINACK (7): `c007005d41402abc4b2a76b9719d911017c59291a8c0`
- REQ (6) für offset=0,len=5: `c006005d41402abc4b2a76b9719d911017c59200000000050000002674c0`
  (Nutzlast `00000000 05000000`)
- DATA (4) offset=0, len=5, "hello": `c004005d41402abc4b2a76b9719d911017c592 00000000 0500 68656c6c6f 1485 c0`
  = `c004005d41402abc4b2a76b9719d911017c59200000000050068656c6c6f1485c0`
- DATA mit Stuffing: offset=0, len=3, Nutzdaten `C0 DB 41`: `c004005d41402abc4b2a76b9719d911017c592000000000300dbdcdbdd41d623c0` (Nutzdatenbytes `c0 db 41` erscheinen als `db dc db dd 41`)
- START: Text `OFFSET=0\rBLOCKSIZE=4096\rVERSION=0.9.1\r`:
  `c002004f46465345543d300d424c4f434b53495a453d343039360d56455253494f4e3d302e392e310d74d0c0`
- INFO: `FILENAME=hello.txt\rPATH=\rSIZE=5\rMD5=5d41402abc4b2a76b9719d911017c592\rTIME=1000000000\rBLOCKSIZE=4096\rVERSION=0.9.1\r`:
  `c0010046494c454e414d453d68656c6c6f2e7478740d504154483d0d53495a453d350d4d44353d35643431343032616263346232613736623937313964393131303137633539320d54494d453d313030303030303030300d424c4f434b53495a453d343039360d56455253494f4e3d302e392e310d888dc0`
  (CRC 0x8D88 -> Bytes `88 8d`)

Hinweis: In den Vektoren steht die CRC jeweils unmittelbar vor dem schließenden `c0` (z. B. DATA: `14 85` -> CRC 0x8514). Wenn ein CRC-Byte 0xC0/0xDB ist, wird es wie jedes Byte gestuft.

## 8. Zusammenfassung der Interop-Fallen (für hamterm)

1. CRC ist THP (Poly 0x1021, Init 0, kein Anhang von Nullen, keine Reflexion), LE im Frame, deckt Typ+MD5+Daten ab; nicht mit `crc16::XMODEM` verwechseln.
2. Typ 2 Byte LE; FIN=5, REQ=6; ABORT mit MD5 senden, Empfang tolerant (0 oder 16 Byte).
3. Text-Blöcke: Zeilen mit CR (nicht LF), Hex-MD5 lowercase, VERSION=0.9.1.
4. Immer streng aufsteigend senden; Blocksize <= 4096 senden/annehmen; START-Block klein halten (OpenBCM-Puffer 1000 Byte beim Senden).
5. PART_MD5/PARTMD5 weglassen; Resume nur über OFFSET; Datei danach selbst gegen INFO.MD5/SIZE prüfen.
6. Keine Kompression gegenüber OpenBCM (nur Spec/WinSTOP).
7. OpenBCM macht keine Timeouts/Retransmits; eigener Client sollte Timeout + Abbruch (ABORT/Disconnect) selbst haben.
8. Trigger: Download = `ALTER BINMODE DIDADIT` + `READ`, oder `FS DGET`; Upload = Zeile `#DIDADIT#` im Mailtext bzw. `FS DPUT`; Client antwortet auf `#DIDADIT#` + INFO mit `\r#OK#\r` + START.
