# F6FBB / FBB user-mode text interface: wire-level findings

## 0. Sources and confidence legend

All analysis is based on the Debian source package **fbb 7.05f-2** (F6FBB, GPL; the "linfbb" code base), read file by file:

- Browse root: https://sources.debian.org/src/fbb/7.05f-2/
- Raw files used: `https://sources.debian.org/data/main/f/fbb/7.05f-2/<path>`
  - `src/trait.c` (connect flow, prompt, option dispatch), `src/serv.c` (`texte()`), `src/tncio.c` (`outbuf()`, paging, abort), `src/variable.c` (`$x` / `%x` expansion)
  - `src/mbl_menu.c` (command dispatcher `menu_mbl`), `src/mbl_list.c` + `src/aff_stat.c` (list), `src/mbl_read.c` (read), `src/mbl_kill.c` (kill)
  - `src/forward.c` (`rcv_fwd` = user send), `src/fwdovl6.c` (`scan_com_fwd`, `rcv_titre`, `lit_champ`), `src/fwdutil.c` (`get_mess_fwd`, `put_mess_fwd`), `src/fwdovl1.c` (`test_forward`, confirmation line)
  - `src/fwdovl2.c` (`idnt_fwd` = SID), `src/nomenc.c` (`saisie_infos`), `src/mbl_opt.c` (O command, `bye()`), `src/mbl_lc.c` (LC), `src/initport.c` (language file loader), `include/fbb_serv.h` (`T_*` text offsets, flag bits), `include/version.h`
  - Language/text files: `conf/lang/english.txt`, `conf/lang/english.hlp`, `conf/lang/francais.txt`, `conf/langue.sys`, `conf/fbb.conf.sample`
- Other (not used for strings): https://sourceforge.net/projects/LinFBB , FBB HOWTO https://www.ibiblio.org/pub/linux/docs/howto/FBB

Legend:
- **[SRC]** = verified in C source and/or `english.txt` of fbb 7.05f.
- **[DOC]** = from `english.hlp` or the FBB HOWTO.
- **[UNCERTAIN]** = inferred, or depends on sysop configuration.

**Caveat that matters most:** every user-visible string except a few literals in C comes from the per-language text file (`LANG/<name>.TXT`, 294 lines, strict line order). Sysops may edit it (callsign prompt wording, texts, even translations). Users also have a per-user language (`OL n`, default chosen by callsign prefix through `langue.sys`), so a French-prefix user may get the **French** text file by default. A robust client must (a) not hard-code the English prompt, (b) detect the language, or (c) force a language with `OL <n>` after reading `OL`. The English line 2 of the text file (`OL: The mailbox will now use English language.`) is printed by the `O` command, so `O` tells you the current language name (see 9).

### How the text file is addressed [SRC]
`texte(no)` prints line `no` (1-based, comments `#` skipped) of `LANG/xxx.TXT` (`serv.c: texte()`, `initport.c: swap_langue()`). Offsets (`include/fbb_serv.h`):

```c
#define T_DEB 1
#define T_MES (T_DEB+10)   /* =11 greeting texts  */
#define T_QST (T_MES+14)   /* =25 questions        */
#define T_ERR (T_QST+7)    /* =32 error messages   */
#define T_MBL (T_ERR+32)   /* =64 BBS/MBL emulation */
```

Placeholders inside the text lines (`variable.c: variable()` for `$x`, `alt_variable()` for `%x`):
`$W` = `\r` (CR), `$O` = BBS callsign (`mycall`, no SSID, no hierarchical address), `$*` = number of currently connected channels, `$I` = user's first name (or `???`), `$N` = number of active messages, `$L` = last message number, `$Z` = last-listed number of the user, `$l` = current LC filter or `*`, `$M` = msg number `%-6ld`, `$n` = size `%5ld`, `$G` = To `%-6s`, `$P` = From `%-6s`, `$t` type char, `$s` status char, `$i` = `MMDD/HHMM` (`"%02d%02d/%02d%02d"`), `$j` = `DD-Mon` (month name from text file line 6), `$a` = 2-digit year of NOW, `$K` = `HH:MM`, `$R` = BID/MID, `$S` = title, `$p` = lines per page, `$v`= route (@BBS), `$r` = `L` if message originated locally else space, `%r` = `D` if binary else space, `%M` = `%ld` message number, `%G` = To, `%P` = From, `%n` = size, `%C` = read count, `%E` = OS name.

Line terminators: `outbuf()` in `tncio.c` converts every `\n` to `\r` and collapses CR+LF, and `$W` is `\r` => **all BBS output uses a bare CR (0x0D) as line terminator, never LF or CRLF** [SRC]. Input: the BBS accepts CR terminated lines (also tolerates LF; `get_mess_fwd` maps `\r`->`\n` internally, a lone `\n` after `\r` is dropped).

---

## 1. Connect greeting, SID, prompt

### Sequence on connect [SRC: `trait.c: premices()`, `accueil()`, `finentete()`, `prompt()`]
1. **SID line** (always first, sent even to normal users): `fwdovl2.c: idnt_fwd()` builds it char by char:

```
[FBB-<MAJEUR>.<MINEUR 2 digits><LETTRE>-A<B[1]F|F|><H><M><R?><X?>$]\r
```
   Concretely for the analysed release (`version.h`: MAJEUR 7, MINEUR 05, LETTRE 'f'), e.g. `[FBB-7.05f-AFHMR$]` or with FBB-protocol/binary compression `[FBB-7.05f-ABFHMR$]` / `[FBB-7.05f-AB1FHMR$]`; `X` is appended if the XPRO forward is on. Flags: `A` ack, `B`/`B1` compressed binary, `F` FBB-style proposals, `H` hierarchical addressing, `M` MID/BID, `R` (`mbl_ext`, always set at connect, `tncio.c ~1675: mbl_ext = 1`), `X` XFWD, `$` BID supported. Real 7.0.x builds report `7.0.x` style numbers (e.g. `[FBB-7.0.11-AB1FHMR$]`) – parse with a regex like `^\[FBB-([0-9.]+[a-z]?)-([A-Z0-9]+)\$\]$`. [SRC for format; the exact version string of a given BBS is UNCERTAIN]
   - A client in user mode must **not answer** with its own `[...]` SID unless it wants forwarding (`[` in `menu_mbl` starts BBS forwarding if `forward_auth()` is true; for plain users on a GUEST port it is rejected: `*** Error : [[...] is not a valid command.`).
2. **Welcome text** depends on user flags (`accueil()`):
   - BBS flag: `texte(T_MES+0)` = `$O Mailbox, QTH $c.$W`
   - expert (`X` mode) or SYS: `texte(T_MES+1)`
   - port is GUEST-only and user not local: `texte(T_MES+7)`
   - everyone else (default new user = normal mode): `texte(T_MES+2)`

Exact English strings (`english.txt`):

```
T_MES+1: $O BBS, $c.$WHello $I. $N active messages, last is $L, last listed is $Z. $W$WAssigned channels:$W$%$
T_MES+2: $O BBS, QTH $?.$WHello $I, you are now on channel $=.$WHere are $N active messages, $L is last message and $W$Z is the last you have listed.$W$WAssigned channels:$W$%$W$
```
   Rendered example (normal user, English; values illustrative):
```
F6FBB BBS, QTH JN03QL.\r
Hello Mike, you are now on channel 2.\r
Here are 1234 active messages, 1250 is last message and \r
1180 is the last you have listed.\r
\r
Assigned channels:\r
Ch. 2  (144.800) : OE2WAO-0  - Wed 09/12/26 12:34\r
...
```
   (`$%` -> `who()` in `serv.c`: one line per connected channel, format `"Ch. %-2d %9s : %6s-%-2d - %s\r"`, plus `"   via : %6s-%-2d"` entries.) The block "Assigned channels" is variable length and ends with an empty line.
3. If it is the **first contact** (`new_om`): `texte(T_MES+9)` = `$WThis is your first contact with this BBS.$W`. Then see section 2.
4. `finentete()`: prints optional banner files `LANG/<lang>.ENT` and, if changed, `LANG/<lang>.NEW` (sysop free text, arbitrary content), then:
   - if the user has new personal messages **and** the user option `OM` (flag `F_NEW`, default ON in the sample mask 3616) is on: a blank line, an **automatic `LN`-style list** (header + lines, see 3), blank line.
   - else if user has messages but none new: `texte(T_MES+11)` = `$WYou have $0 redundant message(s).$WPlease kill them with KM.$W$W`
   - SYSOP only: `$W$0 messages are currently on 'hold'.$W`
5. **Prompt**.

### Prompt [SRC: `trait.c: prompt()`, `english.txt` T_MBL+0..2]
Selection (default branch of `prompt()`):

```
FOR mode (forwarding)              -> T_MBL+43  ">\r"
BBS flag                           -> T_MBL+0
expert (EXP) or port is BBS-port   -> [new-msg notice] + T_MBL+0
LOC or SYS                         -> [new-msg notice] + T_MBL+2
P_GUEST port (restricted)          -> [new-msg notice] + T_MBL+1
anything else (normal user)        -> [new-msg notice] + T_MBL+2
```
```
T_MBL+0: ($*) $O BBS>$W
T_MBL+1: ($*) $O BBS (B,H,KM,LM,O,RM,S,T,?) >$W
T_MBL+2: ($*) $O BBS (H for help) >$W
```
Rendered: expert `"(2) F6FBB BBS>\r"`, normal `"(2) F6FBB BBS (H for help) >\r"`, guest port `"(2) F6FBB BBS (B,H,KM,LM,O,RM,S,T,?) >\r"`. **The prompt ends with `>` followed by CR** (`$W`), not a space. `$*` is the number of connected channels at that moment (changes between prompts!). So do not match literally; use e.g. `^\(\d+\) \S+ BBS.*>\r?$` on the last line, tolerant of customised text. [SRC]
- **Before every prompt** of a user that has unread personal mail, `aff_new_message()` first prints `texte(T_MES+10)`: `$WYou have $0 new (unread) message(s).$W$W` (i.e. `\rYou have 3 new (unread) message(s).\r\r`) – this appears again before **every** prompt until the mail is read. [SRC: `trait.c: aff_new_message()`, only if `ncur->nbnew` != 0 and the user is not "MODEM"]
- The prompt text is **sysop-configurable** (language file `T_MBL+0..2`), and the BBS callsign `$O` is `callsign =` from `fbb.conf` (hierarchical part cut). `ssid = 1` in the sample config is the SSID of the BBS (user connects to `CALL-1`). [SRC: `conf/fbb.conf.sample`]
- Other prompts that do **not** end in CR: paging `ENTER = continue, A = Abort, N = Next, C = remove paging -->`, list paging `ENTER = continue, A = Abort, R/V # = Read message # ->`, `Please enter your first name :`, `Create it (Y/N) ?` … Your reader must also recognise "output stopped, waiting" by idle time or by these strings.

### Default new-user settings [SRC: `trait.c: init_info()`, `fbb.conf.sample`]
`frec->flags = def_mask` (sample `mask = 3616` = Pagination 32 + Unproto 512 + New-list 1024 + PMS 2048 -> **normal mode, paging ON, `nbl = 20` lines, list new messages at logon ON**), `lang = s_langue(call)` (by prefix via `langue.sys`), `lastmes = nomess - 20` (first `L` lists roughly the last 20 messages).

---

## 2. First-time / new-user dialog [SRC: `trait.c: accueil/dde_prenom`, `nomenc.c: saisie_infos`]

If the callsign is unknown: record created automatically (`nouveau()` -> `init_info`), `T_MES+9` is printed (`$WThis is your first contact with this BBS.$W`). Data may be pre-filled from WP (`maj_with_wp()`) – then fewer or no questions.

Behaviour depends on `fbb.conf` `askinfo` (`info_ok`) [SRC `init_srv.c:455`]:

**A) `askinfo = OK` (sample default): interactive, blocking questions.** Order and exact texts (English):

```
T_MBL+9  : Please enter your first name :          (no CR at end of prompt)
T_NOM+8  : City (without ZIP code !)    :
T_MBL+53 : Please enter your HomeBBS    :
T_MBL+54 : Please enter your ZIP code   :
T_QST+2  : Thank you ...$W                       (after all four are filled)
```
- Each prompt is repeated until the answer starts with a printable char (`ISGRAPH(*indd)`); an empty line just re-prompts. Name: max 12 chars, spaces -> `-`. QTH (city): max 30 chars. ZIP: max 8, spaces -> `-`.
- Order of evaluation after each answer: first name empty -> ask name; else QTH empty -> ask QTH; else home BBS empty -> ask HomeBBS; else ZIP empty -> ask ZIP; else done (`Thank you ...`, then `finentete()` and the normal prompt).
- **HomeBBS check:** the answer is upper-cased, cut at `.` and `-`, and must be a callsign **already known in the BBS user database** (`find()`); otherwise `*** Error : The callsign is missing.` (T_ERR+7) is printed and the prompt repeats. Answer format: just the callsign, e.g. `OE2XZR`; a full hierarchical address (`OE2XZR.#SBG.AUT.EU`) is accepted if the first part is known (`extend_bbs()` expands it). Inference: giving your **own** callsign works because `nouveau()` has just inserted it into the user table [UNCERTAIN].
- No password is asked at any point.

**B) `askinfo` off:** no blocking dialog; `dde_prenom()` just prints hints for missing fields and continues to the prompt:
```
Please enter your name, like this          : N (your first name).$W
Please enter your QTH (not ZIP), like this : NQ (QTH).$W
Please enter your HOME BBS, like this      : NH (HomeBBS).$W
Please enter your ZIP code, like this      : NZ (ZIP code).$W
```
and the user can later set them with commands `N <name>`, `NQ <qth>`, `NH <homebbs>`, `NZ <zip>` (`mbl_user.c: mbl_name`).

**Password over RF?** No. Normal users are never asked for a password on AX.25. Only the sysop-elevation command `SYS` triggers a challenge (`mbl_passwd()` -> `snd_passwd()`, 5 numbers from `passwd.sys`, answered with `Ok`), and an optional external `c_filter` program may print arbitrary text at connect (`accept_cnx()`). [SRC / UNCERTAIN for c_filter]

---

## 3. Listing

### Dispatcher [SRC: `mbl_menu.c: menu_mbl`, `mbl_list.c: mbl_lx / cmd_list`]
Commands are case-insensitive (`toupper`). The first non-blank char selects the command; `L` -> `mbl_list()`. `cmd_list()` handles the sub-letter(s) (several can be combined, e.g. `LB L 5`? – only via `&L` chaining; do not rely on it). All matches below are verified in `cmd_list()`.

| Command | Meaning (source) |
|---|---|
| `L` (alone) | list messages **newer than the user's `lastmes`** (`debut = finf.lastmes+1`), newest first. `lastmes` is only written at logoff (`sortie()`: `finf.lastmes = l_mess`), so repeating `L` in one session lists the same set. |
| `LL n` | last n messages (`recliste.last = n`; `LL` without number = 1; `LL` needs a space before the number, else `*** Error : You forgot a space after the command.`) |
| `L n-m`, `L n-`, `L n` | range by number (`L 100-`, `L 100-200`; a single number lists just that one). Numbers < 1000 are multiplied by `finf.on_base*1000` (`ON` option, default base 0 = no change). |
| `LR [..]` | reverse order (oldest first), `LR 1-100`. |
| `LM` | all messages **to you** (`list_mine('M')` -> `list_messages(0,...)`); excludes status `H` and `A`; newest first. |
| `LN` | **new (unread, status N) messages to you**; if none: T_MBL+4. |
| `LU` | unread personal messages to/from you (type P, status N) |
| `LB` | only bulletins (`recliste.type='B'`); `LP` personal, `LT` NTS |
| `L> CALL` | To-field filter (up to 6 chars, wildcards via `strmatch`) |
| `L< CALL` | From-field filter |
| `L@ BBS` | route/@BBS filter; **`L@` without argument = messages with no @BBS (local)** |
| `LS text` | title substring (up to 17 chars, wrapped in `*...*`) |
| `LY/LF/LK/LA/LX/L$` | status filters Y read, F forwarded, K killed, A archived, X, $ |
| `LD< YYMMDD`, `LD> YYMMDD` | date filters |
| `LC ...` | sets/shows a **persistent To-field filter** (see below) |

**Dangerous side effect:** `init_recliste()` copies the user's `finf.filtre` (set by `LC xxx`) into the To-filter of *every* list command except LM/LN. A user who once typed `LC DX` then only sees `DX` bulletins. The header shows it as `[LC-choice: DX]`; the empty-result text shows it as `message choice: DX`. To reset: `LC *` (answers `=> *`). `LC ?` or `LC ;` lists categories with counts (`"%-6s %d          "` cut to 13 chars, 6 per row). [SRC `mbl_lc.c`]

Argument errors: non-numeric where number expected -> `*** Error : Only numeric values are allowed.` (T_ERR+3). Unknown sub-letter -> `*** Error : [L<x>] is not a valid command.` (via `cmd_err`).

### Header line [SRC english.txt T_MBL+36]
```
$WMsg#   TSLD  Size To    @Route  From   Date/Time Subject  [LC-choice: $l]$W
```
Rendered (starts with a CR, i.e. an empty line first unless already at line start):
```
\rMsg#   TSLD  Size To    @Route  From   Date/Time Subject  [LC-choice: *]\r
```

### Line format [SRC english.txt T_MBL+37, `aff_status()` in `aff_stat.c`]
Text template: `$M $t$s$r%r $n $G$0 $P $i $1$W`
which expands to the C-equivalent

```c
// $M="%-6ld" $t=type $s=status $r='L'|' ' %r='D'|' ' $n="%5ld" $G="%-6s" $0="@%-6s" or 7 spaces  $P="%-6s" $i="%02d%02d/%02d%02d" $1=title
"%-6ld %c%c%c%c %5ld %-6s%s %-6s %02d%02d/%02d%02d %s\r"
```
(`$0` is built in `aff_status()`: `sprintf(varx[0], "@%-6s", bbs_via(ligne->bbsv))` or `strcpy(varx[0], "       ")` when there is no route; title through `ltitre()`; **the whole rendered line is truncated to 79 visible chars + `\r`**: `if (strlen(ptr) > 80) { ptr[79]='\r'; ptr[80]='\0'; }`.) Column positions (0-based): number 0-5, space 6, type 7, status 8, `L` flag 9, `D` flag 10, space 11, size 12-16, space 17, To 18-23, `@Route` 24-30 (`@` + 6 chars or blanks), space 31, From 32-37, space 38, date/time 39-47 (`MMDD/HHMM`, **receive** date, not the sender's date, local server time), space 48, title from col 49 (max about 30 visible chars). Example (illustrative, derived from the template, not a capture):
```
Msg#   TSLD  Size To    @Route  From   Date/Time Subject  [LC-choice: *]
12345  PNL    345 OE2WAO        DL1ABC 1209/1234 Hello Mike
12344  B L   1204 ALL    @EU    F6ABC  1209/1130 Test bulletin
```
Whitespace is not guaranteed to be single (fields are padded); split with a regex such as
`^(\d+)\s+([A-Z])([A-Z$])([L ])([D ])\s+(\d+)\s+(\S+)\s+(?:@(\S+)\s+)?(\S+)\s+(\d{4}/\d{4})\s+(.*)$`. Beware: the `@Route` field is optional (7 blanks) so the regex needs an optional group; route field may contain up to 6 chars but a hierarchical route is cut to `bbs_via()` form.

Columns **TSLD**: [SRC `variable.c`, `english.hlp`]
- **T** = type: `P` personal, `B` bulletin, `T` NTS traffic, `A` acknowledgement (hidden from non-sysops), `E`(?) other.
- **S** = status: `N` new/unread, `Y` read, `F` forwarded, `$` bulletin waiting to be forwarded, `K` killed, `A` archived, `H` held, `X` forwarding refused/expired. (letters from `english.hlp` + code; exact full semantics partly [DOC].)
- **L** = `L` if `*ptmes->bbsf == '\0'` i.e. the message was entered locally (not received by forwarding); a space if it arrived via BBS forwarding (`$r` in `variable()`).
- **D** = `D` if the message is binary (`%r`: `ptmes->bin`), else blank. (In `english.txt` the header label is `TSLD`; the 3rd char "L" matches `$r`, the 4th "D" = `%r`.)

Order: **newest first** (descending numbers) for `L`, `LM`, `LN`, `LB`...; ascending only with `LR`. [SRC: `mbl_bloc_liste` walks `last_dir()` backwards; `list_messages` iterates blocks from the end.]

### Nothing found [SRC]
```
T_MBL+3: There are no such messages (message choice: $l).$W     (L, LL, LM, LB, ranges...)
T_MBL+4: There are no new messages for you.$W                   (LN only)
```
e.g. `There are no such messages (message choice: *).\r` followed by the prompt. (If nothing matches in a plain `L`, `mbl_bloc_liste` prints T_MBL+3 only when no header was printed yet: `if ((retour) && (pvoie->temp1)) texte(T_MBL+3)`.)

### Paging inside a list [SRC `mbl_list.c: mbl_list case 2`, `english.txt` T_QST+6]
When `lignes` (= `finf.nbl - 1`, i.e. 19 for default 20) lines have been printed and paging is on, the BBS prints (no CR):
```
ENTER = continue, A = Abort, R/V # = Read message # ->
```
and expects one line: empty (CR) = next page; `A` = abort (back to normal prompt); `R n [n...]` or `V n` = read those messages (then the prompt `ENTER = continue...` returns). Anything else = continue. **The page prompt is also printed when the page filled exactly at the end of the list.** Turn paging off (section 9) to avoid this.

---

## 4. Reading [SRC: `mbl_read.c`]

Commands: `R n [m ...]` (several numbers separated by space), `R n-m`, `R n-`, `RM` (read all mine), `RN` (all new to me), `RU`, `R> CALL`, `R< CALL`, `RL n`, `RS text`; `V n` / `VM` / `VN` = same but **verbose** (includes the `R:` routing header lines); `V` alone = `Software F6FBB V7.05f (...) - N active messages - Last message is #L` (T_MBL+8, useful for getting the highest message number, see 11).

Format of one message (non-verbose), from `entete_mess()` + `read_mess()` + `end_read_mess()`:

```
T_MBL+35: From        : %P$WTo          : %G$0$WType/Status : $t$s$WDate/Time   : $j-$a $K$WBID (MID)   : $R$W
T_MBL+38: Message #   : %M$WSubject     : $S$W$W(This message has been read %C times so far in this BBS).$W$W
<body, with all leading "R:..." lines stripped unless V>
T_MBL+33: $W         --- End of message#: %M from %P to %G ---$W$W
```
Rendered:
```
From        : DL1ABC\r
To          : OE2WAO  @F6ABC   \r          <- `$0` = "@%-6s  " (route) or empty
Type/Status : PN\r
Date/Time   : 09-Dec-26 12:34\r
BID (MID)   : 1234_F6FBB\r
Message #   : 12345 \r
Subject     : Hello Mike\r
\r
(This message has been read 0 times so far in this BBS).\r
\r
<body lines, CR separated>
\r
         --- End of message#: 12345 from DL1ABC to OE2WAO ---\r
\r
```
Notes [SRC]:
- `$a` is the **current** 2-digit year (annee_mbl(time(NULL)) in `variable()`), not the message year – the date line is cosmetically wrong around new year; `$K` is the receive time.
- `cr_cond()` is called before the end marker, so if the body did not end with CR a line break is inserted. The **end marker line** is the reliable terminator: regex `^\s+--- End of message#: (\d+) from (\S+) to (\S+) ---$` (note `%M` there is `%ld`, no padding; `$M` in headers is padded `%-6ld`). Language dependent (French file has its own wording).
- The body is the stored message; lines starting `R:` are the BBS routing headers (`R:yymmdd/hhmmz @:CALL.HIER #:nr [QTH] $:BID`), removed by `supp_header()` for `R`, kept for `V`. Message text bytes are sent as stored ("\n" -> CR). Binary/compressed messages can contain `/AB`-lines etc.
- Reading a personal message addressed to you sets status `N` -> `Y` and decrements the new count (`ch_record(...,'Y')`), and increments `nblu` (the `%C` counter).
- **Non-existent / not allowed message:** `texte(T_ERR+10)` = `*** Error : Message #%M does not exist.$W`. **Quirk:** `%M` expands `ptmes->numero`, which is *not* set to the requested number in the `R n` path (`ch_record()` fills a static record), so the number shown can be stale (previous message, or 0). Match on the text `does not exist`, do not rely on the number. Same text for messages you may not read (`droit_ok(...,1)` false, e.g. someone else's private mail) – no separate "not allowed" message. [SRC]
- `RM`/`RN` with nothing: `There are no such messages (message choice: *).` / `There are no new messages for you.`
- `R` with no argument -> `*** Error : [R] is not a valid command.` (non-verbose path: `error=1`).
- Output pauses under paging (`ENTER = continue, A = Abort, N = Next, C = remove paging -->`, see 9) every 19 lines when paging is on.

---

## 5. Killing [SRC: `mbl_kill.c`]

Commands: `K n [m ...]` (several numbers allowed), `KM` (kill all **read** personal messages to you). Also `K< CALL`, `K> CALL`, `K@`, `KF` (only for users with the SUPMES right = sysop), and `KK..` (archive instead of kill; sysop).

Texts:
```
success   T_MBL+7  : Message #%M has been killed.$W
no rights T_ERR+12 : *** Error : You cannot kill message #%M.$W
not exist T_ERR+10 : *** Error : Message #%M does not exist.$W
none (KM) T_MBL+3  : There are no such messages (message choice: *).$W
```
Behaviour [SRC `mbl_kx`, `supp_nomess`, `kill_mine`]:
- `K n` calls `supp_nomess(no, archive + 0x80)`: kill is allowed if the message is **to you** or **from you** (and `K n` explicitly allows killing even *unread* messages, `kill_new`). Result 1 -> `Message #%M has been killed.`; 2 (no such number, or already killed) -> `*** Error : Message #%M does not exist.`; 3 (not yours) -> `*** Error : You cannot kill message #%M.` One reply line per number.
- `KM` (`kill_mine`) only kills messages with status other than `N` (unread ones print `*** Error : You cannot kill message #nnn.` for each unread one!) and not `H`; it iterates all your personal mail and prints `Message #n has been killed.` per message (here `*ptmes = bul` is set, so the number is correct).
- **Quirk (verify against a live BBS):** in the `K n` path `%M` is again `ptmes->numero`, which is not updated by `supp_nomess()`, so the confirmation number may be stale. Count confirmations rather than parsing the number. [SRC: observation from code; [UNCERTAIN] how it looks in the field]
- `K` without number: `*** Error : [K] is not a valid command.` (`error=1`, `cmd_err`). `K` with no space (`K123`) also falls through to this error.
- A killed message disappears from normal listings; the sysop's purge routine removes it later. For bulletins (type B) you can only kill your own ones.

---

## 6. Sending [SRC: `forward.c: rcv_fwd()`, `fwdovl6.c: scan_com_fwd()/rcv_titre()`, `fwdutil.c: get_mess_fwd()`, `fwdovl1.c: test_forward()`]

### Command line
```
S[type] CALL [@ ROUTE] [< FROM] [$BID]
```
- `type` = `P` private, `B` bulletin, `T` NTS; also `SR n` reply, `SC n CALL` copy. No type char (`S CALL`): auto = `P` if CALL is a known user/server, else `B`. After the type letter a **space is mandatory** (`*** Error : You forgot a space after the command.`).
- `To` max **6** chars, upper-cased, no `.`; `@ROUTE` max 31 chars (`CALL.HIERARCHY` form, e.g. `OE2XZR.#SBG.AUT.EU`; `@` and `AT` accepted, `ST X @ NTSxx`), `< FROM` only accepted for BBS-flag users (otherwise `*** Error : The character < is not allowed here.`), `$BID` max 12 chars (a user-supplied BID needs `is_bid`). Any other trailing char -> `*** Error : The character $0 is not allowed here.$W` (`$0` = the char).
- Errors on this line [SRC]:
```
T_ERR+2  : *** Error : You forgot a space after the command.$W
T_ERR+6  : *** Error : The 'To' field is missing.$W
T_ERR+9  : *** Error : The character $0 is not allowed here.$W
T_ERR+16 : *** Error : The field $0 is too long.$W
T_ERR+17 : *** Error : The address for $0 is incorrect.$W
T_MBL+21 : Message for %G has been cancelled (message has no title).$W      (also when a private mail targets an unreachable route in a "group-route" case)
T_MBL+49 : We have no forwarding route for %A. SYSOP will be advised.$W    (warning only, mail is still stored)
T_MBL+41 : Routing (from $0) to $v.$W                                      (informational, route rewritten from the WP/home-BBS data)
T_MBL+56 : WP has no routing to %G. Press ENTER to abort and re-address.$W
```
  (`Disk full` is `*** Disk full !` literal.) After most of these errors the BBS returns to the normal prompt. Read-only users may only send to SYSOP (`Message to SYSOP only !`).

### Dialog (successful path) [SRC `rcv_fwd` case 0 -> 1 -> 2]
```
C> SP OE2WAO @ OE2XZR.#SBG.AUT.EU
B< Enter the title for this message to OE2WAO   : \r            (T_MBL+5, ends with " : " + CR; %G is "%s" unpadded)
C> Test mail\r                                                  (title max 60 chars; empty title => "Message for %G has been cancelled (message has no title).")
B< Enter the text for this message, end with Ctrl-Z or /EX on a blank line) : \r    (T_MBL+6, unbalanced ")" is in the original)
C> line1\r line2\r ... 
C> /EX\r                       (or a line starting with Ctrl-Z 0x1A)
B< <confirmation line> + prompt
```
Exact prompt strings:
```
T_MBL+5: Enter the title for this message to %G : $W
T_MBL+6: Enter the text for this message, end with Ctrl-Z or /EX on a blank line) : $W
```
**There is no way to put the title on the command line**; it is always asked separately (`rcv_titre()` reads the next line, max 60 chars `MAX_TITRE`).

### Terminators [SRC `get_mess_fwd()`]
At the **start of a line** (the code only checks the first 3 characters of each line):
- first char `0x1A` (Ctrl-Z) -> end and store (also accepted at the end of a line: a `\32` inside a line is converted to `\r\32`)
- `/EX` (case-insensitive; **any line starting with `/EX` ends the message**, e.g. `/EXAMPLE`, so escape such lines) -> end and store
- `/AB` (case-insensitive) -> abort: prints `Message for %G has been cancelled (message has no title).` (T_MBL+21) and discards
- `/AC` anywhere at line start before the end marks "acknowledge request" (BBS sends an `ACK:` mail back to the sender when delivered)
- Note: the text is stored with `\r` -> `\n`. Lines starting with `R:` at the beginning of the text are interpreted as routing headers (`analyse_header`) – avoid beginning a message body with `R:` lines.
- Max size: no explicit limit in this code path beyond the BBS disk (`is_room()`); `fbb.conf` may limit.

### Confirmation [SRC `test_forward(1)` in `fwdovl1.c` + `put_mess_fwd()`]
After the terminator the BBS stores the message (`next_num()` assigns the number), then prints, on one line:

```
T_MBL+40 : Message # %M is sent @                    <- only if there is a forwarding route (fwd_ok)
 <BBS1>[ <BBS2>...]  (sorted list of next-hop BBSs, each prefixed by a space, via out_bbs(); " ??????  " if none known)
"Mid: $R  "   (type P)   or   "Bid: $R  "   (other types)    <- literal, always when a BID was assigned
T_MBL+48 : Size: %n bytes$W
```
Rendered examples (derived from code, not captured):
```
Message # 12346 is sent @ OE2XZR  Mid: 12346_F6FBB  Size: 345 bytes\r      (routed message)
Mid: 12346_F6FBB  Size: 345 bytes\r                                           (local message, no route)
```
- BID/MID format: `static char *BID_STRING = "%ld_%s"` (`fwdovl1.c:34`) with `num = numero % 0x10000L` and `mycall`: `<number mod 65536>_<BBSCALL>`, e.g. `12346_F6FBB`. With `std_header & 1024` the alternate string `ALT_STRING` is used. [SRC]
- Hold: if the sysop's M-FILTER or user flag puts it on hold: `Message accepted and held for sysop revision prior to release.` (T_MBL+59) instead of the above.
- Duplicate (BID already known): `N - BID$W` (T_MBL+45, "N - BID") and no storing.
- **The message number is in the `Message # %M is sent @` text only when routed**; for purely local messages (no route) the confirmation has no number at all (only the `Mid:`/`Bid:` which contains `num % 65536`). To get the real number afterwards: `V` (last message number) or `L 1`/`LL 1` / `LM`. [SRC; implication UNCERTAIN until tested]
- After the confirmation: normal prompt (`retour_menu`).

### Other
- `SP SYSOP` -> goes to the sysop mailbox; `ST` = NTS; `SB ALL @ WW`; `SR n` (reply, prints `Your reply will be sent to %G @$v`), `SC n CALL` (copy).

---

## 7. Bulletins [SRC / DOC]

- New bulletins since the last session: **`L`** (plain) lists *all types* since `lastmes`; combined listing only bulletins: `LB` (all bulletins, optionally ranged: `LB`, but sub-commands cannot be mixed except through `&L` chaining; use `LB` + the range from a previous `L` or rely on `L n-` after reading `V` to get the last number). Use `L> <CATEGORY>` for one category (`L> ALL`, `L> DX`). There is no "new since last time" per category except through `lastmes`/ranges. Chaining: `cmd_list()` is re-entered for `&L` separators in `mbl_lx` (`LB &L ...` – rarely documented) [UNCERTAIN].
- **Per-user category selection**: `LC <name>` (see section 3): persistent To-filter stored in user record (`finf.filtre`) that is silently applied to every list/read-by-list command (not to LM/LN). `LC *` clears. `LC ?`/`LC ;` shows the categories present with their counts.
- **Themes** (optional sysop feature): `TH` enters a themes zone (`themes.c`, `conf/themes.sys`): commands `H` (themes), `L` (list messages of current theme), `R n`, `B`/`F`/`Q` exit; prompts `Msg#     Dim  To     From   Title      (Theme:%T)` and `%T - %t bulletins (B,F,H,L,R/V #) :` [SRC english.txt last lines]. Not useful for automation unless the sysop uses it.
- Status for bulletins in the TSLD column: `B` type, status `N` is **not** tracked per user for bulletins (personal status N/Y only applies to type P/A addressed to you); use number ranges (`L <last+1>-`) to detect new bulletins. [SRC: `ch_record` only decrements `nbnew` for types P/A]

---

## 8. Disconnect [SRC `mbl_menu.c`, `mbl_opt.c: bye()`]

```c
int bye (void) { sup_ln (indd); return ((strcmpi (indd, "YE") == 0) || (!ISGRAPH (*indd))); }
```
- `B` and `BYE` (any case) disconnect (`sortie()`: writes `lastmes`, sets `deconnect`). `B xyz` -> `*** Error : [B] is not a valid command.` (error branch -> `cmd_err`).
- **`Q` is NOT a command in BBS mode** (no `case 'Q'` in `menu_mbl`; `Q` exists only in the server/menu `choix()`), `QUIT`/`EXIT` also unknown. The shipped help says `B : Bye (disconnect)`. [SRC]
- **No goodbye text** is printed by this code version (`T_MES+12` "Bye, ... welcome back" is defined in the text file but has no caller in the 7.05f sources – grep over all `src/*.c`); the BBS flushes the output and sends an AX.25 DISC. So a client should treat the link disconnect as the end. [SRC; behaviour on the wire after the flush UNCERTAIN]
- A broken link (not `B`) does **not** update `lastmes` (documented in `english.hlp`, B command: "If for some reason you are disconnected, this last listed parameter is not changed").
- Idle: BBS has a timeout (`T_ERR+31` = `*** Timeout !!$W`, then disconnect; `fbb.conf` `timeout`). After `MAX_ERR = 20` errors (`pvoie->nb_err`), `cmd_err()` disconnects.

---

## 9. Line endings, paging, switching paging off

- **BBS->client:** CR only (see section 0). **client->BBS:** end every line with CR (`\r`). For message text also CR. Do not send LF.
- Input line limit: `limite_commande()` cuts commands to 80 chars.
- **Generic output paging** (all text, not only lists): after `finf.nbl - 1` output lines (default `nbl = 20` -> 19 lines) the BBS emits **without CR**:
```
T_QST+0: ENTER = continue, A = Abort, N = Next, C = remove paging -->
```
   [SRC `tncio.c: outbuf/clear_marque`, `prog_more()` in `serv.c`]. Responses (a line consisting of one character + CR, accepted only while output is pending; `tncio.c: inputs`):
   - empty line = next page; `A` = abort output (BBS prints `$WOutput aborted !!$W$W` = `\rOutput aborted !!\r\r`, T_QST+3, then the prompt); `N` = next/skip to next marked block; `C` = continue without paging (only honoured when `aut_nc` is set, i.e. while in R/L output).
   - **Caution:** a command that is literally one letter `A`/`C`/`N` sent while output is still queued is interpreted as this paging answer, not as a command.
- **Switching paging off permanently** [SRC `mbl_opt.c: mbl_options` case 'P', `english.hlp`]:
   - `OP` (no argument) **toggles** paging (flag `F_PAG`, stored in the user record). Reply when switched off: `OP: You will now have no paging.` (T_MBL+22); when switched on: `OP: You will now have $p lines per page.` (T_MBL+23), e.g. `OP: You will now have 20 lines per page.`
   - `OP n` **switches ON** with n lines per page; `n` is clamped to **4..100** (`if (nb < 4) nb = 4; if (nb > 100) nb = 100;`). **`OP 0` does NOT disable paging – it sets 4 lines/page.** There is no numeric "off" value.
   - So the safe sequence: send `O` (no argument) and read the answer: if it contains `lines per page` (T_MBL+23 pattern) send `OP` once more and expect `no paging` (T_MBL+22); if it already says `no paging` do nothing. With default flags (mask 3616) paging is ON, so one `OP` is normally needed. The setting is persistent (written to the user database when not read-only).
- Status display (`O` without argument), in this order [SRC]:
```
OP: You will now have no paging.            | OP: You will now have 20 lines per page.
(OR: Access to all personal messages in the BBS : Yes|No    <- only for users with CONSMES right)
OM: Show list of new messages at logon         : Yes|No
OL: The mailbox will now use English language.            <- texte(2), tells the CURRENT LANGUAGE
ON: 'Base number' is now 0. All message numbers will use this as a base.
```
- Other options: `OM` toggles the new-message list at logon; `OL` lists languages `Available languages:` then `( 1):English   ( 2):Francais ...` (4 per line, format `($0):$1`, `%2d` / `%-10s`), `OL n` selects (reply = `OL: The mailbox will now use <lang> language.`, error `*** Error : Unknown language.`); `ON n` sets base number.
- Expert/Normal: `X` toggles (`$WYou are now in 'Expert mode'.$W$W` / `$WYou are now in 'Normal mode'.$W$W`). Expert changes only the **prompt** (`F6FBB BBS>` vs `... BBS (H for help) >`) and the welcome text (shorter, `T_MES+1`); it does not change command syntax. Persistent in the user record.

---

## 10. Unknown command / error format [SRC `mblutil.c: cmd_err()`, `trait.c: defaut()`]

```c
void cmd_err (char *ptri) {   // copies up to 40 graphic chars of the first word into $0
    ...
    texte (T_ERR + 1);        // *** Error : [$0] is not a valid command.$W
    if ((FOR (pvoie->mode)) || (++pvoie->nb_err == MAX_ERR)) pvoie->deconnect = 6;  // 20th error => disconnect
    else retour_menu (pvoie->niv1);  // reprint prompt
}
```
```
T_ERR+1: *** Error : [$0] is not a valid command.$W
```
Rendered: `*** Error : [FOO] is not a valid command.\r` followed by the prompt (and the "You have N new..." notice if applicable). `$0` is the first word *as typed* (not upper-cased), cut at the first blank; for parse errors inside a known command the word shown is the command word (e.g. `[L<x>]` or `[K]`).
Generic list of error texts (`english.txt` T_ERR+0..31): all start with `*** Error :` or `*** Sorry,`, all end with CR; useful regex `^\*\*\* (Error|Sorry)`. `T_ERR+0` = `*** Error : Your answer is incorrect.` (bad yes/no or bad numeric code).
Also: `?`/`H [cmd]` = help text from `LANG/<lang>.HLP` (free text per command; `H` alone -> help topics). `Y` YAPP, `U` upload, `W`/`D`/`Z` DOS-like file functions, `I [call]` WP search, `J` heard list, `T` talk to sysop, `N`/`NH`/`NQ`/`NZ` user data, `F` (return from server), `%`/`#`/`!` stats, `=`/`>` cross-connect (blocked on guest ports with read-only). Commands accepted for a **limited (guest) user** on a GUEST-flag port: only `A B F K(M) L(M/N) N O R(M/N) S T X [ * H ? ;` – everything else is `*** Error : [..] is not a valid command.` [SRC `menu_mbl` first branch; help text @@ -1].

Modes: **Normal** (default for new users) vs **Expert** (`X`): see section 9. The text for entering/leaving: T_MBL+17 / T_MBL+18.

---

## 11. How a user normally reaches FBB, and notes for automation

- **Direct connect** to the BBS callsign + SSID: the BBS callsign is `callsign =` in `fbb.conf` and the SSID `ssid = 1` in the sample, so a user connects `CALL-1` (e.g. `F6FBB-1`, local convention varies; many BBS use `-1`, `-8`, ...). On AX.25 the BBS answers on `mycall-myssid` (see `kernel.c: tst_ddebcl` using `myssid`). [SRC `fbb.conf.sample`; real-world SSIDs vary: UNCERTAIN]
- **Via a node/digipeater** (AX.25 `C CALL-1 VIA ...` or from a NET/ROM / FlexNet / LinuxNode / BPQ node: `C F6FBB-1` or the node's `BBS` command). FBB itself has **no node-style prefix**: once the link is up it sends the SID and welcome (section 1). Gateways (`G` command on the BBS) and "Assigned channels" show the same.
- **Server mode**: the BBS can also behave as a "server" (`F` toggles; `miniserv` option; `choix()` menu with C/D/N/Q/T/F/B) – not needed for mail.
- **No login/password** for ordinary users (see 2). The user's callsign is taken from the AX.25 source address; SSID of the user is ignored for identity (the user record is by base callsign `indicatif.call`; **mail addressed to `CALL` reaches the user whatever SSID** is used).

### Practical recommendations for the client (derived)
1. After connect read until a prompt matching `>\r` (idle ~ 1-2 s), consuming SID, welcome, optional `LN` auto-list and `*** ... new (unread)` notices; handle the first-contact questions (2) with generic handlers for `:`-terminated prompts without CR.
2. Immediately: send `O` and parse language + paging state; send `OP` if paging is on; if language is not the one your parser knows, consider `OL <n>` (list via `OL`).
3. Use `V` to get `Last message is #N` and `N active messages`; new mail check: `LN`; read with `R n`; list new bulletins with `L <lastSeen+1>-` and `LB`; kill with `K n`; delete only after storing locally.
4. Terminate the session with `B` (or `BYE`) and treat the DISC as end; never use `Q`.
5. Avoid leaving a user filter: send `LC *` at start (answer `=> *`) before relying on `L`.
6. When sending text, send CR line ends; escape lines starting with `/EX`, `/AB`, `/AC` and Ctrl-Z; end with a line `/EX`.

### Open points to verify against a live BBS (not possible from source alone)
- Exact SID version string of the target BBS and which flags (`B`, `B1`, `X`) appear.
- Whether the target sysop customised `english.txt`/`francais.txt` (prompt text, `Assigned channels` block removed, etc.).
- Stale `%M` number in `K n` confirmation and in `R n` not-found errors (see 4/5).
- Whether the "no confirmation number for local messages" holds on your target version (6).
- Newer FBB versions (7.0.10/7.0.11, sourceforge LinFBB) may differ slightly from 7.05f (Apr 2011 text file); strings above are from the 7.05f source.

---

## 12. Deutsche Texte

### Quelle
- Debian `fbb 7.05f-2` enthält **keine** deutsche Sprachdatei (`conf/lang/` hat nur `english.*` und `francais.*`; geprüft über https://sources.debian.org/api/src/fbb/7.05f-2/conf/lang/). Der LinFBB-Quellbaum (https://sourceforge.net/p/linfbb/code/HEAD/tree/trunk/etc/lang/) ebenfalls nur Englisch/Französisch, die Download-Ordner „Language files“ (Czech, Dutch, English, Francais, Japanese) ebenso.
- Gefunden: https://sourceforge.net/projects/linfbb/files/Language%20files/Archive%20FBB%205.xx/ → `deutsch.zip` (SHA-256 `ae16ad147f709b48557a0aa8b801b4309deeb4e7fb56923614f96b5451ae033f`), darin `DEUTSCH.TXT` (CP437, CRLF, 22.03.1997). Kopf der Datei:
  ```
  #   GERMAN LANGUAGE SYSTEM MSGS FBB 5.15c
  # Translation: DL3LK,   EA4BS
  # Update:      04JUN95  Thomas, DG4FDI@DB0KLN.#RPL.DEU.EU
  # Update to FBB 7.00b
  # 22.March 1997 Mike, pio.d1mp@t-online.de
  ```
  (Ein älteres `deutsch(1).zip` von 1993 im selben Ordner wurde nicht verwendet.)
- Die Datei hat wie `english.txt` von 7.05f **287 Textzeilen** (ohne `#`-Kommentare); die Nummern unten sind daher dieselben Offsets (`T_MES`, `T_QST`, `T_ERR`, `T_MBL`, `T_NOM` aus `include/fbb_serv.h`). Zeile N = N-te Nicht-Kommentarzeile.
- **[UNCERTAIN]** Die Datei ist die Fassung eines einzelnen Sysops (Begrüßung T_MES+2 enthält fest „in Neubrandenburg“). Deutsche Boxen im Feld nutzen vermutlich davon abgeleitete, angepasste Fassungen. Die Erkennung in hamterm stützt sich deshalb auf mehrere feste Textteile, nicht auf eine ganze Zeile.

### Texte (Zeile, Offset, exakt aus `DEUTSCH.TXT`)
```
  1         Deutsch
  6         JanFebMarAprMaiJunJulAugSepOktNovDez        (Monatsnamen für $j)
 12 T_MES+1 $WNeue Nachrichten von #$Z bis #$L.$W$WHallo $I auf Kanal $=, zuletzt am $x $Y Uhr.$W$W
 13 T_MES+2 $WBBS $O in Neubrandenburg - $* Benutzer $W$N aktive Nachrichten - neue Nachrichten von #$Z bis #$L .$W$WHallo $I auf Kanal $=, P$!:$m am $d $H Uhr,$Wzuletzt am $x $Y Uhr.$W$W
 20 T_MES+9 $WDas ist die 1. Verbindung mit diesem System.$WBevor es weitergeht, bitte die Fragen beantworten. DANKE !$W$W
 21 T_MES+10 $W$0 neue Nachricht(en) fuer Dich, $I. (LN=Listen,RN=Lesen)$W
 22 T_MES+11 $W$0 gelesene Nachr. fuer Dich sind noch nicht geloescht, $I. (KM=Loeschen)$W
 25 T_QST+0 (A)bbruch, (N)aechste Nachricht, (C)=kein Seitenstop, (Return)=weiter -->
 31 T_QST+6 $W(A)=Abbruch, (R)=Lesen, (Return)=weiter -->
 32 T_ERR+0 *** Fehler : Unzulaessige Eingabe.$W
 33 T_ERR+1 *** Fehler : Befehl $0 unbekannt oder Argument fehlt.$W
 42 T_ERR+10 *** Fehler : Nachricht #%M existiert nicht.$W
 44 T_ERR+12 *** Fehler : Nachricht #%M kann nicht geloescht werden.$W
 45 T_ERR+13 *** Fehler : Nachricht #%M existiert nicht.$W
 63 T_ERR+31 *** Zeitueberschreitung !!$W
 64 T_MBL+0 $W($*) $O BBS>$W
 65 T_MBL+1 $W($*) $O BBS (B,H,KM,LM,O,RM,S,T, ?=Hilfe) >$W
 66 T_MBL+2 $W($*) Ok $I de $O BBS (?=Hilfe) >$W
 67 T_MBL+3 $WHier sind nicht solche Nachrichten (Anwahl: LC $l).$W
 68 T_MBL+4 $WEs gibt keine neuen Nachrichten fuer Dich, $I.$W
 69 T_MBL+5 Titel der Nachricht an %G : $W
 70 T_MBL+6 Text eingeben ... (Ende mit /EX oder Ctrl-Z) : $W
 71 T_MBL+7 $WNachricht #%M wurde geloescht.$W
 72 T_MBL+8 $WBBS-Software FBB V$E de F6FBB.$W$N aktive Nachrichten - letzte Nachricht #$L.$W
 73 T_MBL+9 $WVorname            :
 85 T_MBL+21 $WNachricht fuer %G anulliert.$W
 86 T_MBL+22 $WOP : Kein Seitenstop.$W
 87 T_MBL+23 $WOP : Seitenstop auf $p Zeilen eingestellt.$W
 97 T_MBL+33 $W--- Ende der Nachricht #%M an %G @ %A von %P BID:$R ---$W$W
 99 T_MBL+35 $WVon        : %P$WAn         : %G$0$WTyp/Status : $t$s$WDatum/Zeit : $j $K$WBID        : $R$W
100 T_MBL+36 $WMsg#   TSLD  Byte An    @ BBS   Von    Dat./Zeit Titel  (Anwahl: LC $l)$W=====  ====  ==== ===== ======= ====== ====/==== ======$W
101 T_MBL+37 $M $t$s$r%r $n $G$0 $P $i $1$W
102 T_MBL+38 Nachricht #: %M$WTitel      : $S$W
103 T_MBL+39 BID (MID)  : $R$W
104 T_MBL+40 $WOk. Nachricht an Adresse %G @$v wird geforwardet$Wueber:
109 T_MBL+45 NO - BID$W
112 T_MBL+48 Bytes: %n$W
117 T_MBL+53 Heimat-BBS (Rufz.) :
118 T_MBL+54 PLZ (z.B. D-22382) :
123 T_MBL+59 Nachricht ist akzeptiert und wird gehalten, bis der Sysop diese freigiebt
173 T_NOM+8 QTH                :
```

### Unterschiede zum Englischen, die den Zerleger betreffen
- **Prompt:** Expertenform `($*) $O BBS>` ist gleich wie Englisch (Sprache daran nicht erkennbar); Normalform `(n) Ok <Vorname> de <BOX> BBS (?=Hilfe) >`. Davor steht ein `$W` (Leerzeile).
- **Liste:** Kopf `Msg#   TSLD  Byte An …  (Anwahl: LC $l)` plus Trennzeile aus `=`; Listenzeile identisch (T_MBL+37). LC-Filter im Kopf als `(Anwahl: LC X)` statt `[LC-choice: X]`.
- **Lesen:** Kopf mit `Von`/`An`/`Typ/Status`/`Datum/Zeit` (`$j $K`, ohne Jahr, deutsche Monatsnamen `Mai`, `Okt`, `Dez`)/`BID`, dann `Nachricht #: n`, `Titel      : …`; **keine** Zeile „read N times“ und keine Leerzeile vor dem Text. Endmarke ohne Einrückung, mit `an`, Route und BID: `--- Ende der Nachricht #n an AN @ ROUTE von VON BID:xxx ---`.
- **Senden:** Bestätigung (T_MBL+40) enthält **keine** Nachrichtennummer: `Ok. Nachricht an Adresse %G @$v wird geforwardet` / `ueber: <BBS>  Mid: <BID>  Bytes: <n>`. Ohne Route nur `Mid: <BID>  Bytes: <n>`. Die Nummer muss also danach mit `LL 1` o. ä. geholt werden.
- **Fehler:** alle beginnen mit `*** Fehler :` (statt `*** Error :`/`*** Sorry,`); unbekannter Befehl ohne eckige Klammern: `*** Fehler : Befehl XYZ unbekannt oder Argument fehlt.`
- **Löschen:** Erfolg `Nachricht #n wurde geloescht.`, verweigert `*** Fehler : Nachricht #n kann nicht geloescht werden.`, fehlt `*** Fehler : Nachricht #n existiert nicht.`

### Französisch (zum Vergleich, für die Erkennung „andere Sprache“)
Aus `conf/lang/francais.txt` (Debian 7.05f-2): T_MES+2 `$WBonjour $I, Bienvenue a $c.$WTapez ? <CR> pour avoir de l'aide.$W`, T_MBL+2 `$W$*:$O (A,B,C,D,F,G,I,J,K,L,M,N,O,P,R,S,T,U,V,W,X,Y,Z,?) >$W`, Pause T_QST+0 `<CR> Continue <A>rret <C>ontinue sans pagination <N> Message suivant ..>`.
