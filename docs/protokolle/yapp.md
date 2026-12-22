# YAPP / YAPP-C: Implementierungsreferenz (Byte-genau)

Legende: **[V]** = aus Quelltext/Spezifikation verifiziert (URL/Datei genannt), **[I]** = abgeleitet/Empfehlung, nicht direkt belegt.
Alle Aussagen zu Peers beruhen auf gelesenem Quellcode, nichts wurde gegen echte Gegenstellen getestet.

## 0. Quellen (alle gelesen)

| Kürzel | Quelle |
|---|---|
| SPEC | WA7MBL YAPP Rev 1.1 (1986) inkl. Anhang "YappC/Resume/TPK/FBB 5.14": https://www.ir3ip.net/iw3fqg/doc/yapp.htm (Spiegel: https://www.qsl.net/oe8djk/pr4yapp.html); FBB-Anhang 19: https://www.qsl.net/pe1nmb/bbs/fbb/fmtyapex.htm |
| BCM | OpenBCM `yapp.cpp`, `yapp.h`: https://github.com/oe5hpm/openBCM/blob/master/yapp.cpp (Klasse `fileio_yapp`, Autor DH3MB, 1999) |
| LINPAC | https://github.com/srl295/linpac/blob/develop/src/applications/yapp.cc (Branch `develop`; `master` existiert nicht) |
| AX25A | ax25-apps `call/yapp.c` (J. Naylor, YAPP-C+Resume von S N Henson): https://sources.debian.org/src/ax25-apps/0.0.8-rc5%2Bgit20190411%2B0ff1383-4/call/yapp.c |
| TNT | TNT (DL4YBG), `src/yapp.c`, `src/remote.c`, `doc/tnt.doc`: https://github.com/hb9xar/TNT (Branch `main`). yapp.c ist ein Derivat von AX25A/DPBOX (DL8HBS). |

(Win)GT/GP: kein Quelltext gefunden; Verhalten nur über SPEC-Konformität anzunehmen [I]. FBB/TPK sind die Ursprungsimplementierungen der Erweiterungen (SPEC-Anhang).

---

## 1. Pakettypen und Byte-Layouts

Alles ist ein **Bytestrom**, es gibt keine Frame-Begrenzung. Jedes Paket hat als erstes Byte einen Typ. Ein Paket "len" bedeutet: Anzahl der folgenden Bytes (ohne das len-Byte selbst).

Steuerzeichen [V, `mail.h` BCM / SPEC]: NUL=00 SOH=01 STX=02 ETX=03 EOT=04 ENQ=05 ACK=06 DLE=10 NAK=15 CAN=18.

| Kürzel | Name | Bytes | Richtung |
|---|---|---|---|
| SI | Send_Init | `05 01` | Sender -> Empfänger |
| RR | Rcv_Rdy | `06 01` | E -> S (bereit, Header bitte senden) |
| RF | Rcv_File | `06 02` | E -> S (Datei akzeptiert, plain YAPP, direkt Daten) |
| RT | Rcv_TPK | `06 06` | E -> S (akzeptiert, **YAPP-C mit Prüfsumme**) |
| AF | Ack_EOF | `06 03` | E -> S |
| AT | Ack_EOT | `06 04` | E -> S |
| CA | Can_Ack | `06 05` | beide |
| HD | Send_Hdr | `01 len NAME 00 SIZE 00` (plain) bzw. `01 len NAME 00 SIZE 00 DATETIME 00` (YAPP-C) | S -> E |
| DT | Send_Data | `02 len DATA...` (plain) bzw. `02 len DATA... CHK` (YAPP-C) | S -> E |
| EF | Send_EOF | `03 01` | S -> E |
| ET | Send_EOT | `04 01` | S -> E |
| NR | Not_Rdy | `15 len [REASON ascii]` | beide |
| RE | Resume | `15 len 'R' 00 SIZE-ascii 00` (plain) bzw. `... 'C' 00` (YAPP-C) | E -> S |
| CN | Cancel | `18 len [REASON ascii]` | beide |
| RI | Rcv_Init (Server-Modus) | `05 02 len FILESPEC` | nur SPEC; in keinem der gelesenen Clients/BCM implementiert |
| TX | Text (Server-Modus) | `10 len TEXT` | nur SPEC; LINPAC erkennt DLE nur in der Framelängenlogik |

Quellen: SPEC (Tabelle "YAPP PACKET TYPES"); Bytewerte durch BCM `yapp.cpp` (`tx_RR` ACK 0x01 usw.), LINPAC `send_*`, AX25A `Send_*` bestätigt [V].

### 1.1 Längenfelder

* **DT**: len 1..255 = Datenbytes; **len 0 bedeutet 256** [V: SPEC "if len=0 then data length = 256"; BCM `tx_DT`: `if (length == 256) length = 0`; BCM rx `if (!length) length = 256`; AX25A/TNT/LINPAC ebenso]. In YAPP-C zählt len **nicht** das Prüfsummenbyte [V SPEC: "len not include chksum byte"].
* **HD, NR, CN, RE**: len ist 1 Byte, kein Sonderfall "0=256" in BCM/LINPAC. AX25A und TNT interpretieren bei HD len=0 als 256 [V, AX25A `if (length == 0) length = 256`]. Praktisch nie relevant (Dateiname+Zahlen < 255) [I]. NR/CN-Grund wird bei AX25A auf 255 gekürzt [V].
* **HD-len** = Länge(NAME)+1 + Länge(SIZE)+1 [+ 8+1 bei YAPP-C]. BCM: `strlen(name)+strlen(size)+11` [V `tx_HD`]. AX25A: `len += 9` [V]. Dateiname ohne Pfad (BCM: `f->name` ohne Pfad; TNT `del_path`) [V]; Empfänger sollte Pfadanteile (`/`, `\`, `:`) trotzdem entfernen (TNT `del_path`, LINPAC `strrchr('/')`) [V]. Sicherheit: nie Pfade übernehmen [I].
* **SIZE**: Dezimal-ASCII, Gesamtdateigröße in Bytes (BCM: `f->size` = Dateigröße minus `offset`) [V]. Es gibt keine Garantie, dass die Zahl stimmt; TNT/LINPAC nutzen sie nur zur Anzeige [V].
* **DATETIME (YAPP-C)**: genau 8 ASCII-Hexziffern = DOS-Datum (4 Hex) gefolgt von DOS-Zeit (4 Hex), danach 00 [V SPEC: "[Date] [Time] 4 hexadecimal characters"; BCM `putf("%08lX", f->dostime)`; TNT 4+4 Stellen]. DOS-Datum = ((Jahr-1980)<<9)|(Monat<<5)|Tag; DOS-Zeit = (Std<<11)|(Min<<5)|(Sek/2) [V TNT `Make_DDate/Make_DTime`, LINPAC `dateinfo`]. 32-bit-Wert = (Datum<<16)|Zeit.
  * LINPAC sendet `%8lX` (**führende Leerzeichen statt 0** möglich) [V `send_HD`]; BCM liest per `sscanf("%lX")` (toleriert Leerzeichen), TNT erwartet exakt 8 Zeichen (`strlen(hfield[2]) == 8`) und ignoriert sonst das Datum [V]. Eigener Sender: immer 8 Stellen mit führenden Nullen. Eigener Empfänger: tolerant parsen (trimmen) [I].
  * TNT-Sender übergibt `tm_mon` ohne +1 an `Make_DDate` (Monat 0-basiert, sieht nach Fehler aus) [V `yapp.c` `sfgetdatime`]; Datum von TNT daher mit Vorsicht behandeln [I].
  * Zeitzone: DOS-Zeit ist lokale Zeit ohne Zone [I].
* **YAPP-C-Erkennung beim Empfänger**: Header hat ein drittes Feld (nach dem 2. NUL kommt noch Text) [V BCM `getvalid()`, AX25A zählt Felder, TNT zählt NULs]. Für eine reine Erkennung zählt man NULs im HD-Payload: 2 = plain, 3 = YAPP-C.
* **Prüfsumme**: Summe aller Datenbytes mod 256 (8-bit, wie XMODEM), ein Byte, nach den Daten, nicht in len enthalten [V SPEC "sum of all data bytes anded with FF"; BCM `checksum += (char)`; AX25A `unsigned char sum`]. Bei Fehler: Empfänger sendet **CN** und geht in CW [V SPEC; AX25A "Bad Checksum"; BCM `tx_CN("Checksum error"); wait_CA()`].

### 1.2 Wer entscheidet, ob YAPP-C benutzt wird

Der **Empfänger** entscheidet, der Sender muss folgen [V SPEC "When sender get this packet he MUST use YappC"]:

* Header ohne Datumsfeld -> Empfänger antwortet RF (plain). (Ohne Datum kann kein RT gesendet werden, BCM: `if (yappc) RT else RF`.)
* Header mit Datum -> Empfänger **darf** RT senden (-> YAPP-C) oder RF (-> plain, Datum wird behalten).
* Resume-Antwort: `'C' 00` am Ende = YAPP-C, ohne = plain.
* Praxis: BCM antwortet auf Header **mit** Datum immer RT bzw. RE+C; AX25A/TNT ebenfalls (nur wenn Header 3 Felder hatte). LINPAC-Empfänger antwortet immer RF/RE ohne C (also nie YAPP-C) [V alle Quellen].
* Sender-Seite: RT, RF und RE akzeptieren; yappc-Flag setzen bei RT oder bei RE mit abschließendem `C 00` [V BCM `_tx` SH-Zustand, LINPAC, AX25A, TNT].
* Reihenfolge-Quirk: AX25A/TNT-Sender setzen `yappc=1` bei RT; wenn der Empfänger direkt nach SI mit RF antwortet (Header übersprungen), ist es plain (BCM `YAPP_PACKET_RF` im Zustand S -> SD) [V].

### 1.3 Resume (RE)

Layout: `15 len 52 00 <dezimal> 00 [43 00]` mit `len = Anzahl der Dezimalziffern + 3` (plain) bzw. `+5` (mit `C 00`) [V SPEC-Diagramm; LINPAC `send_RE`: `strlen(s)+3`; AX25A `Send_RS`/TNT: `strlen+5` mit C].

* Semantik: `<dezimal>` = Länge der beim Empfänger bereits vorhandenen Datei. Der Sender setzt die Dateiposition auf diesen Offset (`fseek`) und sendet ab dort weiter; die im HD gesendete SIZE bleibt die Gesamtgröße [V BCM `fseek(f->ptr, offset + f->offset, SEEK_SET)`, LINPAC, AX25A `lseek`]. Empfänger öffnet im Append-Modus [V BCM `"lab"`, LINPAC `fopen("a")`, AX25A `O_APPEND`].
* SPEC-Text sagt "open file for append at -256 byte from EOF" (letzte 256 Byte neu); keiner der gelesenen Clients tut das, alle hängen exakt am Dateiende an [V].
* **Mehrdeutigkeit**: `NAK len ...` ist auch NR. Unterscheidung: `data[0]=='R' && data[1]==0` und len > 3 [V TNT: `buffer[1] <= 3 || buffer[2] != 'R' || buffer[3] != 0` = Abbruch; BCM: `buf[0]=='R' && !buf[1] && i>2`; LINPAC `buf[2]=='R' && buf[3]=='\0'`]. Ein NR mit Grund "R..." plus NUL ist praktisch ausgeschlossen [I].
* Sender-Parsing: Ziffern ab Offset 4 bis NUL; danach prüfen ob `43 00` folgt (BCM: letzte zwei Bytes `C`,`00` mit len-Prüfung; AX25A/TNT prüfen `buffer[len]=='C'`, d.h. das C-Byte liegt auf Index len) [V].
* **BCM-Bug (sicherer Nachweis im Quelltext)**: `tx_RE()` berechnet len immer als `digits+5`, schreibt aber `C 00` nur wenn `yappch`. Bei plain (kein Datum im Header) steht len 2 größer als die tatsächlich gesendeten Bytes -> Strom wird desynchronisiert [V `yapp.cpp` Zeilen `len = sprintf(...) + 5` / `if (yappch)`]. Eigener Sender sollte beim Lesen des RE deshalb nicht nur auf len vertrauen, wenn der Peer BCM ist; praktisch tritt es nur bei Header ohne Datum auf, was ein BCM-Sender selbst nie erzeugt (BCM sendet immer Datum) [I].
* Risiken laut SPEC: kein Dateivergleich; gleiche Namen, andere Datei -> Müll. Empfehlung: Resume nur anbieten, wenn Größe < SIZE und Benutzer zustimmt; sonst NR senden [I].
* BCM-Empfänger (Datei existiert) macht **immer** Resume (kein Überschreiben/Nachfrage) [V `if (f->exists) ... tx_RE`]; das Dateisystem-Kommando `YPUT` für normale User verlangt aber `!fileexists` (siehe 3.), Resume von User-Uploads ist damit nur für Sysop (`WYAPP`) möglich [V filesurf.cpp/sysop.cpp].
* Wenn die Datei beim Empfänger schon vollständig ist (size == SIZE): kein Quelltext behandelt das; RE mit Offset=SIZE führt zu 0 Datenbytes, dann sofort EF. Funktioniert vermutlich [I].

---

## 2. Zustandsautomaten

Zustände (SPEC; BCM/TNT identisch benannt): Sender S, SH, SD, SE, ST; Empfänger R, RH, RD; Abbruch CW (Can_Wait).

### 2.1 Sender

| Zustand | Sende | Erwarte -> Folge |
|---|---|---|
| S | SI (`05 01`) | RR -> SH; RF -> SD; RT -> SD, yappc=1 (LINPAC/AX25A: auch möglich; BCM-Sender akzeptiert RT in S **nicht**, nur RR/RF/NR [V BCM `_tx` S-Zustand]); NR -> Ende; RI `05 02` -> bleibt S [V SPEC/LINPAC]; andere/Timeout -> CN, CW |
| SH | HD | RF -> SD; RT -> SD + yappc; RE -> Offset setzen, ggf. yappc, SD; NR -> Ende; sonst CN `"Protocol violation"` -> CW |
| SD | DT-Blöcke (ohne auf Antworten zu warten) | Datei zu Ende -> SE. Kommt während SD irgendetwas vom Peer: nur CN gültig (-> CA senden, Ende); alles andere = Abbruch [V SPEC: "must be a Cancel, or a TX packet, otherwise Abort"; BCM prüft `getvalid()` pro Block] |
| SE | EF (`03 01`) | AF -> ST (SPEC: weitere Dateien -> SH). Kein AF -> Protokollfehler |
| ST | ET (`04 01`) | AT -> fertig. BCM: kein AT -> nur Meldung "no AT received", trotzdem Ende [V]; AX25A: Nicht-AT = CN |

Mehrere Dateien nacheinander (SE->SH nach AF) laut SPEC; **BCM-Sender, LINPAC und TNT senden nur eine Datei pro Sitzung** [V]. BCM-Empfänger akzeptiert mehrere (RH nach EF) [V].

* Es gibt **keine Quittung pro DT-Block**. Flusskontrolle liefert nur AX.25 (Fenster/RR). Sender darf einfach Blöcke in den Sendepuffer schreiben [V].
* Datei, die ein Vielfaches von 256 ist: BCM sendet nach dem letzten vollen Block direkt EF (kein 0-Längen-Block) [V `c == EOF && length` Bedingung]. **DT mit len=0 ist 256 Byte, niemals "leer"** (AX25A sendet bei outlen==0 gar kein DT, [V]).
* **Leere Datei**: 0 DT-Blöcke, direkt EF [I aus BCM-Schleife: `length==0` bei EOF -> kein DT].

### 2.2 Empfänger

| Zustand | Erwarte | Aktion / Sende -> Folge |
|---|---|---|
| R | SI | RR -> RH. (SPEC-Option: ohne Header sofort RF/RT -> RD; keiner der Peers tut es) |
| R | NR | Ende (Sender nicht bereit) |
| R | sonst | LINPAC: ignorieren und weiter warten (1-Byte-Resync); BCM/AX25A/TNT: CN `"Unexpected YAPP-sequence ..."` bzw. `"Unknown code"` und Ende [V] |
| RH | HD | Datei öffnen; RF/RT (neu) bzw. RE (existiert) -> RD; Dateiöffnung/Platz scheitert -> NR mit Grund ("Cannot write to file", "Invalid filename") -> Ende |
| RH | SI | ignorieren, bleibt RH [V BCM, TNT] |
| RH | ET | AT senden -> Ende (erfolgreich) |
| RD | DT | Daten (und CHK prüfen bei yappc) speichern. Prüfsummenfehler: CN `"Checksum error"`/`"Bad Checksum"` -> CW |
| RD | EF | Datei schließen (Datum setzen), AF -> RH |
| RD | CN | CA senden -> Ende |
| beliebig (außer CW) | CN | CA senden -> Ende |

### 2.3 Cancel / CW

* Abbrechender sendet CN (`18 len reason`), geht in CW und wartet auf CA (`06 05`). Auf CN antwortet man mit CA und beendet [V SPEC; LINPAC `STATE_CW`: bei Nicht-CA sendet es weiter CA, bei Timeout (120 s) Ende; BCM `wait_CA()` scannt den Strom nach `06 05` (zwei beliebige Alignments), ohne Timeout, ohne Zähler [V]].
* Nach CN/CA ist der Bytestrom wieder Text. Der Zustand der Verbindung bleibt (AX.25 bleibt connected) [I].
* Zwischen CN und CA können noch bereits gesendete DT/EF-Bytes beim Peer eintreffen; im CW-Zustand ignorieren (LINPAC antwortet auf alles Fremde mit weiteren CA) [V]. Robust: in CW Strom nach `06 05` durchsuchen [I].

### 2.4 Timeouts und Wiederholungen

* SPEC: "all states except Send Data should timeout ... Tc (Crash timer)", Wert nicht festgelegt.
* LINPAC: TIMEOUT 120 s je Warteschritt, RETRY 3 (nur für SI im Zustand S: SI wird bei Timeout erneut gesendet, nach >3 Timeouts CN "Transmit timeout"); in SE **kein** Timeout-Abbruch, "because physical transfer can be longer than expected" [V Kommentar im Quelltext].
* AX25A: 300 s [V]. TNT: keine eigenen Timer (kommt über Terminalmodus/Verbindungsabbruch) [V].
* BCM: im yapp.cpp **keine Timeouts** und keine Wiederholung; `getv()` blockiert, Abbruch nur durch Verbindungsende bzw. Box-Inaktivitäts-Timer [V (kein Timer im Code), I (Inaktivitätstimer)].
* Empfehlung: 120 s Idle-Timeout in allen Wartezuständen außer SD und SE (SE besser länger, 300 s); SI höchstens 3-mal wiederholen [I]. **Achtung**: Nicht jede Gegenstelle ist beim Absenden von SI schon bereit (siehe 3.2). Wiederholtes SI wird von RH-Empfängern ignoriert [V], von R-Empfängern korrekt mit erneutem RR beantwortet (doppeltes RR kann der Sender in SH als "unerwartet" werten: LINPAC/BCM -> Protokollfehler) [I]. Besser: SI genau einmal pro 20-30 s oder erst wenn Peer-Text "wartet" erkannt wurde [I].

### 2.5 Text-/Fremdbytes im Strom

* YAPP definiert keine Textzeilen innerhalb der Übertragung. Vor SI und nach AT/CA ist der Strom normaler Text (Boxprompts etc.) [V Verhalten BCM: gibt `m_yapp_waiting`-Text aus, bevor es SI erwartet].
* Pakettyp wird nur am ersten Byte erkannt. Empfänger in Zustand R sollte unbekannte Bytes (Textreste) **verwerfen** statt abzubrechen (wie LINPAC) [I, LINPAC V]. Empfänger-Quirk: BCM bricht bei Müll vor SI ab, daher dort erst SI senden, wenn die Box den Text "Now waiting for YAPP-file" geschickt hat (siehe 3.2) [I].
* **Kein Zeilenende-Umbau**: Binärmodus. LINPAC dokumentiert "Yapp works in binary mode" [V]. OpenBCM wendet auf `getv()` eine `charset_rx()`-Konvertierung an, wenn `b->charset` gesetzt ist [V inout.cpp `getv`]; für den User ist das Zeichensatz-Setting der Box potentiell datenverfälschend, im Client nicht beeinflussbar [I].
* LinPac-Auto-Start: `watch 0 "\x5\x1" ":yapp"` in `macro/init.mac` - der Empfänger startet automatisch, sobald die Bytefolge `05 01` im Strom auftaucht [V]. TNT (`AUTOYAPP`): Daten-Frame, dessen **letzte zwei Bytes** `05 01` sind [V `remote.c check_autoyapp`]. => Sender sollte SI als eigenes Segment/am Ende eines I-Frames senden (Flush).

### 2.6 Strom-Parser (empfohlen, aus AX25A/TNT/LINPAC abgeleitet)

Typbyte `b0`, wenn >=2 Bytes vorhanden:
* `06`, `03`, `04`: Gesamtlänge 2.
* `05`: wenn `b1==01` Länge 2; sonst (RI `05 02 len ...`) Länge 3+len [V LINPAC]. (AX25A/TNT behandeln ENQ immer als 2 Bytes.)
* `01`, `15`, `18`, `10`: Länge 2+len.
* `02`: Länge 2 + (len==0 ? 256 : len) + (yappc ? 1 : 0).
* sonst: 1 Byte verwerfen (Resync, LINPAC) bzw. Fehler.

Beachte LINPAC-Empfänger-Bug: bei STX mit len=0 (256 Byte) ist `eofrm` sofort wahr (buflen>=2 && buflen>=0+2), der Block würde falsch zerlegt [V `yapp.cc` Frame-Erkennung]. LINPAC-Sender nutzt deshalb nur max. 250 Byte (`DATALEN 250`) [V]. Gegenstelle LINPAC: **Blockgröße <= 250 wählen** und kein YAPP-C anbieten (LINPAC antwortet nie RT).

---

## 3. Start einer Übertragung in der Praxis

### 3.1 OpenBCM: **unterstützt YAPP** (kompiliert nur mit `FEATURE_YAPP`)

* `config.h` Zeile 28: `#define FEATURE_YAPP       // Enable the YAPP file transfer protocol` (Standard an; in `SMALL_*`-Builds ausgeschaltet, Zeile 139) [V https://github.com/oe5hpm/openBCM/blob/master/config.h]. Boxen können YAPP also deaktiviert haben; dann sind die Kommandos unbekannt [I].
* Implementierung: `yapp.cpp`/`yapp.h`, Klasse `fileio_yapp : public fileio` mit `_rx()`/`_tx()`; Vollständiges Quellfile oben analysiert [V].
* **Kommandos (nur im Fileserver/Filesurf-Modus `FS`/`FILESURF`)**, `filesurf.cpp` ca. Z. 639 / 886-940 [V]:
  * `YGET <datei>` (Alias `RYAPP`): Box sendet die Datei per YAPP -> Box ist **Sender**: `fio.usefile(temp); fio.tx();`. Bedingung `pathallowed(temp,1) && fileexists`. Box sendet **sofort SI** (`tx_SI`), Client muss mit RR/RF/RT antworten.
  * `YPUT <datei>` (Alias `WYAPP`): Box empfängt -> Box ist **Empfänger**: Bedingung `pathallowed(temp,2) && !fileexists(temp,1)`. Box gibt `m_yapp_waiting` ("Now waiting for YAPP-file %s") aus und wartet auf SI. Existiert die Datei, wird (außerhalb des User-Pfads) Resume über RE angeboten.
  * Sysop-Kommandos `RYAPP <datei>` / `WYAPP <datei>` im Hauptmenü (`sysop.cpp` Z. 543-556) [V]; Hilfe: "(only sysop)" [V `msg/help.gb`].
  * Hilfetext FS: `YGET <file> get file with yapp protocol`, `YPUT <file> send file with yapp protocol` (`msg/help.gb` Z. 1173) [V].
* **Einstellung `ALTER BINMODE [AUTOBIN | YAPP | DIDADIT]`** (`alter.cpp` Z. 1645): setzt `u->binmode = BINMODE_YAPP (=1)` [V]. **Einschränkung**: `read.cpp::sendbin` (Mail-Lesen) wertet nur `BINMODE_DIDADIT` und `BINMODE_BINSPLIT` aus; für BINMODE_YAPP gibt es in dieser Stelle keinen Zweig, es wird weiter AutoBIN (`#BIN#`) benutzt [V read.cpp Z. 1226-1260; grep nach `BINMODE_` findet YAPP nur in alter.cpp]. => Binäre BBS-Mails kommen **nicht** per YAPP, nur Dateien aus dem Filesurf.
* Trigger-Zeichenketten im Kommandotabellen-Eintrag `"(YAPP-RX):"`, `"(YAPP-TX):"` (`main.cpp`, `filesurf.cpp`) sind nur Textmarker, damit Gegenstellen-Header nicht als Kommando missverstanden werden; sie machen nichts [V, `case d_yapprx: case d_yapptx: ... break;`].
* Die Box ist als Sender standardmäßig **YAPP-C-fähig, sendet Datum im HD immer** und schaltet auf YAPP-C, sobald der Client RT/RE+C antwortet [V]. Als Empfänger antwortet sie auf einen Header mit Datum mit RT/RE+C, d.h. **YAPP-C ist dort der Normalfall**; ein Client, der RF antworten will, darf das nur beim Header **ohne** Datum erwarten/sollte einfach plain-HD senden [V].
* Sonstige Details BCM [V]:
  * Sender: Blockgröße **256** (Puffer `buf[256]`, `length == 256`), kein Bezug auf paclen; `waitfor(e_ticsfull)` nach jedem Block (Pufferfüllstand).
  * BCM-Sender akzeptiert in Zustand S nur RR/RF/NR (RT nicht); in SH RT/RF/NR(RE).
  * Fehlende Datei beim Empfänger: `f->ptr = s_fopen(..., "lwb")`, keine Fehlerbehandlung (`// TODO`), d.h. kein NR bei Schreibfehler.
  * Empfänger BCM verwirft bei Prüfsummenfehler den Block, sendet CN, wartet auf CA (`wait_CA`), **läuft aber weiter** in der Schleife (state bleibt RD) [V].
  * Gleichzeitige Daten während TX: erkennt nur CN, sonst Abbruch ohne CN [V].
  * `RT` an BCM-Sender wird in S nicht akzeptiert -> Client darf RT/RE erst nach HD senden (also RR zuerst) [V].
* Weitere Aufrufer von `fileio_yapp`: `runutils.cpp` Z. 419-427 (Runutil-Ausgabedatei `yappoutput`), `fwd_fbb.cpp` enthält **kein** YAPP-Dateiprotokoll, sondern ein "YAPP-ähnliches" Blockformat für FBB-Forwarding (`rx_yapp_header` usw.), siehe unten [V].
* **Nicht verwechseln**: `fwd_fbb.cpp` `tx_yapp_data()` usw. sind FBB-Forward-Blöcke (STX/Länge/CRC) und **nicht** das YAPP-Dateiprotokoll [V `fwd_fbb.cpp` Z. 291-560, 1132-1470].

### 3.2 Start per Benutzerkommando (Clients)

| Programm | Senden | Empfangen | Auto-Start |
|---|---|---|---|
| LinPac | `:yput <datei>` (Kommando `yapptx`, Flags `BRP`, `src/applications/commands`) | `:yapp` (Flags `BR`) | `watch 0 "\x5\x1" ":yapp"` (init.mac) startet Empfang bei SI [V] |
| TNT | `SENDYAPP <datei>` (Typ "TY"); remote `//RYAPP` | `READYAPP [datei]` ("RY"); remote `//WYAPP <datei>` | `AUTOYAPP ON`, Empfang in `yapp_dir` [V doc/tnt.doc] |
| ax25-apps `call` | `~yu <datei>` (U = Upload) | `~yd [datei]` (D = Download) | nein [V] |
| OpenBCM (Server) | `YGET`/`RYAPP` (Box sendet) | `YPUT`/`WYAPP` (Box empfängt) | nein [V] |

Typischer Ablauf Download von BCM: Client schickt `YGET name\r`; Box sendet SI (`05 01`); Client (Empfänger) antwortet RR -> Box sendet HD -> Client RT (neu) oder RE (vorhanden) -> DT... -> EF -> Client AF -> Box ET -> Client AT -> Box zeigt Meldung "YAPP-TX ok" (Text); danach wieder Text.
Typischer Ablauf Upload zu BCM: Client `YPUT name\r`; Box druckt "Now waiting for YAPP-file ..."; **erst danach** SI senden. Client wartet auf RR, sendet HD, wartet auf RT/RF/RE, dann DT... EF, wartet AF, ET, wartet AT.
Wartedauer: SPEC sagt, der Sender soll dem Empfänger "ample time" geben. BCM wartet ohne Timeout, aber der Text vor SI wird gelesen und führt zu CN, wenn er in den YAPP-Parser gerät [I]: SI **nach** dem Ende des Prompttexts senden.

---

## 4. Blockgröße und AX.25

* Max. Datenblock pro DT: **256** laut Protokoll (len 0). In der Praxis: BCM-Sender 256, LINPAC-Sender 250 (`DATALEN`), TNT-Sender 255 (`read(..., 255)`), AX25A-Sender `min(253, paclen-2)` [V]. TNT-Konfig `file_paclen` 20..256 bestimmt die Paketierung des gesamten Stroms [V init.c].
* Paketlänge im Strom: 2 (Kopf) + len + 1 (YAPP-C-CHK) bis max. 259 Bytes (`2+256+1`). SPEC nennt "2-258 bytes" (ohne CHK) [V].
* AX.25: YAPP-Pakete sind **nicht** an I-Frames ausgerichtet. Ein DT-Paket (bis 259 Byte) wird vom Sender-Layer in paclen-große I-Frames (typ. 128 oder 256 Byte; bei paclen 128 -> 2-3 Frames) zerlegt; das Ende eines Pakets fällt irgendwo in einen Frame, und mehrere Pakete (z.B. RR + folgendes) können in einem Frame stehen. Der Empfänger muss einen Strom-Parser mit Puffer benutzen (AX25A/TNT puffern bis zu 1024 Byte) [V].
* AX25A wählt `readlen = min(paclen-2, 253)` damit ein DT-Paket (Kopf + Daten) in **einen** I-Frame passt [V]. Empfehlung: Blockgröße = min(paclen-3, 250); für YAPP-C paclen-3 (Kopf 2 + CHK 1) [I].
* Steuerpakete (SI, HD, RR, EF, ET, AF, AT, CN, RE) sofort flushen (nicht in Sendepuffer warten lassen): BCM `putflush()` nach jedem Steuerpaket, TNT `yapp_timeout` flusht nach `pty_timeout` s [V].
* Der Sender darf Blöcke ohne Wartezeit hintereinander in die AX.25-Sendewarteschlange legen; dabei beachten, dass im SD-Zustand ein eingehendes CN schnell beachtet wird (Warteschlange begrenzen, z.B. max. ~8 Blöcke offen) [I; BCM `waitfor(e_ticsfull)`, TNT `maxfill` (MAXFILL)].

---

## 5. Testvektoren (aus Format abgeleitet, rechnerisch erzeugt, nicht gegen Peer getestet)

Datei `A.TXT`, Inhalt `Hi\n` (`48 69 0A`, 3 Byte), Datum 2025-03-14, Zeit 12:34:56:
DOS-Datum = (45<<9)|(3<<5)|14 = `5A6E`; DOS-Zeit = (12<<11)|(34<<5)|28 = `645C` -> Feld ASCII `"5A6E645C"` = `35 41 36 45 36 34 35 43`. Prüfsumme = 48+69+0A = `BB`.

### 5.1 Plain YAPP (Empfänger antwortet RF), Header ohne Datum

```
S->E  05 01                               SI
E->S  06 01                               RR
S->E  01 08 41 2E 54 58 54 00 33 00       HD  len=8: "A.TXT\0" "3\0"
E->S  06 02                               RF
S->E  02 03 48 69 0A                      DT  len=3, "Hi\n"
S->E  03 01                               EF
E->S  06 03                               AF
S->E  04 01                               ET
E->S  06 04                               AT
```

### 5.2 YAPP-C (Header mit Datum, Empfänger antwortet RT)

```
S->E  05 01                               SI
E->S  06 01                               RR
S->E  01 11 41 2E 54 58 54 00 33 00 35 41 36 45 36 34 35 43 00     HD len=0x11 (=5+1+1+1+9)
E->S  06 06                               RT   => YAPP-C aktiv
S->E  02 03 48 69 0A BB                   DT len=3 + CHK(BB)
S->E  03 01                               EF
E->S  06 03                               AF
S->E  04 01                               ET
E->S  06 04                               AT
```

### 5.3 Resume (Empfänger hat bereits 100 Byte), YAPP-C

```
S->E  05 01 ; E->S 06 01 ; S->E HD (wie 5.2)
E->S  15 08 52 00 31 30 30 00 43 00       RE  len=8: 'R' 00 "100" 00 'C' 00
S->E  02 ... (ab Dateioffset 100, mit CHK)
```
Plain-Variante (kein 'C'): `15 06 52 00 31 30 30 00`.

### 5.4 Cancel

```
E->S  18 0C 42 61 64 20 43 68 65 63 6B 73 75 6D    CN "Bad Checksum" (len 12)
S->E  06 05                                        CA
```

### 5.5 Volle Blöcke

256-Byte-Block: `02 00 <256 Byte> [CHK]`; 255-Byte-Block: `02 FF <255 Byte> [CHK]`. Prüfsumme eines 256-Byte-Blocks mit lauter 0x00 = `00`; Block mit 256x 0x01 = `00` (256 mod 256).

---

## 6. Hinweise für die Implementierung (alle [I], aus dem Vorstehenden abgeleitet)

1. Empfänger: Header mit 3 Feldern -> RT (oder RE+C bei vorhandenem Teil); 2 Felder -> RF (oder RE ohne C).
2. Sender: beim Eintreffen von RT oder RE+C `yappc=true`; DT dann immer mit CHK. Ab diesem Moment gilt für **alle** Blöcke einschließlich des letzten kurzen.
3. Sender: Blocklänge konfigurierbar, Default 250 (kompatibel zu LinPac-Empfänger), nie 256 bei Peer "LinPac" (Parser-Bug).
4. Sender-Eingangsparser muss auch in SD laufen, nur CN auswerten.
5. RE mit Ziffernfolge parsen, Offset > SIZE oder > Dateigröße -> CN "Invalid resume position" (TNT-Verhalten, V).
6. Dateiname: Pfad entfernen, unzulässige Zeichen ersetzen; keine Überschreib-Nachfrage im Protokoll vorgesehen (NR mit Grund senden).
7. Nach AT/CA/CN zurück in den Textmodus; empfangene Bytes bis dahin dürfen nicht im Terminal erscheinen. Kein CR/LF-Umbau, kein Charset-Mapping in diesem Modus.
8. Für Box-BCM als Empfänger immer vollständiges 3-Feld-Header (YAPP-C), da BCM dann RT antwortet; Fehlerfälle: BCM sendet bei unbekanntem Paket CN mit Text `\nUnexpected YAPP-sequence 0x.. 0x.. in ystate X.\n` [V].
9. Offene Punkte, die ohne reale Gegenstelle nicht prüfbar sind: Verhalten von (Win)GT/GP und aktuellen FBB-Versionen; BCM-Timeouts; Verhalten bei 0-Byte-Dateien.
