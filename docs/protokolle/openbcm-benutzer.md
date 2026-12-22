# OpenBCM – Referenz für die Befehlsautomatik (Benutzersicht, Terminal/AX.25)

Quelle: `github.com/oe5hpm/openBCM`, geklont (shallow) auf Commit `65b7f71` (24.01.2026, Zweig master). Zeilennummern beziehen sich auf diesen Stand. Meldungstexte stammen aus `msg/messages.dl` und `msg/messages.gb` (Dateikopf "v1.07.01"). Die Zuordnung Text zu Meldungsname habe ich aus der Reihenfolge der `MSG_TYP`-Aufzählung in `mail.h` (ab Zeile 1580) und den Zeilen der Messages-Datei erzeugt (478 Namen, 478 Texte, passt genau).

Kennzeichnung: **[Q]** = aus dem Quelltext belegt. **[A]** = aus dem Mitschnitt des Nutzers bestätigt. **[V]** = Vermutung/abgeleitet, nicht belegt.

Wichtige Einschränkung: Die Box im Mitschnitt läuft als `V1.08-5-g2f4a`. Der Quelltext hat evtl. andere Zwischenstände. Sysops können außerdem `msg/messages.*`, `init.bcm` (Prompt, Timeouts, Rechte) und die Standard-Benutzeroptionen ändern. Alle Texte unten sind Standardwerte und müssen gegen die reale Box geprüft werden. Parser also tolerant bauen (Prefix-Match, Groß/Klein, nur Struktur verwenden).

---

## 0. Grundlagen des Kommandointerpreters

- **Befehlserkennung per Präfix** [Q] `cmd.cpp:24-63` (`readcmd`), Tabelle `main.cpp:485-523`. Es zählt der erste Tabelleneintrag mit der längsten Übereinstimmung; der Eingabetext muss ein Präfix des Befehlsnamens sein und mit Leerzeichen/Zeilenende/`=` enden. Tabellenreihenfolge: `ALTER, DIR, LIST, SEND, SA, SB, SP, READ, TALK, WRITE, WALL, ERASE, FORWARD, TRANSFER, REPLY, HELP, ?, HEADER, KOPF, CHECK, CD, QUIT, ...`. Folgen:
  - `D`=DIR, `L`=LIST, `S`=SEND, `R`=READ, `E`=ERASE, `C`=CHECK, `Q`=QUIT, `H`=HELP, `K`=KOPF (nur Header, kein Löschen!), `A`=ALTER, `B`=BYE (trennt ohne Quit-Aktualisierung).
  - **`KILL` und `K` löschen nichts**: `KILL` gibt es nur als Sysop-Befehl (`sysop.cpp:168`); für Benutzer kommt `Kommando "KILL" ist nicht eingebaut.` Löschen = `E`/`ERASE`.
  - Zu kurze/mehrdeutige Eingaben verlassen sich auf Tabellenreihenfolge, daher in der Automatik besser ausgeschriebene oder bekannte Kürzel (`D`, `L`, `R`, `E`, `S`/`SP`, `Q`) verwenden.
- **Mehrere Befehle pro Zeile** mit `;` [Q] `main.cpp:1722-1733`. Gilt nicht im Textmodus beim Senden.
- Maximale Befehlszeile `CMDBUFLEN` = 130 Zeichen [Q] `mail.h:325`, `main.cpp:552`.
- Leere Eingabezeile zählt als Eingabefehler `+1`, unbekanntes Kommando `+5`; bei `> 30` trennt die Box die Verbindung [Q] `main.cpp:614-616, 1755`; der Zähler wird nach jedem gültigen Befehl auf 0 gesetzt (`main.cpp:1662`). Also keine Leerzeilen als "Keepalive" senden.
- Vor der Ausgabe fast jedes Befehls (alle außer `READ`, `QUIT/BYE/EXIT/LOGOUT` und unbekannt) wird ein `LF` ausgegeben, danach zusätzlich `u->lf` weitere Leerzeilen (Standard 0) [Q] `main.cpp:620-630`, `utils.cpp:1827`. Kurz: Jede Antwort beginnt in der Regel mit einer Leerzeile.
- **Zeilenende der Ausgabe**: intern LF; für AX.25 (TNC) wird LF in **CR** gewandelt, ein CR in der Ausgabe wird verworfen [Q] `inout.cpp:putv` (ca. Zeile 215-260: `if (c == CR) return; ... else if (t->output == io_tnc) c = CR;`). Auf AX.25 kommt also **nur CR** als Zeilenende (über Telnet/TCP dagegen CR LF). Empfehlung: CR, LF, CRLF alle als Zeilenende akzeptieren.
- Eingabe: Zeilen werden mit CR (oder LF) beendet [V, Standard-AX.25-Verhalten, `inputline_tnc` nicht im Detail gelesen]; als Sendezeichen bitte CR verwenden.

## 1. Prompt

- Der Prompt ist ein **frei konfigurierbarer Formatstring** pro Benutzer. Standard in `init.cpp:1173`: `strcpy(m.prompt, "(%b)-->");`, Benutzerwert kopiert aus `m.prompt` (`users.cpp:116`), änderbar mit `ALTER PROMPT <text>` (`alter.cpp:1005-1013`, max. `PROMPTLEN`=20 Zeichen; leerer Wert = Boxstandard). [Q]
- Erzeugung: `main.cpp:1700-1712` in `mbmainloop`: erst `leerzeile()` (u->lf Zeilenvorschübe, Standard 0), optional bei `helplevel != 0` die Zeile `Help Dir Read Erase Check REPly Send Alter Quit` (`m_mainmenu`), dann `putf("%s", expandmakro(u->prompt, s))`, dann `putflush()`. **Kein Zeilenumbruch und kein Leerzeichen am Ende**, außer der Prompt-Text selbst enthält eins. Der Prompt endet also im Standard auf `-->` und die Box wartet. [Q]
- Makros in `expandmakro`/`chartomakro` (`utils.cpp:1720-1822`):

  | Makro | Bedeutung |
  |---|---|
  | `%b` | aktuelles Verzeichnis (Board bzw. Rufzeichen des gerade gewählten Postfachs; nach Login = eigenes Rufzeichen) |
  | `%c` | Login-Rufzeichen |
  | `%h` | Hilfestufe (0-2) |
  | `%e` | Anzahl Einträge der Checkliste (`mbcheckcount`) |
  | `%o` | Anzahl Benutzer online (`listusers(0)`) |
  | `%j` | `#` bei Sysop, sonst `>` |
  | `%m` | Boxname, `%n` Name des Benutzers, `%t` Uhrzeit hh:mm:ssz, `%d` Datum, `%v` Version, `%r` Zeilenumbruch, `%a` CPU-Last, `%k`, `%f`, `%s`, `%u`, `%w` (Technik) |
  | `%%` | `%` |

- **Bedeutung der führenden `2` in `2(OE2WAO)-->`**: Das ist **nicht** der Standardprompt (`(%b)-->`). Hier hat der Sysop oder der Benutzer einen Prompt mit einem Makro vor `(%b)` gesetzt. Die Zahl kann nicht `%h` sein, weil die Hilfestufe nach dem Login-Text "Hilfestufe = ..." sichtbar wäre (im Mitschnitt fehlt der Teil, also Hilfestufe 0). Plausible Kandidaten: `%o` (Anzahl Benutzer online) oder ein eigener Zähler. **[V]** Zur Klärung: nach Login `ALTER` ohne Argument ausführen und `Prompt` ablesen (Anzeige `m_a_prompt`, `alter.cpp:623`), oder `ALTER PROMPT` mit leerem Wert setzen, um den Boxstandard zu bekommen. Für den Client heißt das: **den Prompt nicht hart parsen**. Robust ist: letzte Zeile ohne Zeilenende, die auf `-->` endet (oder nach der gelernten Form `^[^\r\n]*\(<RUFZEICHEN-oder-Board>\)-->$`). Zahl am Anfang optional zulassen und sich nach dem Login den Prompt einmal merken.
- Der Wert in Klammern ist das **aktuell gewählte Verzeichnis** `b->prompt`: Beim Login `= Rufzeichen`; er ändert sich durch `CD <board>`, aber auch implizit durch `L/D/R/E <board>` (`main.cpp:1210`, `dir.cpp:1272ff`, `read.cpp:2197`, `read.cpp:1757`: `strcpy(b->prompt, b->boardfullname)`). Daher zeigt der Prompt nach `R DB0ABC 5` oder `L ALL` das neue Board an, z. B. `(ALL)-->`. [Q]
- Sysop-Modus: ändert nur das Makro `%j` (`#` statt `>`); der Standardprompt enthält es nicht. [Q] Filesurf-Modus hat einen eigenen Prompt `FileSurf:<pfad>> ` (`filesurf.cpp:1091`); er wird nur durch den Befehl `FILESURF` erreicht, für die Automatik irrelevant.
- Die Box sendet den Prompt erneut nach jedem Befehl (`doprompt`, `main.cpp:1742`), bei `ECHO`-Option des Benutzers u. U. anders [V].

## 2. Verzeichnisse listen

### Befehle (`main.cpp:1167-1176`, `dir.cpp:1213-1400`) [Q]

| Befehl | Wirkung |
|---|---|
| `D` / `DIR [opt] [bereich] [call\|board]` | Verzeichnis, Standardoptionen `o_id`/`o_ud` (siehe unten), kennt Unterbefehle (`USERS, BOARDS, MESSAGES, AFTER, NEWS, PATH, SENT, OUTSTANDING, HOLD, HOLDUSERS, HEADERS, DESTINATIONS, UNKNOWN`) |
| `L` / `LIST [opt] [bereich] [call\|board]` | Wie DIR, aber **ohne** Unterbefehle (eindeutiger für Board-/Rufzeichennamen) und mit anderen Standardoptionen (`o_il`/`o_ul`) |
| `CHECK` | Bulletin-Checkliste (nur B-Mails, außer mit Option `-s`), für persönliche Mail ungeeignet |
| `CD <board>` | Verzeichnis wechseln |
| `D NEWS` | Neues seit dem letzten `CT`/Check-Zeitpunkt, `D AFTER <zeit>` seit Zeitpunkt |

- Ohne Verzeichnis-Argument: das gerade gewählte (`b->prompt`, nach Login = eigenes Postfach). `D oe2wao` oder `L OE2WAO` = Postfach dieses Rufzeichens. Ein Rufzeichen (`mbcallok`: max. 6 Zeichen, **ohne SSID**, `utils.cpp:1291`) wird als Benutzerpostfach gewertet, alles andere als Rubrik; Rubriknamen dürfen als Präfix abgekürzt werden (`rubrik_completition`, `utils.cpp:2079`; bei Mehrdeutigkeit `Rubrikenname zum Komplettieren zu kurz.` / `Board name too short for completition.`). Einbuchstaben-Rubriken sind nur für Sysops zugänglich (`dir.cpp:86`).
- **Bereichssyntax** (`findbereich`, `utils.cpp:1648-1716`) [Q]:
  - `N` = nur Nummer N; `N-` = ab N bis Ende; `N-M` = N bis M; `-K` = **die letzten K** Einträge (ungelöschte, bei `-v` auch gelöschte, `seek_lastentry`).
  - Die Bereichsangabe muss ein eigenes, durch Leerzeichen abgetrenntes Wort sein. `L OE2WAO 100-`, `L OE2WAO 100-130`, `L OE2WAO -30`: alle gültig. Nummern beginnen bei 1 (`0` ist nicht erlaubt).
  - Die Nummer ist die **laufende Position im Verzeichnis-Index** (`pos = ltell >> 7`, `dir.cpp:974`), also stabil, solange die Box keine Reorganisation macht; gelöschte Nachrichten behalten ihre Nummer, sind aber ohne `-v` unsichtbar. Die Nummer wird für `R`, `E` direkt verwendet.
- **Optionen** (`scanoptions`, `utils.cpp:1590-1625`): `-x` schaltet Option x ein, `-x-` aus, mehrere gebündelt wie `-gv`. Optionen stehen **vor** dem Verzeichnis (`D -g OE2WAO`). Bits `o_a..o_z` in `mail.h:357-382`. Relevante Buchstaben für Listen: a Absender, e Ziel, d Datum, y 2-stelliges Jahr, t Zeit, z Zeilen, b Bytes, i BID, l Lifetime, m "@ Zielbox", f Frombox, w Titel, k Statusmarke vorn, j Spaltenüberschrift, **g nur ungelesene** (nur Benutzerpostfach), **v auch gelöschte zeigen**, q seit letztem Logout/Quit, p Flags (Typ/Hold/Prop/Replied/Cont/Erase), s Rubriken rekursiv.
- **Standardoptionen** (`init.cpp:1207-1214`; pro Benutzer änderbar mit `ALTER IDIR/UDIR/ILIST/ULIST/IREAD/UREAD/CHECK <optionen>`, daher in der Automatik **Optionen explizit setzen**!):

  | Gruppe | Optionen |
  |---|---|
  | `o_id` (D, Rubrik) | a d e k l m w y z |
  | `o_ud` (D, Benutzerpostfach) | a d k l m t w y z |
  | `o_il` (L, Rubrik) | a b d j q t w x y |
  | `o_ul` (L, Benutzerpostfach) | a b d j q t w x y |
  | `o_ir` (R, Rubrik) | a b d e i l m p r t u w y z |
  | `o_ur` (R, Benutzerpostfach) | a b d e i l m p r t u w y z |

  (Für Benutzerpostfächer wählt `formoptions` die jeweils nächsthöhere Gruppe, `utils.cpp:1639`.) **Folge**: `D` zeigt die Statusmarke (`k`) und Zeilenzahl, `L` zeigt Bytes, **keine** Statusmarke, aber **Kopfzeile (`j`)** und filtert per `q` auf "seit letztem Logout", wenn kein Bereich angegeben ist (`dir.cpp:1290`). Wer die ganze Mailbox braucht, nimmt `D` (so wie der Nutzer im Mitschnitt) oder `L 1-` oder `L -v- -q- ...` mit Bereich.

### Aufbau einer Listenzeile (`dir_line`, `dir.cpp:288-368`) [Q], Formatstring-weise

```
%4ld            laufende Nummer, rechtsbündig 4 Stellen (mehr bei >9999)
%c<Leerzeichen> wenn Option k:  Statusmarke, sonst nur ein Leerzeichen
%-6s<Space>     o_a: Absender (Rufzeichen, linksbündig auf 6)
> %-8s<Space>   o_e: Ziel (Rubrik/Call), mit "> " davor
%s<Space>       o_d: Datum "dd.mm.yy" (mit y) bzw. "dd.mm" ohne y; Dirformat 1 = "yyyymmdd"
%-5.5s<Space>   o_t: Uhrzeit "hh:mm" (UTC, 'z' abgeschnitten)
%4u<Space>      o_z: Zeilen
%6lu<Space>     o_b: Bytes (ab 1 000 000 als "%5luk")
$%-12s<Space>   o_i: BID/MID
#%-3d<Space>    o_l: Lifetime in Tagen ("#999" = unbegrenzt)
%-6s @<Space>   o_f: Frombox (nur wenn o_m nicht gesetzt)
@%-6s<Space>    o_m: Zielbox (bis 6 Zeichen, ohne H-Route)
<Titel>         o_w: Betreff, so gekürzt, dass die Zeile ohne Nummer <= 74 Zeichen bleibt
```

- **Statusmarke** (Zeichen direkt hinter der Nummer, nur mit `k`): `)` = Benutzerpostfach, ungelesen; bei Rubriken ein Leerzeichen (mit `-r`: `)`); `R` = gelesen; `r` = beantwortet (REPLY ausgeführt, hat Vorrang vor R); `H` = Hold (Forward gesperrt); ein Löschgrund-Buchstabe (`E`, `K` usw.) bei gelöschten Nachrichten (nur mit `-v`). Priorität: `) / ' '` < `R` < `r` < `H` < Löschgrund. [Q] `dir.cpp:297-310`. Die Beispiele aus dem Mitschnitt (`1)`, `14R`, `40r`) passen dazu. [A]
- Reihenfolge der Felder entspricht dem Mitschnitt: ` 108R OE7ZYU 24.09.23 09:24   22 #999 @OE2XEL PR Box OE7XLR8 SF` = Nummer(4) `R` Leerzeichen, Absender, Datum, Zeit, Zeilen(4), `#999`, `@OE2XEL`, Titel. [A]/[Q]
- Titellänge: `line[73]=0` und `betreff[74 - strlen(line)] = 0` (`dir.cpp:351-353`): Eine D-Zeile hat inklusive Nummer höchstens ca. 78 Zeichen; der Titel wird in der Liste **abgeschnitten** (voller Titel nur über `R`/`K`). BETREFFLEN = 80.
- Zeit/Datum sind **UTC** (Suffix `z` in `datestr`), außer die Box hat eine Zeitzone konfiguriert (`datestr`, `time.cpp:243`: dann Suffix `l`; die Liste schneidet das Suffix wegen `%-5.5s` ab, sodass in der Liste nicht erkennbar ist, ob UTC oder lokal).
- Kopfzeile mit Spaltennamen nur bei Option `j` (`putdirkopf`, `dir.cpp:838-912`): DE `Nr  Von    Datum Zeit  Zeil.Bytes ... Titel`, EN `No  From   Date  Time  Lines Bytes ... Subject`. Der automatische Login-Befehl `D` hat sie nicht (Mitschnitt: keine Kopfzeile) [A].

### Verzeichnis-Kopf (`putdirkopf`, `dir.cpp:838`) [Q]

- Immer (außer Option `h`) eine Leerzeile, dann `m_directoryof`:
  - DE: `Inhaltsverzeichnis fuer %s` + für Rufzeichen ` @ <MyBBS>` (oder ` ? <MyBBS>` wenn unbestätigt) + `:`
  - EN: `Directory of %s` + dito
  - Mitschnitt: `Inhaltsverzeichnis fuer OE2WAO @ OE2XZR.#OE2.AUT.EU:` [A]
- Danach erst die Listenzeilen. Das Ende der Liste ist **nur am nächsten Prompt erkennbar** (kein Abschlusstext, keine Summenzeile).

### Leer/unbekannt (Standardtexte) [Q]

| Situation | DE | EN |
|---|---|---|
| Rubrik/Verzeichnis unbekannt (`m_noboxfound`) | `Fuer %s ist kein Verzeichnis eingerichtet.` | `Board %s is unknown.` |
| Postfach leer (`m_forcallnomessage`, `%s` = `CALL @ MyBBS`) | `Fuer %s ist keine Nachricht gespeichert.` | `No messages found for %s.` |
| Alles gelesen bei `-g` (`m_nounread`) | `Fuer %s ist keine ungelesene Nachricht gespeichert.` | `No unread messages found for %s.` |
| Suchfilter/`"text"` ohne Treffer, Bereich nichts (`m_nomessagefound`) | `Keine Nachricht gefunden.` | `No such message found.` |
| `L`/`D` ohne neue Einträge seit Logout (nur wenn Verzeichnis nicht leer; zeigt danach die letzte Zeile) (`m_lastmessage`) | `Keine Nachricht gefunden, letzte Nachricht:` | `No message found, last stored message is:` |
| `CD` unbekannt (`m_dirunknown`) | `Verzeichnis %s nicht gefunden.` | `Directory %s not found.` |
| Suchtext aktiv (`m_searchfor`) | `Suche nach "%s":` | `Searching for "%s":` |

Parser-Regel: Antwort gilt als "leer", wenn kein Listenzeilen-Muster `^\s*\d+[ )Rr...]` auftaucht und der nächste Prompt kommt.

### Neue Mails seit dem letzten Login

- `L` (ohne Bereich) filtert per `q` auf `u->lastquit` (Zeitpunkt des letzten `Q`/`B`... genauer: `QUIT/EXIT/LOGOUT` schreiben `lastquit`, ein reines Trennen nicht; `main.cpp:944-952`). Wenn ihr den eigenen Zustand verwaltet, ist das unzuverlässig.
- Zuverlässiger für "ungelesen": `D -g` (nur ungelesene des eigenen Postfachs, Anzeige `R`-markierte werden unterdrückt; `dir.cpp:775`). Das gilt nur für Benutzerpostfächer. Gelesen-Zustand wird nur durch `READ` gesetzt (siehe 3). Alternativ clientseitig vergleichen: komplette Liste `D` holen und Nummer + Statusmarke auswerten (`)` ungelesen, `R`/`r` gelesen). [Q]

## 3. Lesen

### Syntax (`mbread`, `read.cpp:2136`) [Q]

`R [optionen] [bereich] [board|call]`, auch `R <nr>` (Verzeichnis = aktuelles `b->prompt`, nach Login das eigene Postfach). Beispiele: `R 14`, `R OE2WAO 14`, `R 3-5`, `R -1` (letzte), `R` (ohne Angabe: neueste Nachricht des aktuellen Verzeichnisses). `R "text"` sucht im Index. `N`ext (`NEXT`) liest die folgende. `K <nr>` / `HEADER`/`KOPF` zeigt nur den Kopf (mit `...` am Ende, **markiert nicht als gelesen**).
- Optionen für den Ausgabeumfang: `-q` keine Ausgabe (nur "lesen und markieren"), `-g` nicht als gelesen markieren (beim eigenen Postfach), `-h` Rohheader mit allen `R:`-Zeilen und X-Flags, `-p` Pfad, `-n` bei eigenen Mails danach "Nachricht loeschen" fragen (**interaktive Rückfrage, siehe Abschnitt 6**; Standard nicht aktiv).

### Ausgabeaufbau (`mbread` + `read_file` + `putreadheader` + `putreadpath`) [Q]

Mit den Standardoptionen für Rubriken/Postfächer (`o_ir`/`o_ur`: a b d e i l m p r t u w y z):

```
<Leerzeile>                                    mbread: putv(LF) + u->lf Zeilen
OE7ZYU > OE2WAO 24.09.23 09:24z 22 Lines 1234 Bytes #999 @ OE2XEL.#OE7.AUT.EU      <- Zeile 1 (auf 79 Zeichen gekürzt)
MID : 1234_OE2XZR                              <- bei P-Mail "MID : ", bei Bulletin "BID : " (Option i)
Read: OE2WAO OE7ZYU                            <- Option r, nur wenn jemand gelesen hat (Zeile "Gelesen" der Mail), sonst fehlt die Zeile
Subj: Betreff                                  <- Option w; "Subj: " fehlt, wenn smoothheader aktiv
Path: OE2XZR<OE2XEL<OE7XLR8<OE7ZYU             <- Option p, nur wenn R:-Zeilen vorhanden; Zeilen um 64 Zeichen umbrochen "\n      "
<Leerzeile>                                    nach dem Path
Sent: 230924/0924z @:OE7XLR8.#OE7... [..]      <- Option u: Inhalt der ältesten R:-Zeile (ab Zeichen 3) auf 73 Zeichen
From: ... / To: ... / Date: ...                <- weitere Kopfzeilen der Mail, die mit from/to/de/reply-to/Date:/X-.. beginnen, unverändert
<Leerzeile>
<Text>
<LF>                                           nach dem Text immer ein weiteres LF
```

Details:
- Zeile 1 (`putreadheader`, `read.cpp:130-205`): Felder in der Reihenfolge Absender `%-6s `, Ziel `> %-8s `, Datum, [Dateiname `j`], Zeit `datestr(…,3)` = `hh:mmz` **mit** `z`, `%u Lines `, `%lu Bytes ` (ab 1 000 000 `%lu kBytes `), Lifetime `#%d ` (`#999` oder verbleibende Tage), Frombox (`f`), `@ <Zielbox mit H-Route>`. **"Lines" und "Bytes" sind fest englisch**, auch bei Sprache DL. Bei nicht gesetzter Option `c` wird die Zeile auf 79 Zeichen gekürzt.
- **BID/MID**: Zeile `BID : <bid>` bei Bulletins (`mailtype == 'B'`), `MID : <bid>` sonst (`read.cpp:196-200`). Die Zeile erscheint **nur mit Option `i`** (Standard an), bei leerem Wert nicht. Zusätzlich liefert die Liste mit `-i` das Feld `$<bid>` (12 Zeichen). Es gibt keine Zeilen "From:/To:/BID:" im Boxformat selbst; die Kopfzeilen, die ihr seht, sind erst die Originalzeilen aus der Mail (`From:`, `To:`, `Date:`, `X-Info:`, `X-BID:` ...; `BID:` am Zeilenanfang wird als Kopfzeile durchgereicht, `read.cpp:~1442`).
- **Ende des Kopfes**: Es gibt keinen festen Trenner. Kopf = alles bis zur ersten Leerzeile nach den durchgereichten Kopfzeilen; danach folgt der Text. Wenn die Mail keinen eigenen Kopfblock hat, steht direkt nach `Subj:`/`Path:` eine Leerzeile oder der Text beginnt (laut Code wird ein `\n` eingefügt, wenn das erste Textzeichen kein LF/CR ist; `read.cpp:~1503`). **Zuverlässige Erkennung**: Der erste Block nach der Leerzeile, die der Zeile 1/BID/Subj/Path-Gruppe folgt, ist Text. Alternativ `K <nr>` für den Kopf verwenden und das `...` als Ende nutzen.
- **Ende der Nachricht**: Der Text wird 1:1 ausgegeben, danach ein `LF`, dann (eventuell `u->lf` Leerzeilen) und der **Prompt**. Bei Mehrfach-Lesen (`R 3-5`) steht zwischen den Mails eine Trennzeile aus **79 Minuszeichen** (`SEPLINE`, `mail.h:299`, `read.cpp:2255`); das Ende der Antwort ist der Prompt. Ein Textende-Marker wie `***END` wird beim Lesen **nicht** ausgegeben [Q].
- **Gelesen-Markierung**: `READ` ohne `-g` markiert die Mail als gelesen: trägt das Login-Rufzeichen in die "Gelesen"-Zeile der Mail ein und setzt in der Verzeichnisliste die Marke von ` ` auf `R` (Postfach des Benutzers) (`markread`, `read.cpp:857-925`, Aufruf `read.cpp:2273`). `HEADER`/`KOPF` markiert **nicht**. Außerdem zählt `u->mailread++`. Ist die Mail eine P-Mail an den Leser und endet mit `/ack`, erzeugt die Box automatisch eine Lesebestätigung an den Absender (`read.cpp:~1537`). Gelöschte Mails: `Nachricht ist geloescht.` / `Message is erased.` (`m_messageiserased`); nicht vorhanden: `Keine Nachricht gefunden.` / `No such message found.` (`m_nomessagefound`).
- Fremde Postfächer: nur eigene Mails oder (bei `readlock`) bereits gelesene dürfen gelesen werden; sonst wird die Mail still übersprungen und am Ende `Keine Nachricht gefunden.` ausgegeben (`read.cpp:2218-2230`).
- Binäre Inhalte (`#BIN#`, AutoBIN, Didadit, YAPP, 7plus): AutoBIN-Mails senden nach dem Text einen Binärblock (`sendbin`, `read.cpp:1199`), wenn `binmode` des Benutzers es erlaubt. 7plus-Mails sind Text mit Marker-Zeilen (` go_7+. 001/003 ...`). Für Textlesen: nur den Text lesen, `-q`/`-x` nutzen (Option `x` unterdrückt BIN-Teil bei Import; Benutzeroption `ALTER BINMODE`).

## 4. Löschen

- Befehl: `E`/`ERASE [bereich] [board|call]` (`mbchange`, `read.cpp:1671`, Aufruf `main.cpp:1050`) [Q]. **Es gibt keinen Benutzerbefehl `K`/`KILL`** (siehe 0).
- Syntax: `E 14`, `E 14-16`, `E OE2WAO 14`, `E -1`. Ohne Nummer: wenn vorher eine Mail gelesen wurde (`b->replynum`), wird **diese zuletzt gelesene** gelöscht (`read.cpp:1710-1717`); sonst Fehler `m_givenumber`. **Vorsicht**: `E` ohne Nummer nie senden.
- Berechtigung (`owner()`, `read.cpp:115`): Absender oder Empfänger der Mail oder Sysop. Sonst `Zugriff verweigert.` / `Permission denied.`.
- Texte [Q] (`m_messagewillbe` etc.):

  | Fall | DE | EN |
  |---|---|---|
  | genau eine Mail | `Nachricht wird geloescht.` | `Message will be erased.` |
  | mehrere | `%d Nachrichten werden geloescht.` | `%d messages will be erased.` |
  | keine Nummer/Bereich | `Bitte Befehl mit Nachricht-Nummer oder Bereich neu eingeben.` | `Please reenter command with message number or range.` |
  | Nummer existiert nicht, bereits gelöscht, kein Treffer | `Keine Nachricht gefunden.` | `No such message found.` |
  | fremde Mail | `Zugriff verweigert.` | `Permission denied.` |
  | Passwort nötig (siehe 8) | `Befehl nicht verfuegbar ohne Passwort.` | `Command not available without password.` |

- "Wird gelöscht": die Mail wird zunächst nur **als gelöscht markiert** (`markerased('E')`), sie verschwindet aus `D`/`L` (ohne `-v`) und wird später beim Purge physisch entfernt; die Nummern der übrigen ändern sich dadurch nicht (bis zur Reorganisation). Bei persönlicher Mail an ein anderes Postfach wird die Löschung u. U. über Forward weitergeleitet; das ist boxseitig. [Q/V]
- `UNERASE <nr>` macht rückgängig (`sichtbar gemacht` / `unerased`); `UNREAD <nr>` setzt Gelesen-Marke zurück.

## 5. Senden

### Befehl und Dialog (`mbsend`, `send.cpp:2813`; `mbsend_parse`, `send.cpp:166`) [Q]

- Syntax (Hilfetext): DE `Syntax: SEND <Call|Rubrik> <@ Box> <Betreff>`, EN `Syntax: SEND <call|board> <@address> [#<LT>] <subject>`. Varianten: `S` (Typ automatisch: Call = Personal, sonst Bulletin), `SP` (Personal), `SB` (Bulletin), `SA` (Ack, nur Sysop/Forward). Ohne Argument (`S`) gibt die Box nur die Syntaxzeile aus (kein Dialog).
- Zeilenaufbau: `SP OE7ZYU @ OE7XLR8 Titel des Briefs`. `@ <Box>` ist optional, wenn die Box das Ziel kennt (MyBBS-Eintrag); Leerzeichen nach `@` ist optional. Zusätze: `#<tage>` Lifetime, `$<bid>` eigene BID, `< <call>` Absender (nur Sysop). Der **Betreff beginnt am ersten Wort, das keiner dieser Klassen entspricht**. **Der Betreff darf deshalb nicht mit `<`, `@`, `$`, `#<Ziffer>` oder `|` beginnen** (`|` würde als Flag-Block verschluckt, `send.cpp:285`). Betreff max. 80 Zeichen (`BETREFFLEN`).
- Ist der Betreff in der Befehlszeile leer, fragt die Box: DE `Titel >` / EN `Subject >` (`m_title`) und wiederholt, bis mindestens 2 Zeichen eingegeben sind; Eingabe von Ctrl-Z oder Ctrl-X bricht ab. Die Automatik sollte den Betreff immer gleich mit dem Befehl senden.
- Optional fragt die Box nach der Lifetime, wenn `ltquery` aktiv ist (`Lifetime (1-999) #`, `send.cpp:2894`): bei Bulletins (`ltquery=1`) oder allen Mails (`ltquery=2`), nur wenn kein `#` im Befehl stand. Mit `#<tage>` im Befehl kann man die Rückfrage vermeiden; als Reaktion auf den Text `Lifetime (1-999) #` ggf. `0`/Zahl senden.
- Vor der Texteingabe können Zeilen zur Adressprüfung erscheinen (`m_address` + `m_isknown`): `<Adresse> ist bekannt, Weiterleitung an <Route>` / `is known, forward to <Route>`; oder Warnungen: `Warnung: Forward-Adresse ist nicht bekannt, keine Weiterleitung.` / `Warning: Forward address unknown, no forwarding of this message.` (`m_forwardunknown`), `Nachricht wird nicht weitergeleitet.` / `Message will not be forwarded.` (`m_messagenotforward`).
- **Aufforderung zur Texteingabe** (`m_textinput` + `[@ <box> ]` + `m_textsend`, `send.cpp:2920-2927`), DE:
  `Nachricht fuer OE7ZYU @ OE7XLR8 (Name) senden,` + Zeilenumbruch + `Beenden mit NNNN oder /EX oder CTRL-Z, Abbruch mit /AB oder CTRL-X:`
  EN: `Enter text for OE7ZYU @ OE7XLR8 (Name) ` + Zeilenumbruch + `Ending with NNNN or /EX or CTRL-Z, abort with /AB or CTRL-X:`
  (Der Teil `(Name) ` erscheint nur, wenn der Empfänger im Benutzerverzeichnis mit Name bekannt ist, `get_name`, `alter.cpp:347`.) Der Anfang ist die Rubrik bzw. das Rufzeichen in Großbuchstaben. Hier beginnt der Texteingabemodus; die Automatik sendet danach die Zeilen und die Endmarke.
- **Textende** (`writetext`, `send.cpp:823ff`) [Q]: beendet wird bei
  - einer Zeile **`/EX`** (nur am Zeilenanfang, ohne Beachtung von Groß/Klein), **oder**
  - einer Zeile, die auf **`NNNN`** bzw. `nnnn` endet (auch mitten in einer Textzeile am Zeilenende!), **oder**
  - einer Zeile, die auf **`***END`** endet (Groß/Klein egal), **oder**
  - **Ctrl-Z** (0x1A) irgendwo in der Zeile.
  Abbruch ohne Speichern: **`/AB`** als eigene Zeile oder **Ctrl-X** (0x18); Folge `Keine Nachricht abgespeichert.` / `No message stored.` (`m_nomessagestored`).
  Konsequenz: **Eine Textzeile darf nicht auf `NNNN`/`***END` enden und keine Zeile darf genau `/EX`/`/AB` sein**; sonst endet/bricht die Mail unbeabsichtigt. Die Endmarke `/EX` + CR ist am sichersten. Empfehlung: Text vor dem Senden prüfen und solche Zeilen mit einem Leerzeichen am Ende/Anfang entschärfen. Zusätzlich: Zeilen, die mit `//e` beginnen (Groß/Klein egal), werden vom Server auf `\e` umgeschrieben (`send.cpp:~1100`); Zeilen mit `#BIN#`/`#DIDADIT#` am Anfang lösen einen Binär-Import aus, ohne gültigen Header wird ein Leerzeichen davor eingefügt (` #BIN#...`). Bei `/ack` als Zeile in P-Mail wird eine Lesebestätigung angefordert.
- Ob der Text 8-Bit sein darf: der Server filtert für AX.25 **keine** Zeichen und konvertiert nicht; `b->charset` wird nur für FTP/HTTP/NNTP/POP3/SMTP gesetzt (`ftp.cpp:183`, `http.cpp:704`, `nntp.cpp:580`, `pop3.cpp:418`, `smtp.cpp:362`). Die Mail wird also **byteweise** gespeichert und beim Lesen byteweise ausgegeben. [Q: kein Filter im Pfad `getline`/`writetext`; V: Verhalten der unteren Schicht (AX.25-/TNC-Schicht) nicht geprüft.] Die Codierung ist Sache der Gegenstelle (in der Packet-Radio-Praxis meist ISO-8859-1 oder CP437/CP850 - eine feste Vorgabe gibt es nicht). Die Systemtexte der Box sind nur ASCII (`fuer`, `loeschen`, ...).
- Zeilenlänge im Text: `getline(b->line, BUFLEN, 0)` mit `BUFLEN=500` (Linux/FLAT, `mail.h:317`), also Zeilen bis ca. 499 Zeichen; längere werden in Stücke geteilt. Empfohlen: bei 79/80 Zeichen umbrechen. Beim Weiterleiten wird oft ohnehin an 80 Zeichen angepasst [V].
- **Bestätigung nach dem Speichern** (`savemail`, `send.cpp:2650-2662`) [Q], Formatstring `m_linesfor`:
  - DE: `%d Zeilen fuer %s` + optional ` @ %s` (Zielbox) + ` (%lu) ` + `gespeichert.`
  - EN: `%d lines stored for %s` + optional ` @ %s` + ` (%lu) ` + (Zeilenumbruch)
  - Beispiel DE: `12 Zeilen fuer OE7ZYU @ OE7XLR8 (4711) gespeichert.`
  - Das `%s` ist `boardfullname` (Rufzeichen oder Rubrik), die Zahl in Klammern ist die **laufende Nummer der neuen Mail im Verzeichnis des Ziels** (`appenddirlist` gibt `filelength/128` zurück, `reorg.cpp:494`), also **nicht** die BID und nicht die Nummer in eurem Postfach. Bei Binärmails steht davor `<n> Bytes, `. Es wird **keine BID** angezeigt (sichtbar nur via `D -i`/`L -i` im Verzeichnis des Ziels bzw. in der eigenen Sent-Liste (`D SENT`) oder in `R` bei `MID :`/`BID :`). Die Zeilenzahl kann um 1 größer sein als gesendet (Zähler wird nach Endmarke korrigiert).
  - Bei `ltquery` oder in manchen Boxen kann die Bestätigung mit einer zusätzlichen Leerzeile kommen; danach folgt der Prompt.
- **Fehler** beim Senden (`wantmail`, `send.cpp:2149ff`, Ausgabe über `putrej`/`putno`/`putlater`, `send.cpp:1278-1356`) [Q]: Format `REJ - <GRUND>` (Grund in **Großbuchstaben**, immer englisch), `LATER - <GRUND>` oder `No, <grund>` (kleingeschrieben). Wichtige Gründe:
  - `REJ - USER UNKNOWN`: Empfänger-Rufzeichen unbekannt und keine `@ Box` angegeben (`send.cpp:2275-2285`). **Wichtigster Fehler bei Personal-Mails.**
  - `REJ - ONLY FROM LOGIN CALL` (Absender abweichend), `REJ - NO SENDER`, `REJ - DESTINATION MISSING`, `REJ - INVALID ADDRESS`, `REJ - BULLETIN TO USER` (SB an Rufzeichen), `REJ - INVALID SOURCE CALL`, `REJ - NOT WANTED` (Sysop-Regeln, `reject.bcm`), `REJ - NTS NOT SUPPORTED`, `REJ - SA NOT ALLOWED`, `REJ - ONLY LOCAL MESSAGES` (kein Passwort, Ziel nicht lokal), `REJ - ONLY MESSAGE TO SYSOP WITHOUT PW`, `REJ - GUEST`, `REJ - BOARD NOT WANTED`, `REJ - INVALID BOARD NAME`.
  - `LATER - USER QUOTA EXCEEDED`, `LATER - DISK IS FULL`, `LATER - MAILS ARE BEING PURGED`.
  - `No, BID already received` (nur wenn eigene `$BID` doppelt).
  - Ziel-Rubrik nicht möglich: `Zielrubrik %s ist nicht moeglich.` / `Board %s is not possible` (`m_boardnotpossible`).
  - Senden gerade gesperrt: `Senden im Moment nicht moeglich, Checkliste wird gerade reorganisiert.` / `SEND not possible, file system is being processed.`
  - Passwort nötig (siehe 8): `Befehl nicht verfuegbar ohne Passwort.`
  - Nach einer Ablehnung wird **kein** Text abgefragt; die Box kehrt sofort zum Prompt zurück. [Q: `mbsend` kehrt vor Texteingabe zurück.] Erkennung: nach dem Befehl entweder die Zeile `Nachricht fuer ... :`/`Enter text for ...` (dann Text senden) oder `REJ - ...`/`LATER - ...`/`No, ...`/Syntaxzeile/Prompt (dann Fehler).

## 6. Seitenweises Ausgeben (Pausen) und blockierende Rückfragen

**Seitenumbruch**: `putv` (`inout.cpp:~222-246`) zählt Zeilen; wenn `u->zeilen != 0` und `linecount >= zeilen`, gibt die Box **`+?>`** aus und wartet auf eine Eingabezeile (`getline(line, 3)`), außer die Ausgabe ist als "fortlaufend" markiert (Option `c`, `b->continous`). [Q]
- Standardwert `m.zeilen = 0` (`init.cpp:1175`), also **aus**, aber pro Benutzer änderbar und beim Login wird `Hilfestufe = %u, Zeilen = %u,` angezeigt, wenn Hilfestufe > 0. Im Mitschnitt fehlt der Text, also Hilfestufe 0; Zeilen vermutlich 0 (nicht sicher).
- Abschalten: `ALTER LINES 0` (`A L 0`, `alter.cpp:1243`): Antwort DE `Zeilenumbruch abgeschaltet.` / EN `Pagebrake off`. Zulässig sind 0 (aus) oder 4..100: Antworten `Zeilenumbruch: %u Zeilen abgespeichert.` / `Pagebrake set to %u lines.`; sonst `Nur Werte 0 (aus) oder 4..100 moeglich.` / `Reenter value within 0 (=off) or 4..100.`
- Reaktion auf `+?>`: leere Zeile oder Leerzeichen = weiter, `C` = ohne weitere Pause, `Q`/`B` = Abbruch und Trennen, alles andere = Ausgabe abbrechen. [Q]
- Der Parser sollte das Muster `+?>` am Zeilenende erkennen und mit `C`+CR oder `\r` antworten (Fallback).
- **Wichtig**: Trifft **während der Ausgabe** ein CR vom Client ein, bricht die Box die laufende Ausgabe ab (`putv`: `else if ((getvalid() == CR) && (! b->abbruch)) b->abbruch++;`, `inout.cpp:~233`; Abbruch wird u. a. in Listen/`READ` über `testabbruch()` ausgewertet). Der Client darf **nicht** zwischen Befehl und Prompt zusätzlich CR senden (z. B. Keepalive oder "doppeltes" Enter), sonst wird die Liste unvollständig. Ein Befehl nach dem anderen, erst nach dem nächsten Prompt senden.

Weitere Stellen, an denen die Box eine Antwort erwartet (alle [Q]):
- `Password: ` / `Passwort`-Abfrage beim Login (siehe 8).
- Erster Login/unvollständiges Profil (`asklogin`, `login.cpp:568`, nur wenn `m.asklogin` aktiv und Name oder MyBBS fehlt): `Name     : `, `QTH      : `, `ZIP-Code : `, `HomeBBS  : ` (jeweils Schleife, bis nicht leer; HomeBBS-Eingabe wird über `ALTER MYBBS` geprüft). Dazu ggf. eine Zusatzfrage `Yes/No:` (Userquota abschalten, wenn `userquota` und Hilfestufe 2).
- Abwesenheitsmodus aktiv: nach dem Login Frage `m_disableaway` (Ja/Nein, `login.cpp:~930`).
- `READ -n` (Option `n`): `Nachricht loeschen` + ja/nein-Frage (`janein`, `read.cpp:2282`); Standardoptionen enthalten `n` nicht.
- Lifetime-Frage beim Senden (`Lifetime (1-999) #`), Betreff-Frage (`Titel >` / `Subject >`).
- Sysop-Löschung fremder Mails: `Do you really want to erase this message globally` (nur Sysop).
- Das Verbinden (CTEXT, `cnew`-Text, `aktuell`-Text) kann beliebig lang sein und enthält Boxtext. `m_actual`/`m_noactual` stehen nach dem Hallo-Block, wenn der Aktuell-Text neuer als der letzte Login ist (`putaktuell`, `login.cpp:543`).

## 7. Sprache

- Die Sprache ist **pro Benutzer** (`u->sprache`) und wird bei Neuanlage **aus dem Rufzeichenpräfix** bestimmt (`msg_landsuch`, `msg.cpp:366`, Tabelle `speech.bcm`; Standard: `OE`, `DL`, `DB`, `HB`... = `DL` Deutsch; `G`, `K`, `W`, `VE`, `VK`... = `GB`). OE2WAO bekommt daher Deutsch (`DL`). [Q]
- **Umschalten**: `ALTER SPEECH <kennung>` bzw. kurz `A SP GB` (`alter.cpp:1380`; ohne gültige Kennung wird `Moegliche einstellbare Sprachen:` / `Possible language choices:` und die Liste `%3s: %s (%s )` ausgegeben). Kennungen u. a. `GB` (Englisch), `DL` (Deutsch), `FF`, `I`, `NL`, `PL`... je nachdem, welche `msg/messages.*` die Box hat. Auch ohne Passwort erlaubt (nicht in den Sperrlisten, `alter.cpp:875-960`). Bestätigung:
  - DE: `Deutsche Sprache (%s) eingestellt.`
  - EN: `English language (GB) selected.`
  Die Einstellung wird dauerhaft im Benutzereintrag gespeichert und wirkt sofort (`b->msg_loadnum = 0`). Empfehlung: **nach dem Login einmal `A SP GB` senden** und bei Bestätigung die englischen Texte erwarten (und beide Sprachen parsen, falls es scheitert). Beim Beenden ggf. zurückstellen, falls der Nutzer sonst deutsche Texte erwartet (`A SP DL`) - persistente Änderung des Benutzerprofils!
- Der Login-Block (`OpenBCM V1.08-5-g2f4a (Linux)`, `Hallo ..., letzter Login ...`) besteht aus `LOGINSIGN` (nicht übersetzt), `m_servus` (`Hallo %s, ` / `Hello %s, `), optional `m_helplines`, `m_lastlogin` (`letzter Login %s` / `last login %s`), oder `m_firstlogin` (`erster Login.` / `first login.`). Datumsformat dort `dd.mm.yyyy hh:mm:ssz` (`datestr(…,12)`). [Q, passt zum Mitschnitt]
- Nicht übersetzt (immer englisch): `Lines`/`Bytes` im READ-Kopf, `Subj:`, `Path:`, `Sent:`, `Read:`, `MID :`/`BID :`, `REJ - ...`, `LATER - ...`, `No, ...`, `+?>`, `Password: `, Challenge `<BOX>> n n n n n`. Übersetzte Texte (Beispiele oben): Verzeichniskopf, Leer-/Fehlertexte, Löschbestätigungen, `Titel >`, Texteingabe-Aufforderung, Speicherbestätigung.
- Hinweis: Beim Wechsel ändert sich teilweise auch die Spaltenüberschrift (`j`-Option) und Datums-/Zeitformat nicht.

### Zentrale Texte DE / EN zum Kopieren (aus `msg/messages.dl`/`.gb`)

| Name | DE | EN |
|---|---|---|
| `m_directoryof` | `\nInhaltsverzeichnis fuer %s` | `\nDirectory of %s` |
| `m_noboxfound` | `Fuer %s ist kein Verzeichnis eingerichtet.\n` | `Board %s is unknown.\n` |
| `m_forcallnomessage` | `Fuer %s ist keine Nachricht gespeichert.\n` | `No messages found for %s.\n` |
| `m_nounread` | `Fuer %s ist keine ungelesene Nachricht gespeichert.\n` | `No unread messages found for %s.\n` |
| `m_nomessagefound` | `Keine Nachricht gefunden.\n` | `No such message found.\n` |
| `m_messageiserased` | `Nachricht ist geloescht.\n` | `Message is erased.\n` |
| `m_messagewillbe`/`m_erased` | `Nachricht wird geloescht.\n` | `Message will be erased.\n` |
| `m_messageswillbe` | `%d Nachrichten werden geloescht.\n` | `%d messages will be erased.\n` |
| `m_title` | `Titel >` | `Subject >` |
| `m_textinput`+`m_textsend` | `Nachricht fuer %s ` + `%ssenden,\nBeenden mit NNNN oder /EX oder CTRL-Z, Abbruch mit /AB oder CTRL-X:\n` | `Enter text for %s ` + `%s\nEnding with NNNN or /EX or CTRL-Z, abort with /AB or CTRL-X:\n` |
| `m_linesfor`+`m_stored` | `%d Zeilen fuer %s` ... ` (%lu) gespeichert.\n` | `%d lines stored for %s` ... ` (%lu) \n` |
| `m_nomessagestored` | `Keine Nachricht abgespeichert.\n` | `No message stored.\n` |
| `m_no_pw` | `Befehl nicht verfuegbar ohne Passwort.\n` | `Command not available without password.\n` |
| `m_cmdinvalid` | `Kommando "%s" ist nicht eingebaut.\n` | `Invalid command: %s\n` |
| `m_syntaxsend` | `Syntax: SEND <Call\|Rubrik> <@ Box> <Betreff>\n` | `Syntax: SEND <call\|board> <@address> [#<LT>] <subject>\n` |
| `m_permissiondenied` | `Zugriff verweigert.\n` | `Permission denied.\n` |
| `m_givenumber` | `Bitte Befehl mit Nachricht-Nummer oder Bereich neu eingeben.\n` | `Please reenter command with message number or range.\n` |
| `m_noreplypossible` | `Kein READ-Kommando vorausgegangen, REPLY nicht moeglich.\n` | `Issue a READ-command before REPLY.\n` |
| `m_lastmessage` | `Keine Nachricht gefunden, letzte Nachricht:\n` | `No message found, last stored message is:\n` |
| `m_languageok` | `Deutsche Sprache (%s) eingestellt.\n` | `English language (%s) selected.\n` |
| `m_nolines`/`m_linesset` | `Zeilenumbruch abgeschaltet.\n` / `Zeilenumbruch: %u Zeilen abgespeichert.\n` | `Pagebrake off\n` / `Pagebrake set to %u lines.\n` |
| `m_servus` | `Hallo %s, ` | `Hello %s, ` |
| `m_lastlogin` | `letzter Login %s` | `last login %s` |

## 8. Weiteres für die Automatik

### Login und Passwort-Challenge [Q] `pw.cpp:115-132`, `login.cpp:647-835`
- Ablauf nach AX.25-Connect: (bei Passwortnutzern) Challenge-Zeile, danach `\n` + `LOGINSIGN` (`OpenBCM V<ver> (<System>)`), Text `ctext`, ggf. `cnew`, `aktuell`, Hallo-Zeile, MyBBS-Hinweis, Leerzeile, dann **automatisch der Login-Befehl** des Benutzers (`u->firstcmd`, Standard `D`, mehrere mit Komma getrennt, änderbar mit `ALTER COMMAND <cmd>`), dann der Prompt. Der Login-Befehl läuft also **vor** dem ersten Prompt. Für die Automatik: `ALTER COMMAND` kann auf etwas Harmloses/Leeres gesetzt werden (Wirkung auch auf spätere Sessions des Nutzers! nur mit Zustimmung); sonst die `D`-Ausgabe einfach auslesen oder ignorieren.
- **Challenge**: `putf("%s> %s\n", m.boxname, request)` mit `request` = 5 mal `" %d"` (je ein führendes Leerzeichen) → Zeile `OE2XZR>  25 17 29 7 28` (zwei Leerzeichen nach `>`). Die Zahlen sind 1-basierte Positionen im Passwortstring (zufällig, bei Passwortlänge >= 5 ohne Wiederholung, `genPWstring`, `pw.cpp:39-62`). Erwartete Antwort: **die fünf Zeichen des Passworts an diesen Positionen, direkt hintereinander, ohne Trennzeichen** (z. B. Positionen 25 17 29 7 28 → Zeichen 25,17,29,7,28 aneinandergereiht). Die Prüfung ist `strstr(Antwort, result)`: die Antwort darf Vor-/Nachtext enthalten, **muss aber die 5 Zeichen als zusammenhängende, groß/kleingenaue Folge** enthalten (bis zu 20 Folgen sind erlaubt: "accept up to 20 result sequences"). Zeile mit CR beenden. Bei Fehler: `userpw failure`-Log und **sofortiges Trennen** (kein zweiter Versuch). Bei Passwortgesamtlänge < 5 sind Positionen zulässigerweise doppelt.
- Zusätzlich gibt es Passworttypen MD2/MD5 (`ALTER LOGINPWTYPE`); dann sieht die Challenge anders aus (`getMDpw`, nicht ausgewertet) [V].
- Ob die Challenge **vor** `Password:` kommt, hängt von `pwline` ab (`ALTER PWLINE`): dann zuerst `Password: ` (Zeile eingeben, wird ignoriert), danach die Challenge. [Q]
- **Wirkung des Passwortstatus**: Ist `userpw >= 2` und der Benutzer **kein** gültiges Passwort hat (`!b->pwok`), sind u. a. `SEND/SP/SB/SA`, `REPLY`, `ERASE`, `UNERASE`, `TRANSFER` gesperrt: `Befehl nicht verfuegbar ohne Passwort.` / `Command not available without password.` (`main.cpp:848-877`; Hinweistext beim Login `pwonly`). Mit Passwort (`userpw=3`, DP-Stil) wird erst per Befehl **`PW`** authentifiziert: Box schickt die Challenge (`OE2XZR>  n n n n n`), Antwort wie oben (`main.cpp:1445-1470`). Einstellungen wie `ALTER MYBBS`/`PW` verlangen ebenfalls PW (`Option nicht verfuegbar ohne Passwort.` / `Option not available without password.`). Gäste (`guestcall`) dürfen nur an den Sysop schreiben.
- Anmerkung zu `-->`: Beim Passwort-Login erscheint die Challenge **vor** dem Loginblock; der Mitschnitt zeigt sie vor der Begrüßung. [A]

### Zeitlimits [Q/V]
- Benutzer-Timeout `usrtimeout` (Minuten, Sysop-Parameter in `init.bcm`; **Standard 0 = keiner** außer in BCMNET-Builds mit Minimum 60, `init.cpp:1053-1058, 769-775`). Bei Inaktivität: Warnung `*** Timeout warning!` nach 5/6 der Zeit (nur wenn `timeoutwarning` aktiv, `task.cpp:1228-1233`), dann `*** TIMEOUT` und Trennung (`task.cpp:1241-1247`). Der Timer wird nach jedem Befehl und beim Mailtext-Empfang zurückgesetzt. Die tatsächlichen Werte der konkreten Box sind unbekannt (`init.bcm` des Sysops). AX.25-Layer-2-Timeouts (T1/T3) sind unabhängig und hier nicht untersucht.
- Nach 30 Eingabefehler-Punkten trennt die Box (siehe 0).
- Während der Texteingabe wird `m.usrtimeout` pro Zeile erneuert (`send.cpp:~1130`).

### Zeilenlängen, Zeichensatz
- Befehlszeile max. 130 Zeichen; Eingabezeile im Textmodus bis ca. 499; Ausgabe wird vom Server nicht umbrochen, die TNC/L2-Schicht teilt nach `paclen` (`u->paclen`, `ALTER PACLEN`, sonst `m.paclen`, `login.cpp:~670`). Vor allem sollte der Client Zeilen **zeilenweise** erst nach CR auswerten, nicht pro AX.25-Paket.
- Zeichensatz: Systemtexte reines ASCII (Umlaute als `ae/oe/ue/ss`); Mailinhalte und Titel unverändert in dem Byte-Zeichensatz, in dem sie gespeichert wurden (meist ISO-8859-1, teils CP437/CP850, evtl. UTF-8). Der Client sollte Bytes tolerant dekodieren (z. B. UTF-8 versuchen, Fallback Latin-1/CP437) und beim Senden dieselbe Codierung wie die Zielgruppe nutzen; 8-Bit wird durchgereicht, aber 7-Bit-ASCII ist am sichersten [V].
- Keine Kompression/Verschlüsselung im Text-Modus. Binär: AutoBIN-Angebote im Text (`#BIN#...`) nicht versehentlich senden.

### Sonstiges
- `QUIT`/`Q` schreibt Quit-Zeit und trennt; Text vor dem Trennen kommt aus der Sysop-Datei `qtext` (im Mitschnitt `73!`) [Q: `login.cpp:~965`, Inhalt Sysop-abhängig]. `BYE`/`B` trennt ohne die Quit-Markierung (`u->lastquit` nicht gesetzt).
- `CT` setzt "Check-Zeitpunkt" (`Last D N (CHECK) is set to: ...`), `QT` setzt den Quit-Zeitpunkt (`Last QUIT is set to current time: ...`); beides nützlich, wenn der Client ein Cursor-Konzept für "neu" braucht. [Q] `main.cpp:963-993`
- `CMDLIST` gibt die vollständige Befehlstabelle des Servers aus (`(nn) NAME`); damit lässt sich zur Laufzeit prüfen, welche Befehle diese Box hat (z. B. `LDDVERSION`, `FTS`).
- Ein Zugriff auf fremde Postfächer ist beschränkt (Readlock, `ALTER READLOCK`); persönliche Mails anderer Benutzer sind nur für Absender/Empfänger/Sysop les- und löschbar.
- `INFO`/`I` gibt den Info-Text der Box aus (Datei), nicht strukturiert.
- Empfohlene **minimale Session**: Login (ggf. Challenge) → warten auf Prompt-Regex → `A SP GB` (Sprache; optional) → `A LI 0` (heißt `ALTER LINES 0`; `LI` ist eindeutig, `L` allein wäre `LINES`... Vorsicht: `ALTER`-Unterbefehle werden ebenfalls per Präfix erkannt, `alter.cpp:~800`: Reihenfolge `COMMAND, SPEECH, FORWARD, HELPLEVEL, LINES, DEFAULT, ...`) → Optionen explizit mit Befehl mitgeben (`D -g`/`L ...`) statt Profil zu ändern → pro Befehl auf Prompt warten.
- **Sicherheit der Automatik**: `E` nur mit expliziter Nummer; Sendetext vor dem Absenden auf Zeilen `/EX`, `/AB`, Endungen `NNNN`/`***END`, Ctrl-Z/Ctrl-X sowie Zeilenanfänge `//e`, `#BIN#`, `#DIDADIT#` prüfen; Subject nicht mit `<@$|#<Ziffer>` beginnen lassen.

---

## Nicht verifiziert / offene Punkte

1. Genauer Ablauf von `inputline_tnc` (Zeilenende, Echo) - nur [V].
2. Bedeutung der führenden `2` im Prompt der konkreten Box - nur Vermutung (`%o` o. ä.).
3. Konfigurationsabhängige Texte der konkreten Box: `ctext`, `cnew`, `aktuell`, `qtext`, `messages.*` (die Box könnte angepasste Meldungstexte haben), `speech.bcm`, `init.bcm` (`userpw`, `usrtimeout`, `ltquery`, `smoothheader`, `asklogin`, `defzeilen`).
4. Standardoptionen können pro Benutzer abweichen (`ALTER IDIR` etc.): in der Automatik Optionen mitsenden und die Ausgabe tolerant parsen (Marke optional, Spalten per Regex).
5. Reale Ausgabe von `READ` wurde nicht mitgeschnitten; das Beispiel im Abschnitt 3 ist aus dem Code **rekonstruiert**, nicht gemessen.
6. Das Verhalten bei MD2/MD5-Login-Passwort (`getMDpw`) nicht gelesen.

---

## Nachtrag: Mitschnitt 05.12.2026 an OE2XZR-8 (OpenBCM V1.13-39-g3c61) [A]

Weg: AX.25 zu XNet OE2XZR, dort `m` → `*** connected to OE2XZR-8`, Zahlenabfrage `OE2XZR>  12 11 19 10 13`, Antwort, dann Login-Block (`OpenBCM V1.13-39-g3c61 (Linux)`, `Wichtige Befehle: …`, `Hallo Mike, letzter Login …`, automatisches `D` mit den letzten Einträgen), dann Prompt.

- **Prompt:** `1(OE2WAO)-->` bzw. `2(OE2WAO)-->`; die Zahl vorn wechselt innerhalb einer Sitzung (1 → 2), also nicht parsen. In der Klammer steht das gewählte Verzeichnis, nach `d oevsv` z. B. `1(VEREINE/OEVSV)-->` – damit ist der volle Rubrikname ablesbar. Regel: Prompt = Pufferende ohne Zeilenende, das auf `(<Verzeichnis>)-->` endet.
- **`d` (eigenes Fach):** Kopf `Inhaltsverzeichnis fuer OE2WAO @ OE2XZR.#OE2.AUT.EU:`, Zeilen ` 125) OE2WAO 05.12.26 00:17    3 #999 @OE2XZR Test 4` (Marke `)` ungelesen, `R` gelesen, `r` beantwortet). `d -10`, `d -5` = die letzten 10 bzw. 5.
- **`d <rubrik>`:** Kopf `Inhaltsverzeichnis fuer VEREINE/OEVSV:`, danach **eine Beschreibungszeile der Rubrik** (`Oesterreichischer Versuchssenderverband (OEVSV)`), dann Zeilen `   1  OE2WAO > OEVSV    12.08.14   61 #999 @OE     Digitaltagung Geiersberg 20` (Nummer, Leerzeichen statt Marke, Absender, `> Ziel`, Datum **ohne Uhrzeit**, Zeilen, Lebensdauer, `@Zielbox`, Titel gekürzt).
- **`l -40`:** Spaltenkopf `  Nr Von    Datum    Zeit   Bytes  Titel`, Zeilen `  85 OE2WPX 13.09.20 08:10     43  Re: Urlaub` (Bytes statt Zeilen, keine Marke).
- **`d b`:** Liste der Rubriken (`AKTUELL  / NMISC TERMINE`, Fortsetzungszeilen `         / WLAN`).
- **`r 117`:** Leerzeile, `OE5ZYX > OE2WAO   29.11.26 16:38z 2 Lines 44 Bytes #999 (0) @ OE2XZR.#OE2.AUT.E`, `MID : TB[OE2XZR01Z`, `Read: OE2WAO`, `Subj: Testnachricht`, `Path: OE2XZR`, `Sent: 261129/1638z @:OE2XZR.#OE2.AUT.EU [Sbg/Gaisberg] obcm1.08-5-g2f4a`, `From: OE5ZYX @ OE2XZR.#OE2.AUT.EU (Hans)`, `To:   OE2WAO @ OE2XZR.#OE2.AUT.EU`, `X-Info: Sent with login password`, Leerzeile, Text, Leerzeile, Prompt. Bei einer neuen, ungelesenen Mail fehlt `Read:`. Rubrik: `BID : A9YOE2XZR00W` statt `MID :`, `To:   OEVSV @ OE`.
- **`r 125-`:** liest alle ab 125; zwischen den Mails eine Zeile aus 79 `-`.
- **`r 117,124` / `r 117 124`:** nicht möglich (`Fuer 117,124 ist kein Verzeichnis eingerichtet.` + `Keine Nachricht gefunden.`) – je Bereich ein Befehl.
- **`e 117`:** `Nachricht wird geloescht.`; die Nummern der übrigen bleiben.
- **`s oe2wao`:** `Titel >` (ohne Zeilenende) → Betreff → `Nachricht fuer OE2WAO @ OE2XZR.#OE2.AUT.EU (Mike) senden,` / `Beenden mit NNNN oder /EX oder CTRL-Z, Abbruch mit /AB oder CTRL-X:` → Text → `NNNN` oder `/EX` → `3 Zeilen fuer OE2WAO @ OE2XZR (125) gespeichert.` (Zahl = neue Nummer im Fach des Empfängers).
- **`q`:** zurück beim Knoten (`*** reconnected to OE2XZR`, Knoten-Prompt `=>`); dort `q` → `73!` und Trennung.
- Umlaute in Titeln kommen als Latin-1-Bytes (`f\xfcr`).
