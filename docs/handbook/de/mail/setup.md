# Mail einrichten

Du brauchst ein Benutzerkonto bei einer Mailbox, deiner **Heimat-Box**. Dorthin gibt es zwei Wege. Einer genügt, du kannst auch beide einrichten.

| Weg | Voraussetzung | Geeignet für |
|---|---|---|
| **[[ml_tcp_title]]** | Zugang zum HAMNET und eine Mailbox mit POP3, SMTP und NNTP, zum Beispiel OpenBCM | alles, auch große Rubriken und Anhänge |
| **[[ml_radio_title]]** | ein eingerichteter [Port](../ports/), über den du die Mailbox erreichst | persönliche Mails und ausgewählte Beiträge |

Öffne **[[nav_settings]] › [[set_mail]] › [[set_nav_mailboxes]]**. Hast du mehrere Rufzeichen, wähle zuerst oben das richtige.

![Einstellungen für Mail](/shots/de/mail-setup.png)

## [[ml_common]] {#common}

Meist kannst du hier alles leer lassen.

| Feld | Bedeutung |
|---|---|
| [[ml_user]] | Name deines Kontos. Leer heißt: dein Rufzeichen ohne SSID. |
| [[ml_home_bbs]] | Rufzeichen deiner Heimat-Box. Leer leitet hamterm es aus dem Host ab. Trage es ein, wenn der Host eine IP-Adresse ist oder du nur Funk verwendest. |
| [[ml_charset]] | Zeichensatz für Umlaute. Werden sie falsch angezeigt, probiere einen anderen. |

## Über TCP (HAMNET) {#tcp}

### Schritt 1: Passwort in der Mailbox setzen

Der Zugang über TCP hat ein eigenes Passwort. Verbinde dich im [Terminal](../terminal/connections) mit der Mailbox und gib bei OpenBCM ein:

```
A TTYPW deinpasswort
```

Bei anderer Mailbox-Software frage den SysOp.

::: warning Nimm ein eigenes Passwort
Das Passwort geht im Klartext durch das HAMNET und beim Setzen auch über Funk. Verwende keines, das du anderswo hast.
:::

### Schritt 2: Zugang eintragen

1. Trage bei **[[ml_host]]** den Namen oder die Adresse der Mailbox ein.
2. Lass die Ports, wie sie sind: 8110, 8025 und 8119 passen für OpenBCM. Ändere sie nur, wenn der SysOp andere nennt.
3. Gib das Passwort bei **[[ml_password]]** ein und klicke auf **[[ml_pw_save]]**.
4. Klicke auf **[[ml_check]]**. Bei Erfolg erscheint, wie viele Mails in deinem Postfach liegen.
5. Schalte **[[ml_tcp_switch]]** ein.

**[[ml_interval]]** legt fest, wie oft hamterm nachsieht: 5 bis 1440 Minuten, ab Werk 15. Mit 0 gleichst du nur von Hand ab.

Das Passwort liegt im Passwortspeicher deines Systems, nicht in den Einstellungen. Änderst du den Benutzer, musst du es neu eingeben.

## Über Funk {#radio}

::: info Stand der Erprobung
Mit OpenBCM ist der Abgleich über Funk an einer echten Mailbox gelaufen. Mit BPQMail und FBB ist er bisher nur gegen nachgebildete Mailboxen geprüft.
:::

1. Wähle den **[[ml_radio_port]]**. Er muss deinem Rufzeichen zugeordnet sein.
2. Trage bei **[[ml_radio_box]]** das Rufzeichen der Mailbox mit SSID ein, zum Beispiel `OE0XBB-8`.
3. Erreichst du sie nicht direkt, trage den Weg bei **[[ml_radio_via]]** ein. Die Schreibweise ist dieselbe wie im Terminal, siehe [Digipeater und Knoten](../terminal/connections#path).
4. Lass den **[[ml_radio_type]]** auf **[[ml_type_auto]]**. hamterm erkennt OpenBCM, BPQMail und FBB an der Begrüßung.
5. Verlangt die Mailbox eine Anmeldung, wähle bei **[[ml_radio_login]]** das Verfahren und speichere das Passwort:
   - **[[lg_m_password]]**: Die Mailbox fragt nach einem Passwort.
   - **[[lg_m_numbers]]**: Die Mailbox nennt Zahlen, hamterm antwortet mit den passenden Zeichen aus dem Passwort. So geht das Passwort nie ganz über die Luft.
6. Schalte **[[ml_radio_switch]]** ein.

| Feld | Bedeutung |
|---|---|
| [[ml_radio_interval]] | 0 für nur von Hand, sonst mindestens 10, ab Werk 30. Denke an die anderen Stationen auf der Frequenz. |
| [[ml_radio_titles]] | So viele neue Titel holt der erste Abruf einer Rubrik: 10 bis 200, ab Werk 30. |

Fragt BPQMail oder FBB beim ersten Besuch nach Name und Standort, antwortet hamterm mit deinen Angaben aus **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. Fehlen sie dort, bricht der Abgleich mit einem Hinweis ab.

## Häufige Probleme

- **Die Anmeldung über TCP scheitert:** Hast du in der Mailbox wirklich `A TTYPW` gesetzt? Das Passwort für die Anmeldung über Funk ist ein anderes.
- **Die Mailbox ist über TCP nicht erreichbar:** Besteht die Verbindung zum HAMNET? Stimmen Host und Ports?
- **Das Postfach ist gesperrt:** Ein anderes Mailprogramm ist gerade mit demselben Konto angemeldet. Schließe es.
- **„[[ml_radio_port_none]]“:** Ordne dein Rufzeichen unter **[[set_nav_callsign]]** einem Port zu.
- **Über Funk kommt keine Verbindung zustande:** Versuche es im Terminal mit demselben Rufzeichen und Weg. Klappt es dort nicht, liegt es nicht an der Mail.
