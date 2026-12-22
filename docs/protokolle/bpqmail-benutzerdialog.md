# BPQMail / LinBPQ (G8BPQ) – Benutzer-Textschnittstelle für Automatisierung

Legende: **[SRC]** = direkt aus dem C-Quelltext verifiziert, **[DOC]** = aus Doku/Wiki, **[?]** = unsicher/abgeleitet.

## Verwendete Quellen
Quelltext: `https://github.com/g8bpq/linbpq` (Branch master, Abruf 2026-12-09, raw.githubusercontent.com/g8bpq/linbpq/master/<Datei>). Zeilennummern beziehen sich auf diesen Stand.
- `BBSUtilities.c` – Kommandointerpreter (`ProcessLine` ab ca. Z. 12545), Listen/Lesen/Kill/Send, Prompt, Connect-Handling (`Connected`, ca. Z. 10800–11040)
- `MailDataDefs.c` – Vorgabestrings (`BBSSID`, `NewUserPrompt`, `AbortedMsg`)
- `bpqmail.h` – Flags/Strukturen (`BBS 1`, `GETTINGUSER`, `F_Expert` ...)
- `Cmd.c` (`Application`-Befehl, ca. Z. 1085–1145) und `L4Code.c` (`RETURNEDTONODE`, Z. ~560)
- `BPQMail.c` (SetAppl-Flags Z. 3368)
Doku: `https://www.cantab.net/users/john.wiseman/Documents/BBSUserCommands.html`, `.../BPQCFGFile.html`, Wiki `https://wiki.oarc.uk/packet:linbpq_custom_applications`.
Hinweis: `MailCommands.c` enthält nur Sysop-Befehle (AUTH, EU, FWD, EXPORT...), keine User-Befehle. Die Node-Prompt-Erzeugung (`ALIAS:CALL} `) liegt nicht im C-Teil, den ich gefunden habe -> nur [DOC].

---------------------------------------------------------------------

## Allgemein: Zeilenenden, Parser (VERIFIED [SRC])
- **Eingabe**: BBS trennt Zeilen bei `\r` (CR) oder `\n` (LF), wenn kein CR im Puffer; ein einzelnes LF direkt nach CR wird als gesplittetes CRLF ignoriert (`BBSUtilities.c` ~Z. 11360–11430). **Client sendet am besten nur `\r`.**
- **Ausgabe**: Alle Texte enden auf **CR (`\r`)**, kein LF. `ExpandAndSendMessage` ruft `RemoveLF()` (Z. ~2543/4830): CRLF in Prompt/Welcome wird zu CR. Nachrichtentext wird beim Lesen ebenfalls per `RemoveLF` auf CR normalisiert (`ReadMessage`).
- Befehl wird in `ProcessLine` mit `strtok_s(Buffer, " \t\r")` zerlegt: `Cmd`, `Arg1`, Rest `Context`. Befehle sind **case-insensitive** und werden meist per **Präfixvergleich** erkannt (`_memicmp(Cmd,"Bye",CmdLen)`), d.h. Abkürzungen gelten. Reihenfolge ist wichtig: `L*` zuerst, dann `A*`, `B`/`Bye`, `Node`, `D*`, `K*`, `I*`, `N*`(=Name!), `OP`, `Q*`(=QTH!), `R*`, `S*`, `?/Help`, `V*`, `X*`, `Z*`.
- **Wichtige Falle**: Eine Zeile, die mit `[` beginnt und mit `]` endet, oder `;FW:` am Anfang wird als BBS-Forwarding-SID interpretiert (`ProcessLine`, Z. ~12790). Der Client darf **keine** Zeile in `[...]` senden. Zeilen mit `;` am Anfang werden still ignoriert.
- Leere Zeile (nur CR) -> es wird nur der Prompt neu gesendet (`len == 1` -> `SendPrompt`).
- Kommandos werden nur ausgeführt, wenn die Sitzung nicht gerade im Titel-/Textmodus ist (`GETTINGTITLE`, `GETTINGMESSAGE`) – dort wird jede Zeile als Titel bzw. Text interpretiert.

---------------------------------------------------------------------

## 1. Wie erreicht man die BBS?

**[DOC + SRC] Zwei Wege**
1. **Direkt-Connect** auf das Applikations-Rufzeichen (Config `APPLICATION 1,BBS,,G8BPQ,BPQBBS,200` – Feld 4 = `Call` "which directly invokes CMD", Feld 5 = Alias, `BPQCFGFile.html` Abschnitt "Application Configuration"). Der Connect auf dieses Call (oder den Alias, z. B. `BPQBBS`) landet unmittelbar in der BBS; kein Node-Prompt. [?] Ob dabei zusätzlich "Connected to BBS" erscheint: der Pfad (L4 -> `L4Code.c` ~Z. 1856) sendet CTEXT nur wenn `Applmask == 0`, also bei App-Connect **kein** CTEXT; die Zeile "Connected to ..." stammt nur aus dem Kommandopfad (siehe unten), daher bei Direkt-Connect [?] nicht vorhanden.
2. **Über den Node**: Connect auf den Node (NODECALL/-SSID), dann `BBS` + CR tippen (der Befehl ist der in `APPLICATION n,CMD,...` definierte Name, muss **ausgeschrieben** werden, [DOC wiki.oarc.uk]).

**[SRC] Ausgabe nach dem Applikationsbefehl** (`Cmd.c` ~Z. 1132–1140):
```c
if (Session->L4CROSSLINK->SESS_APPLFLAGS & MSG_TO_USER)
    Bufferptr = Cmdprintf(Session, Bufferptr, "Connected to %s\r", APPName);
```
Die BBS meldet sich mit Flag 2 an (`BPQMail.c` Z. 3368: `SetAppl(stream, 2, mask)`; APPLFLAGS-Bit 2 = "Send CONNECTED message to User", [DOC BPQCFGFile.html]). Also:
```
Connected to BBS\r
```
(`APPName` = Name des Befehls, i. d. R. `BBS`, so wie in der APPLICATION-Zeile konfiguriert.) Direkt danach folgt der SID/Greeting der BBS (Punkt 2).

**Default-Node-Prompt [DOC]** (Wiki-Beispiele): `ALIAS:CALL-SSID} ` mit Leerzeichen, z. B. `ABNGDN:G6FJI} BBS CHAT HARS CONNECT BYE INFO NODES PORTS ROUTES USERS MHEARD` bzw. `NOTTS:G8BPQ-3} Invalid command - Enter ?.` Format = `<Alias>:<Call>}` – nicht im C-Quelltext gefunden. Auf `?` listet der Node die Applikationsnamen und Befehle.

**Rückkehr zum Node** (Befehl `NODE` in der BBS, [SRC] `ProcessLine`): sendet Signoff-Text, dann `ReturntoNode`; der Node meldet (`L4Code.c` Z. 573):
```
Returned to Node ALIAS:CALL\r
```
Der Connect-Dialog dann wieder beim Node. `B`/`BYE` dagegen trennt komplett (siehe 9).

---------------------------------------------------------------------

## 2. BBS-Begrüßung beim Connect

**[SRC] Reihenfolge** (`Connected()` ~Z. 10880–11040):
1. Falls Radio-Only-Modus (`-T`/`-R`-SSID): `;WL2K-Radio/Internet_Network\r` – für normale User irrelevant.
2. **SID** (nicht im SYNC-Modus), Formatstring in `MailDataDefs.c` Z. 113:
```c
char BBSSID[]="[%s%d.%d.%d.%d-%s%s%s%sIH%sM$]\r";
// nodeprintf(conn, BBSSID, "BPQ-", Ver[0..3], BIN?"B":"", B1?"1":"", B2?"2":"", BLOCKED?"FW":"", WL2KRO?"":"J");
```
 Beispiele: normaler Benutzer (kein ForwardingInfo): `[BPQ-6.0.24.1-IHJM$]\r`; neuer User und bekannte "WLE-User" (Flag `F_Temp_B2_BBS` wird für neue User immer gesetzt): `[BPQ-6.0.24.1-B2FWIHJM$]\r`; BBS-Partner: je nach Config. Versionsziffern = jeweilige Release (hier Beispielwert). Der Client muss die SID **nicht** beantworten, es ist ein Benutzer-Connect; die BBS wartet bei Usern nicht darauf (SIDResponseTimer betrifft nur BBS-Partner; [?] keine Auswirkung auf normale User).
3. Falls `user->Name` leer und nicht `AllowAnon`: **Neuer-User-Dialog** (Punkt 3), sonst:
4. **Welcome-Message** (`SendWelcomeMsg`, Z. 1932). Default (Z. 10454):
```c
"Hello $I. Latest Message is $L, Last listed is $Z\r\n"   // -> auf der Leitung mit CR
```
 Platzhalter (`ExpandAndSendMessage`, Z. 2543): `$I` Vorname des Users, `$L` Nummer der letzten Message (`LatestMsg`), `$N` Anzahl aktiver Msgs, `$U` Call, `$W` CR, `$Z` zuletzt gelistete Nummer des Users (`user->lastmsg`), `$X` Anzahl Msgs für den User, `$x` Anzahl **neuer** für den User, `$F` zu forwardende. Beispiel auf der Leitung:
```
Hello Mike. Latest Message is 12345, Last listed is 12340\r
```
 Falls `HomeBBS` leer (und `DontNeedHomeBBS` nicht gesetzt) zusätzlich (Z. 1941):
```
Please enter your Home BBS using the Home command.\rYou may also enter your QTH and ZIP/Postcode using qth and zip commands.\r
```
5. **Prompt** (`SendPrompt`, Z. 1950).

**Prompt-Default** (Z. 10481): `sprintf(Prompt, "de %s>\r\n", BBSName)` -> auf der Leitung **`de GB7XXX>\r`** (BBSName = BBS-Call/Name aus Config; Leerzeichen nach `de`, **kein** Leerzeichen nach `>`, abgeschlossen mit CR).
- **Sysop-konfigurierbar**: ja, drei Strings `Prompt`, `NewUserPrompt`, `ExpertPrompt` (und `WelcomeMsg`, `NewUserWelcomeMsg`, `ExpertWelcomeMsg`, `SignoffMsg`) in der Mail-Konfiguration (libconfig-Gruppe, `SaveStringValue(group,"Prompt",...)` Z. 9895, Laden Z. 10474ff).
- `TidyPrompt()` (Z. 13558) **erzwingt** Format: abschließende CR/LF werden entfernt, fehlt ein `>` am Ende, wird eins angehängt, dann `"\r\n"`. => **Der Prompt endet immer mit `>`** (auf der Leitung + CR, nach RemoveLF). Der Anfang ("de CALL") ist frei wählbar -> Client sollte nur auf **`>` + CR am Zeilenende** als Prompt-Erkennung setzen, nicht auf "de ". Sonderfall: im Seitenmodus-Abbruch wird der Prompt unterdrückt (`ListSuspended`).
- Expert-Modus (`X`-Befehl): Welcome = `ExpertWelcomeMsg` (Default **leer**), Prompt = `ExpertPrompt` (Default gleich `de <BBSName>>`). Damit liefert `X` eine Minimal-Begrüßung. Antwort auf `X`: `Expert Mode\r` bzw. `Expert Mode off\r`.
- SID-Warnung/Timing: Nach `Connected` ist ggf. `Sleep(500)` nur im SYNC-Modus.

---------------------------------------------------------------------

## 3. Neuer Benutzer / Erst-Dialog (VERIFIED [SRC])

- Unbekanntes Call (kein Eintrag in der Userdatenbank): Eintrag wird angelegt, `conn->NewUser = TRUE`, `user->lastmsg = LatestMsg - 20` ("Limit L command for new users" – erstes `L` listet höchstens ~20 letzte Messages). Sysop bekommt "New User ..."-Mail. Mit `OnlyKnown`-Config wird der Connect sofort getrennt (kein Text).
- **Nur eine Frage** (`NewUserPrompt`, `MailDataDefs.c` Z. 117), Flag `GETTINGUSER`:
```
Please enter your Name\r>\r
```
 (Der Text enthält schon ein `>`-Zeile als Prompt.) Antwort: eine Zeile, mit CR abgeschlossen; max. 17 Zeichen (`len>18 -> 18`, `memcpy(user->Name, Buffer, len-1)`, `ProcessLine` Z. ~12660–12700). Danach `SendWelcomeMsg` (Hello ...-Zeile, ggf. die "Please enter your Home BBS ..."-Zeile, Prompt). Auch Großschreibung wird 1:1 gespeichert.
- **QTH, ZIP, Home-BBS werden NICHT abgefragt**, nur der Hinweis oben. Setzen mit Befehlen (alle kurz, Präfix):
  - `N <Name>` (`Name`; Antwort: Welcome-Message erneut, Name max 17 Zeichen; Doku sagt 12)
  - `HOMEBBS <call.hierarchie>` -> `HomeBBS is <X>\r`; ohne Punkt zusätzlich `Please enter HA with HomeBBS eg g8bpq.gbr.eu - this will help message routing\r` (max 40 Zeichen, wird groß)
  - `Q <text>` / `QTH <text>` -> `QTH is <text>\r` (max 60)
  - `Z <zip>` / `ZIP <zip>` -> `ZIP is <X>\r` (max 8, groß)
- Kein Passwort per Funk: Für normale User gibt es **keine** Login-Passwortabfrage in `Connected()`/`ProcessLine`. `PASS <pw>` (-> `BBS Password Set\r`, max 12) und `CMSPASS <pw>` (-> `CMS Password Set\r`, max 15) setzen nur Passwörter für BBS-Forwarding bzw. CMS; ohne Argument: `Must specify a password\r`. SYSOP-Rechte: `conn->sysop` nur wenn `F_SYSOP` und (Host-Session oder `Secure_Session`, d.h. Telnet-Login mit Passwort) – oder per `AUTH`-Befehl (Einmalpasswort). Auf Funk (AX.25) für Normaluser also nie Passwort erforderlich.
- **Wichtig für Automatisierung (Hold-Flag)**: Neue User bekommen standardmäßig `F_HOLDMAIL` (außer Config `DontHoldNewUsers`). Von ihnen gesendete Nachrichten bekommen Status **`H` (held)** und sind für Nicht-Sysops weder listbar noch lesbar noch löschbar (`CheckUserMsg`: `H` -> FALSE) – das Sysop muss freigeben. Bei normalen, bekannten Usern: Status `N`. [Folgerung aus Quelltext `CreateMessage` Z. ~5545 + `CheckUserMsg`]
- `AllowAnon` (Config): Name = Call, keine Namensfrage.

---------------------------------------------------------------------

## 4. Listen (VERIFIED [SRC], `DoListCommand` Z. 3842, `ListMessage` Z. 3784)

**Befehlsparser**: `Cmd` wird groß gemacht, erstes `L` übersprungen, Rest wird nach Buchstaben durchsucht (Kombinationen wie `LMP`, `LB>`, `LN` erlaubt):
- Typ: `T`, `P`, `B` (`LB`, `LP`, `LT`)
- Status: `N`, `Y`, `F`, `$`, `H`, `K`, `D` (`LN`, `LY` ...; `LH`/`LK` nur Sysop: `LH or LK can only be used by SYSOP\r`)
- Selektor: `<` (From), `>` (To), `@` (Via/@BBS, Präfixvergleich), `M` (an mich; schließt gekillte aus)
- `R` = oldest first (Standard: **neueste zuerst**), `V` = Verbose-From, `L` = "List Last n" (`LL 10`), `C` = Kategorien (`LC`).
- **Selektoren brauchen Leerzeichen**: `L> ALL`, `L< OE2WAO`, `L@ DB0XYZ`, `LB> ALL`. `L>ALL` ohne Space funktioniert nicht (Arg1 = NULL).
- Argumente: `L 1000-` (ab 1000 bis letzte), `L 1000-1100` (Bereich), `L 1000` (einzelne), `LL 20` (letzte 20), bei Selektor zuerst Call, dann optional Range: `L> ALL 1000-`, `LB> ALL 1000-`. Max. Nummer 100000 (`Message Number too high\r`).

**"Last listed" (nur `L` oder `LR` ohne Argument)**: Wenn `LatestMsg == conn->lastmsg` -> `No New Messages\r` (nichts weiter). Sonst Bereich `lastmsg .. LatestMsg` (das letzte Gelistete wird also nochmal einbezogen) und nach vollständigem Durchlauf `conn->lastmsg = LatestMsg`; beim nächsten **Nicht-L-Befehl** wird `user->lastmsg` gespeichert (`ProcessLine` Z. ~12911). `$Z` im Welcome = diese Zahl. Alle anderen Listenformen (`LM`, `LL`, `L>`, Bereiche...) verändern `lastmsg` NICHT. Die Sichtbarkeit (`CheckUserMsg`): B und T für alle; P nur wenn To oder From = eigenes Call; Status `K`/`H` nur für Sysop.

**Listenzeile – exakte Formate** (`ListMessage`, ein Datum **ohne Uhrzeit**, `FormatDateAndTime(...,TRUE)` = `"%02d-%3s"` = z. B. `09-Dec`, UTC, englische Monatsnamen [? Monatsarray nicht gelesen, aber Format `dd-Mon`]):
```c
// Normalfall, kein @BBS:
nodeprintf(conn, "%-6d %s %c%c   %5d %-7s        %-6s %-s\r", number, date, type, status, length, to, from, title);
// mit @BBS (via, nur erster Teil bis zum ersten '.'):
nodeprintf(conn, "%-6d %s %c%c   %5d %-7s@%-6s %-6s %-s\r", number, date, type, status, length, to, via, from, title);
// To = "RMS": to="RMS:<via>" ; Mail ohne To mit via: to="smtp:<via>" (dann %-7s %-6s ohne @-Feld)
```
Spalten: Nr (links, 6), Datum `dd-Mon`, Typ (`P` privat, `B` Bulletin, `T` NTS-Traffic), Status (`N` neu/ungelesen, `Y` gelesen, `F` weitergeleitet, `$` Bulletin noch zu forwarden, `H` held, `K` killed, `D` delivered), 3 Leerzeichen, Größe in Bytes (rechtsbündig 5), To (7, links), bei via `@`+BBS(6), sonst 8 Leerzeichen (gleiche Breite 15), From (min 6; bei RMS/SMTP/`V` mit `@HA` erweitert), Titel (Rest bis CR; max 60 Zeichen). Beispiel:
```
12345  09-Dec PN      512 OE2WAO@DB0XYZ DL1ABC Test mail\r      (Illustration der Spaltenlogik)
12340  08-Dec BN     1024 ALL    @WW    N1ABC  Bulletin title\r
```
- **Kein Header** (keine Überschriftenzeile), nur Zeilen, danach Prompt.
- **Nichts gefunden**: der aktuelle Listenzweig (Schleife Z. ~4000–4090) gibt **nichts** aus (leere Ausgabe, nur Prompt). Nur `L`/`LR` ohne Argument -> `No New Messages\r`. Die älteren Texte `No Messages found\r` stehen nur in auskommentiertem Code (und bei `K>`/`K<` Sysop). Parser-Fehler: `*** Error: Invalid List option %c\r` (Fallthrough nur ohne Ergebnis). **Client darf also nur auf den Prompt als Ende der Liste warten und eine leere Liste = Prompt direkt.**
- `LC` (Kategorien): Zeilen im Format `"%-6s %-3d"` je Kategorie (Name + Anzahl), 8 Kategorien je Zeile, endet mit `\r\r` [SRC `ListCategories`, Z. 4400].
- Seitenmodus siehe 10.

**Neue Bulletins einer Kategorie** (Empfehlung, aus Parserlogik): `LB> <KATEGORIE> <letzteNr+1>-` bzw. `L> <KAT> n-` (To-Feld = Kategorie, z. B. `ALL`, `WX`, `DL`, `ARRL`); client-seitig die höchste gesehene Nummer merken und ab dort listen. `L` ohne Argumente listet **alle** neuen Nachrichten (P + B + T, im Sichtbarkeitsfenster) seit "last listed". **Abonnement/Interessen**: im Quelltext **kein** Per-User-Interessenfeld; User-Struct (`bpqmail.h` ~Z. 480–560) enthält nur Name, Address(QTH), HomeBBS, ZIP, PageLen, Flags, `RMSSSIDBits` usw. Einzige serverseitige "Filter": `RejFrom/RejTo/RejAt/RejBID` (Sysop-Filter für Einlieferung). `LC`/`L> kat` sind die benutzbaren Mittel.

---------------------------------------------------------------------

## 5. Lesen (VERIFIED [SRC], `DoReadCommand` Z. 4651, `ReadMessage` Z. 4768)

- `R n [n ...]` – mehrere Nummern per Leerzeichen; `RM` – alle **neuen** (Status N) an mich, neueste zuerst; `RMR` – älteste zuerst. `R` ohne Nummer: nichts (nur Prompt). Auch private Msg wird nur gezeigt, wenn To oder From = eigenes Call.
- **Ausgabe** (Header, exakt):
```c
"From: %s%s\rTo: %s\rType/Status: %c%c\rDate/Time: %s\rBid: %s\rTitle: %s\r\r"
//          from+@HA           to       type status  "dd-Mon hh:mmZ"   bid        title
```
 Datum hier mit Uhrzeit: `"%02d-%3s %02d:%02dZ"` z. B. `09-Dec 17:42Z` (UTC). Danach der **Nachrichtentext** (aus Datei `m_nnnnnn.mes`, LF entfernt -> CR). Bei weitergeleiteten Msgs stehen die `R:`-Zeilen (z. B. `R:260920/1041Z 6542@N4JOA.#WPBFL.FL.USA.NOAM BPQ1.0.2`) **am Anfang des Texts** (sie werden nicht ausgeblendet). Lokal gesendete Msgs haben beim Speichern keine R:-Zeile. B2-Messages: Header bis `Body:` werden entfernt; mit Anhängen: `Message has Attachments\r\r`, `\rAttachment <name>\r\r` bzw. `\rAttachment <name> is a binary file\r`.
- **Ende der Nachricht**:
```c
"\r\r[End of Message #%d from %s%s]\r"      // Nr, From, ggf. @HA
```
 Danach der Prompt. (Im Seitenmodus statt `R` in Listenpause siehe 10.)
- Status-Update: Lesen durch den Empfänger (To = eigenes Call, bzw. SYSOP für Sysop) setzt `N` -> `Y` (nicht bei K/H/F/D). Lesen durch Absender ändert nichts.
- Fehler: `Message %d not found\r` (nicht existent oder status K), `Message %d not for you\r` (nicht berechtigt), `File for Message %d not found\r`; ungültige Option `*** Error: Invalid Read option %c\r`; `Message Number too high\r` (>100000). Nichtnumerische Argumente -> `atoi` = 0 -> `Message 0 not found`.

---------------------------------------------------------------------

## 6. Löschen (VERIFIED [SRC], `DoKillCommand` Z. 3619, `KillMessage` Z. 3762, `OkToKillMessage` Z. 3746)

- `K n [n ...]` (oder `K` + mehrere Nummern):
  - OK: `Message #%d Killed\r`
  - Nicht gefunden / schon K: `Message %d not found\r`
  - Nicht erlaubt: `Not your message\r`
  - Rechte: Sysop alles; Typ `T` für alle (außer Config `UserCantKillT`); Typ `P` wenn To oder From = eigenes Call; Typ `B` nur wenn From = eigenes Call.
- `KM` – killt **alle gelesenen** (Status `Y`) privaten Msgs an das eigene Call und gibt je Msg `Message #%d Killed\r` aus. (Doku sagt "not yet read" – der Code prüft `Msg->status == 'Y'`; **Quelltext gilt**.) Keine passenden -> keine Ausgabe.
- `KH`, `K>`, `K<` nur Sysop. Ungültige Option: `*** Error: Invalid Kill option %c\r`.
- Gekillte Msgs sind nur als Status `K` markiert (Datei bleibt bis Housekeeping).
- Achtung: Jeder Befehl, der mit `K` beginnt, geht in `DoKillCommand` (Präfix!).

---------------------------------------------------------------------

## 7. Senden (VERIFIED [SRC], `DoSendCommand` Z. 5072, `DecodeSendParams` Z. 5316, `CreateMessage` Z. 5512, `ProcessMsgTitle` Z. 5751, `ProcessMsgLine` Z. 5787, `CreateMessageFromBuffer` Z. 6149ff)

**Syntax**: `S` (=`SP`) privat, `SB` Bulletin, `ST` NTS-Traffic; `SR n` Antwort (Titel `Re:<alt>` vorbelegt, springt direkt zum Text), `SC n <call> [@ bbs]` Kopie (Titel `Fwd:`, Originaltext wird nach `\r\n\r\nOriginal Message:\r\n\r\n` angehängt).
```
SP DL1ABC @ DB0XYZ.#BAY.DEU.EU        (oder  SP DL1ABC@DB0XYZ   oder  SP DL1ABC!DB0XYZ)
SB ALL @ WW $BID_12345                  (BID mit $; "< Call" nur für BBS-Partner erlaubt)
SP user@example.com  -> intern rms:/smtp: je nach Config
```
To wird groß geschrieben, SSID entfernt, auf 6 Zeichen gekürzt; @BBS max. 40 Zeichen. Mehrere Empfänger mit `;` möglich.
- **Hinweiszeilen vor dem Titel-Prompt (je nach Config)**: `Address @%s added from HomeBBS\r` (Homebbs des lokalen Users), `Address @%s added from WP\r`, `Redirecting to winlink.org\r`, `Address %s - @%s added from HomeBBS\r` (Mehrfachadressen). Diese können zwischen Befehl und "Enter Title" erscheinen -> nicht als Fehler werten.
- **Prompt 1** (Titel; `CreateMessage` Z. ~5740; Flag `GETTINGTITLE`):
```
Enter Title (only):\r
```
- Titel-Zeile: leer (nur CR) -> `*** Message Cancelled\r` + Prompt. Titel max. 60 Bytes inkl. Terminierungszeichen (effektiv 59 Zeichen; `if (msglen > 60) msglen = 60; Buffer[msglen-1]=0`).
- **Prompt 2** (Text; `ProcessMsgTitle`, Flag `GETTINGMESSAGE`):
```
Enter Message Text (end with /ex or ctrl/z)\r
```
 Kleiner Quellcode-Bug: die Ausgabe hängt an `if (!conn->BBSFlags & BBS)` (= `(!BBSFlags) & 1`): bei normalen Usern ist `BBSFlags == 0` -> Text wird ausgegeben; bei gesetzten anderen BBSFlags-Bits (z. B. nach manchen Modi) würde er fehlen. Der Client sollte daher nicht zwingend auf diesen Text warten, sondern nach dem Titel sofort Text senden dürfen (alle Zeilen werden nach dem Titel als Text gespeichert). Bei `SR`/`SC` entfällt die Titelfrage, der Text-Prompt kommt direkt.
- **Terminatoren** (`ProcessMsgLine`): eine Zeile, die (case-insens.) **`/ex`** + CR ist (genau 4 Zeichen inkl. CR: Länge == 4), oder eine Zeile mit **Ctrl-Z (0x1A)** am Zeilenanfang (Länge < 4) oder irgendwo in der Zeile (Rest der Zeile wird bis Ctrl-Z als Text übernommen, `0x1A` -> CR). Auch AEA-Variante `/E<0x1A>>`. `/EX` mit führenden Leerzeichen funktioniert **nicht**. Zeilen werden intern mit CRLF gespeichert. Text, der selbst mit `/ex` beginnen soll, ist nicht möglich.
- **Bestätigung** (`CreateMessageFromBuffer`, Z. ~6490):
```c
nodeprintf(conn, "Message: %d Bid:  %s Size: %d\r", Msg->number, Msg->bid, Msg->length);   // zwei Leerzeichen nach "Bid:"
```
 Beispiel: `Message: 12346 Bid:  12346_GB7XXX Size: 87\r` (Auto-BID = `<Nr>_<BBSName>`, falls keine angegeben; BID max. 12 Zeichen wenn mit `$` angegeben). Mögliche Zusatzzeilen danach (nur Hinweise, Msg ist gespeichert):
  - `*** Warning Message length exceeds sysop-defined maximum of %d - Message will be held\r`
  - `@BBS specified, but no forwarding info is available - msg may not be delivered\r`
  - `Message is not for a local user, and no forwarding info is available - msg may not be delivered\r`
  - `Message %d to Server Processed and Killed.\r` (Msg an interne Server-Adresse, z. B. WP/ARQ)
 Danach der normale Prompt.
- **Fehlerantworten** (Befehl wird abgebrochen, **kein** Titel-Prompt, nur Prompt):
  - `*** Error: The 'TO' callsign is missing\r`
  - `*** Error: Message Number is missing\r` (SR/SC)
  - `*** Error: Invalid Format\r` (unbekannte Zusatzfelder)
  - `*** Error: This system doesn't allow sending Bulls\r` (RefuseBulls) / `*** Error: You are not allowed to send Bulls\r` (F_NOBULLS)
  - `*** Error: Invalid Send option %c\r` (z. B. `SX`)
  - `*** Error - Message Filters prevent sending this message\r` (Sysop-Reject-Filter)
  - `*** Error- Duplicate BID\r` (Bulletin mit bekannter BID)
  - `*** < can only be used by a BBS\r`
  - `*** Error - Forwarding via RMS is not configured on this BBS\r`, `*** Error - Sending mail to smtp addresses is disabled\r`, `*** Error - You need to ask the SYSOP to allow you to use Internet Mail\r`
  - `Message %d not found\r` (SR/SC unbekannte Nr)
  Es gibt **keine** Prüfung auf "ungültiges Rufzeichen" im To-Feld (auch ungültige/unbekannte Calls werden angenommen; nur eine ungültige **From**-Kennung hält die Msg als `H`: "Probable Invalid From Call"). Unbekannter Empfänger ohne Routing führt nur zur Warnzeile oben.
- Mitgezählt: Status wird `N`, bzw. `H` bei F_HOLDMAIL (neue User) oder wenn Text "Bad word"/Filter/zu lang/R:-Datum auffällig.

---------------------------------------------------------------------

## 8. Bulletins – nur neue Rubrikmeldungen

Siehe Abschnitt 4 (letzter Absatz): keine serverseitigen Abos. Verfahren: `LC` (Kategorien + Anzahl), danach `L> <Kat> <lastNr+1>-` oder `LB> <Kat> <lastNr+1>-`, lesen mit `R n`. `L@ <BBS>` filtert nach Via/@BBS (Präfix, **nicht** Kategorie). Bulletins haben Typ `B`; `SB <Kat> [@ <Gebiet>]` sendet.

---------------------------------------------------------------------

## 9. Trennen (VERIFIED [SRC], `ProcessLine` ~Z. 12922ff)

- `B`, `BY`, `BYE` (Präfixvergleich auf "Bye": `_memicmp(Cmd,"Bye",CmdLen)`) oder `ELSE`: sendet `SignoffMsg` (Default `"73 de <BBSName>\r"`, Z. 10410, sysop-konfigurierbar), Flush, 1 s Pause, dann Disconnect der Sitzung -> der Client sieht anschließend AX.25-DISC. Kein Prompt danach.
  Achtung: Weil Präfix: `B` ist Bye, `Q` ist **QTH** (nicht Quit!), `N` ist **Name**.
- `NODE` (min. "Node"): wie Bye, aber `ReturntoNode` -> `Returned to Node ALIAS:CALL\r` und Node-Prompt, Verbindung bleibt.
- Idle: `BBSIDLETIME`/`USERIDLETIME` = 900 s (Z. 64/65), danach Timeout-Trennung durch Node [?].
- Auch automatisch: 5. ungültiger Befehl -> `Too many errors - closing\r` (siehe 11).

---------------------------------------------------------------------

## 10. Zeilenenden, Seitensteuerung, Optionen

- **Ausgabe CR-only**, Eingabe CR (LF toleriert), siehe oben. Pakete bis `paclen` (Default 236, bei Pactor 100) – Zeilen können über Paketgrenzen laufen (`conn->paclen`). Prompt-Erkennung daher über zusammengesetzten Datenstrom, nicht pro Frame.
- **Paging**: Standard **aus** (`PageLen = 0`, neue User per `zalloc`). Mit `OP n` einschaltbar. Befehl (Z. ~13090):
```
OP 0      -> Paging aus,  Antwort: Page Length is 0\r
OP 20     -> Paging an,   Antwort: Page Length is 20\r
OP 5      -> Page Length 5 is too short\r   (Minimum 10, 0 ist erlaubt)
OP        -> Page Length is <n>\r
```
 Der Wert wird im User-Record gespeichert (`user->PageLen`, persistent) -> gilt auch für spätere Sitzungen! Für Automatisierung zu Beginn `OP 0` senden (idempotent).
- Pausen-Prompts, wenn Paging aktiv:
  - normaler Ausgabepuffer (`TrytoSend`, Z. ~3426): `<A>bort, <CR> Continue..>` (25 Bytes, **ohne** CR am Ende). Weiter mit Leerzeile (CR) – die nächste Eingabezeile wird verschluckt und setzt `LinesSent=0`; Abbruch mit `A...` ("Abort": `_memicmp(Buffer,"Abort",1)`), Antwort `\rOutput aborted\r` (`AbortedMsg`) + Prompt.
  - Listen (`ListMessage`, Z. 3828): `<A>bort, <R Msg(s)>, <CR> = Continue..>` (ohne CR). Eingaben dann: `A` (Abbruch -> Prompt), `R n n` (liest, zeigt wieder den Pause-Prompt), `C` oder CR (fortsetzen), alles andere: `<A>bort, <R Message>, <CR> = Continue..>`.
- Nutzer-/automationsrelevante Optionen: `OP n` (Seitenlänge), `X` (Expert-Mode an/aus, kurze Begrüßung; Antwort `Expert Mode`/`Expert Mode off`), `N`/`HOMEBBS`/`Q`/`Z` (Stammdaten), `V` (`BBS Version %s\rNode Version %s\r`), `?`/`HELP` (Hilfetext, Sysop-konfigurierbar `help.txt`), `I` (Info-Datei, sonst `SYSOP has not created an INFO file\r`), `I <call>` (WP-Lookup), `LISTFILES`/`FILES`, `READ <name>` (Datei lesen), `YAPP <name>`, `POLLRMS`. Keine ANSI-/Sprachoption in diesem Pfad (das `lang`-Feld ist nur in der alten Struktur).

---------------------------------------------------------------------

## 11. Unbekannter Befehl / Fehlerformat (VERIFIED [SRC])

- Unbekannter Befehl (am Ende von `ProcessLine`, Z. ~13410): `Invalid Command\r` + Prompt. Auch bei leerem `Cmd` (nur Whitespace) dasselbe.
- `CheckForTooManyErrors()` (Z. 479): ErrorCount wird bei jedem `Invalid Command` erhöht (Reset bei Connect); beim **5.** Fehler: `Too many errors - closing\r` und die Verbindung wird nach Flush getrennt (`CloseAfterFlush = 20`, ~2 s). Der Client darf daher **nie** speculativ Befehle senden, die unbekannt sein könnten (z. B. `OP 0` ist bekannt, aber Befehle für andere BBS-Typen nicht).
- **Rückweg-Falle in der anderen Richtung**: Empfängt die BBS (in `ProcessLine`, vor allen anderen Prüfungen) eine Zeile, die mit `Invalid Command`, `Already Connected` oder `*** Protocol Error` beginnt, trennt sie sofort. Der Client darf solche Texte nie als eigene Zeile senden, z. B. nie eine Mailzeile unquotiert so beginnen **außerhalb** des Textmodus (innerhalb `GETTINGMESSAGE` wird die Zeile vorher als Text behandelt, die Prüfung steht aber VOR dem Textmodus-Check in `ProcessLine` Z. ~12599–12610 -> **auch im Mailtext** führt eine Zeile mit diesem Anfang zum Trennen!). [SRC: Reihenfolge der `if`-Blöcke gelesen]
- Fehlerzeilen anderer Befehle haben das Muster `*** Error: ...\r` bzw. `Message %d not ...\r` (siehe 5-7).

---------------------------------------------------------------------

## Zusammenfassung: robustes Automatisierungsmuster
1. Connect (Direkt auf BBS-Call, oder Node + `BBS` -> `Connected to BBS`). Eingaben mit `\r`. Auf Ende der Begrüßung warten = Zeile, die auf `>` endet (+CR), ggf. erst nach `Please enter your Name\r>\r` (Neuling: Name senden, dann nochmal Prompt abwarten).
2. `OP 0\r` (Paging aus; Antwort `Page Length is 0`), optional `X\r` ist nicht nötig.
3. Listen: `L 1000-`/`LM`/`LB> ALL 1000-` bis Prompt; leere Liste = sofort Prompt.
4. Lesen: `R n` -> Header (`From:`..`Title:`), Leerzeile, Text, `\r\r[End of Message #n from X]\r`, Prompt.
5. Senden: `SP CALL [@ BBS]` -> `Enter Title (only):` -> Titel -> `Enter Message Text (end with /ex or ctrl/z)` -> Text -> `/EX` -> `Message: n Bid:  ... Size: m` -> Prompt.
6. Löschen: `K n` -> `Message #n Killed` / `Not your message` / `Message n not found`.
7. `B` -> `73 de <BBS>` + Disconnect.
Unsicher: Node-Prompt-Details, Direkt-Connect-Begrüßung ohne "Connected to", Idle-Timeout-Wert (nur Konstante gelesen), Monatsnamen-Array, tatsächliche Versionsziffern im SID.
