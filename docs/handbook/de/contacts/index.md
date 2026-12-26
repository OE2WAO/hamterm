# Kontakte

In den **[[nav_stations]]** speicherst du Stationen, mit denen du öfter zu tun hast: andere Funkamateure, Mailboxen und Digipeater. hamterm kennt dann ihren Namen, den besten Port und den Weg dorthin.

![Kontakte mit einem geöffneten Eintrag](/shots/de/contacts.png)

Links steht die Liste, rechts der gewählte Kontakt. Das Suchfeld findet Rufzeichen, Namen und Orte. Mit den Knöpfen darunter zeigst du nur einen Typ.

## Kontakt anlegen

1. Klicke auf **[[sv_new]]**.
2. Trage das Rufzeichen ein und wähle den Typ.
3. Fülle aus, was du weißt. Nur das Rufzeichen ist Pflicht.
4. Klicke auf **[[sv_save]]**.

Schneller geht es aus dem Terminal: **[[info_add]]** in der Info-Spalte übernimmt die Station, mit der du gerade verbunden bist, samt Pfad. Im Verlauf kannst du auch ein Rufzeichen anklicken.

### Welcher Typ? {#kind}

| Typ | Wofür | Was hamterm damit macht |
|---|---|---|
| [[sv_kind_User]] | Funkamateure | normale Verbindung, [hamterm-Modus](../terminal/hamterm-mode) möglich |
| [[sv_kind_Mailbox]] | Mailboxen | kann sich [automatisch anmelden](./login), kein hamterm-Modus |
| [[sv_kind_Digi]] | Digipeater und Knoten | kann sich automatisch anmelden. Knoten auf dem Weg zu einer Mailbox müssen diesen Typ haben. |

Mailboxen und Digis bekommen auch keine Antwort auf [Fernsteuerbefehle](../terminal/texts#remote).

### Die Felder

| Feld | Bedeutung |
|---|---|
| [[sv_f_loc]] | Daraus berechnet hamterm Entfernung und Richtung. Dein eigener Locator muss dafür auch eingetragen sein. |
| [[sv_f_port]] | Diesen Port schlägt hamterm beim Verbinden vor. |
| [[sv_f_path]] | Weg über Digipeater und Knoten. Die Schreibweise steht unter [Verbindungen](../terminal/connections#path). |
| [[sv_f_notes]] | Platz für alles andere, zum Beispiel Betriebszeiten |

Knoten, die du im Pfad einträgst, legt hamterm beim Speichern selbst als Kontakt vom Typ **[[sv_kind_Digi]]** an.

## Mit oder ohne SSID? {#ssid}

Ein Kontakt **ohne** SSID gilt für alle SSIDs der Station. `OE0BBB` passt also auch, wenn `OE0BBB-7` anruft. Für Funkamateure ist das meist richtig.

Ein Kontakt **mit** SSID gilt nur für genau diese und hat Vorrang. Das brauchst du, wenn sich unter einem Rufzeichen Verschiedenes meldet, zum Beispiel:

- `OE0XBB-8`: die Mailbox
- `OE0XBB-10`: der Digipeater

Bist du mit einer SSID verbunden, die noch keinen eigenen Kontakt hat, legt ihn **[[info_add_ssid]]** in der Info-Spalte mit denselben Daten an.

## Verbinden und bearbeiten

- **[[connect]]** oben rechts öffnet den Verbindungsdialog mit Rufzeichen, Port und Pfad des Kontakts.
- **Ändern:** Felder bearbeiten und **[[sv_save]]** klicken. Wechselst du vorher zu einem anderen Kontakt, fragt hamterm nach.
- **[[sv_show_log]]** zeigt im [Logbuch](./log) alle Verbindungen mit dieser Station.
- **[[sv_delete]]** entfernt den Kontakt samt gespeicherten Passwörtern. Die Einträge im Logbuch bleiben.

## Schlüssel der Gegenstelle {#keys}

Unter dem Formular steht, an welchem Schlüssel hamterm die Station im hamterm-Modus wiedererkennt. Bei Stationen ohne hamterm bleibt der Abschnitt leer.

| Status | Bedeutung |
|---|---|
| [[pk_status_unconfirmed]] | Der Schlüssel ist bekannt, aber ihr habt den Prüfcode noch nicht verglichen. |
| [[pk_status_confirmed]] | Ihr habt den Prüfcode verglichen. |
| [[pk_status_disputed]] | Die Station hat sich mit einem anderen Schlüssel gemeldet als bisher. |
| [[pk_status_replaced]] | alter Schlüssel, der nicht mehr gilt |

Bei einem strittigen Schlüssel vergleicht zuerst den Prüfcode. Dann entscheidest du:

- **[[pk_replace]]:** Die Station hat einen neuen Schlüssel, der alte gilt nicht mehr.
- **[[pk_add_also]]:** Beide gelten, etwa weil jemand zwei Rechner mit verschiedenen Schlüsseln benutzt.
- **[[pk_remove]]:** Der Schlüssel gehört nicht dazu.

Wie ihr den Prüfcode vergleicht, steht unter [Ist es die richtige Station?](../terminal/hamterm-mode#signature)

## Weiter

- [Automatisch anmelden](./login)
- [Logbuch](./log)
