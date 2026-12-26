# hamterm-Modus

Verbinden sich zwei hamterm-Stationen, schalten sie von selbst in einen eigenen Modus. Du musst dafür nichts einstellen.

![Verbindung im hamterm-Modus](/shots/de/hamterm-mode.png)

## Was er bringt

- **Schreiben und Dateien gleichzeitig:** Während eine Datei läuft, kannst du weiterschreiben. Auch Senden und Empfangen geht zugleich.
- **Weniger Funkzeit:** Texte werden vor dem Senden gepackt.
- **Fortsetzen:** Reißt eine Dateiübertragung ab, geht es beim nächsten Mal an derselben Stelle weiter.
- **Signatur:** Du siehst, ob du wirklich mit derselben Station sprichst wie beim letzten Mal.
- **Umlaute und Emojis** kommen immer richtig an.

::: info Alles bleibt mitlesbar
Packen und Signieren verstecken nichts. Das Verfahren ist [offen beschrieben](https://github.com/OE2WAO/hamterm-protokoll), jede Station kann mitlesen, und der Monitor von hamterm zeigt den Text im Klartext.
:::

::: warning Stand der Erprobung
Der Modus ist mit einer nachgebildeten Funkstrecke geprüft, auch mit Verlusten. Rückmeldungen von echten Strecken sind willkommen, am besten als [Issue auf GitHub](https://github.com/OE2WAO/hamterm/issues).
:::

## Woran du ihn erkennst

- Das Rufzeichen steht im Tab und vor dem Eingabefeld auf farbigem Grund.
- Im Verlauf steht „[[sys_hmode_on]]“.
- In der Info-Spalte steht bei **[[info_conn_mode]]** „[[info_conn_mode_active]]“. Darunter siehst du auch, wie viel das Packen spart.

Er funktioniert auch über Knoten. Verbindest du dich dort zu einer anderen Station weiter, endet er und beginnt mit der neuen, wenn auch sie hamterm verwendet.

## Ist es die richtige Station? {#signature}

Jede hamterm-Station hat einen eigenen Schlüssel. Das Schild über dem Verlauf zeigt, was hamterm über den der Gegenstelle weiß:

| Farbe | Bedeutung | Was tun? |
|---|---|---|
| grün | [[info_sec_sig_confirmed]] | nichts |
| gelb | [[info_sec_sig_unconfirmed]] | beim ersten Mal normal, bei Gelegenheit prüfen |
| rot | [[info_sec_sig_disputed]] | prüfen, siehe unten |

**So bestätigst du eine Station:**

1. Klicke auf das Schild.
2. Lest euch den Prüfcode vor, am Telefon oder persönlich. Nicht über dieselbe Verbindung, denn genau die wollt ihr ja prüfen.
3. Stimmen alle acht Gruppen überein, klicke auf **[[kw_match]]**.

**Bei Rot** meldet sich das Rufzeichen mit einem anderen Schlüssel als bisher. Oft ist der Grund harmlos: ein neuer Rechner oder eine Neuinstallation ohne den alten Schlüssel. Es kann aber auch jemand anderer das Rufzeichen verwenden. Frage nach und vergleiche den Prüfcode. Danach wählst du:

- **[[kw_add]]**: Die Station verwendet beide Rechner.
- **[[kw_replace]]**: Der alte Schlüssel gilt nicht mehr.
- **[[kw_later]]**: noch nicht entscheiden

::: tip Eigenen Schlüssel sichern
Verwendest du hamterm auf zwei Rechnern oder installierst neu, nimm deinen Schlüssel mit. Unter **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]** gibt es beim **[[st_key]]** die Knöpfe zum Exportieren und Importieren.
:::

## Stationsdaten abholen

**[[info_fetch]]** in der Info-Spalte holt Name, Standort und die übrigen Angaben, die die Gegenstelle über sich eingetragen hat, in deine Kontakte.

Umgekehrt kann jede hamterm-Station deine Angaben abholen. Lass unter **[[set_nav_callsign]]** leer, was niemand sehen soll.

## Ausschalten

**[[adv_hamterm]]** unter **[[nav_settings]] › [[set_program]] › [[set_advanced]]** schaltet ihn aus, auch während einer Verbindung. Nötig ist das nur, wenn du zu einer hamterm-Station mit AutoBIN, DIDADIT oder YAPP senden willst.

Mit Stationen, die in deinen Kontakten als Mailbox eingetragen sind, beginnt hamterm den Modus nicht.

## Inhaltsschutz für Notfälle {#emergency}

Für Not- und Katastrophenfälle kann hamterm Inhalte verschlüsseln, etwa Patientendaten. Ab Werk ist das aus.

::: danger [[emg_legal_title]]
[[emg_legal_text]]
:::

**Freischalten:** Schalte **[[emg_enable]]** unter **[[nav_settings]] › [[set_program]] › [[set_advanced]]** ein und bestätige den Hinweis. Das muss auf beiden Seiten geschehen. Solange es eingeschaltet ist, steht oben „[[emcom_title]]“.

**Verwenden:**

1. Klicke im hamterm-Modus auf das Schloss über dem Verlauf.
2. Wähle **[[enc_station]]** oder einen Gruppenschlüssel.
3. Die Gegenstelle klickt auf **[[enc_accept]]**. Ohne Antwort endet die Anfrage nach 60 Sekunden.

Geschützte Zeilen sind gekennzeichnet, auch vor dem Eingabefeld steht dann „geschützt“. Ein Klick auf das Schloss beendet den Schutz. Endet er ohne dein Zutun, sendet hamterm nichts, bis du **[[enc_plain_confirm]]** bestätigst.

Ist der Schlüssel der Gegenstelle rot, also strittig, gibt es keinen Inhaltsschutz.

**Gruppenschlüssel** sind für Notfunkgruppen gedacht: Wer den Schlüssel hat, kann die Verbindungen der Gruppe lesen. Lege ihn auf derselben Seite unter **[[gk_title]]** an und gib ihn nur persönlich weiter.

## Häufige Probleme

| Meldung | Bedeutung |
|---|---|
| [[sys_hm_no_signature]] | Die Station hat sich früher mit Signatur gemeldet, jetzt nicht. Frage nach, wenn du es dir nicht erklären kannst. |
| [[term_unverified]] | Bei dieser Zeile stimmte das Prüfzeichen nicht. Verlasse dich nicht auf ihren Inhalt. |
| [[tab_hm_ended_unverified]] | [[tab_hm_ended_unverified_tip]] |

**Der Modus schaltet sich nicht ein:** Ist er auf beiden Seiten eingeschaltet? Steht die Station versehentlich als Mailbox in deinen Kontakten?
