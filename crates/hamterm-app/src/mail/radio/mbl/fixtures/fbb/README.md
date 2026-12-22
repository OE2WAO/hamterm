# FBB-Fixtures (synthetisch)

Diese Dateien sind **keine Mitschnitte**. Sie sind aus den Texten der
FBB-Sprachdateien und den Formatstrings im FBB-Quelltext gebaut, wie sie in
`docs/protokolle/fbb-benutzerdialog.md` stehen:

- `en/`: `conf/lang/english.txt` aus Debian `fbb 7.05f-2` (T_MES, T_QST,
  T_ERR, T_MBL, T_NOM+8) sowie `aff_stat.c` (Listenzeile), `mbl_read.c`
  (Lesen), `fwdovl1.c: test_forward` (Bestätigung beim Senden).
- `de/`: `DEUTSCH.TXT` aus `deutsch.zip` im LinFBB-Archiv „Language files /
  Archive FBB 5.xx“ (Stand FBB 7.00b, 1997), gleiche Zeilennummern wie
  `english.txt`. Ortsname, Rufzeichen und Zahlen sind Beispielwerte.

FBB schickt nur CR als Zeilenende; hier ist es als `\n` gespeichert (so kommt
der Text dekodiert beim Profil an). Dateien mit `label|text` enthalten je
Zeile einen Einzelfall. Abschließende Leerzeichen einiger Zeilen gehören zum
Format (z. B. `@%-6s  ` im Lesekopf).
