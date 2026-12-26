# Automatisch anmelden

Viele Mailboxen und Knoten fragen nach einem Passwort. hamterm kann für dich antworten.

## Einrichten

1. Öffne den Kontakt. Der Typ muss **[[sv_kind_Mailbox]]** oder **[[sv_kind_Digi]]** sein.
2. Suche im Abschnitt **[[lg_title]]** dein Rufzeichen. Hast du mehrere, hat jedes seine eigene Anmeldung.
3. Wähle das Verfahren, siehe unten.
4. Trage das Passwort ein.
5. Lass **[[lg_auto]]** eingeschaltet und klicke auf **[[sv_save]]**.

![Anmeldung in einem Kontakt](/shots/de/contacts-login.png)

| Verfahren | Wann |
|---|---|
| [[lg_m_password]] | Die Station fragt nach dem Passwort. **Es geht unverschlüsselt über Funk, jeder kann es mitlesen.** |
| [[lg_m_numbers]] | Die Station schickt Zahlen. hamterm antwortet mit den Zeichen, die an diesen Stellen deines Passworts stehen, versteckt zwischen anderen. Das ganze Passwort wird nie gesendet. |

Wenn du die Wahl hast, nimm die Zahlenabfrage. Welches Verfahren gilt und wie du ein Passwort bekommst, sagt dir der Betreiber der Station.

Das Feld **[[lg_user]]** bleibt meist leer.

## Passwörter ansehen und ändern

hamterm speichert Passwörter getrennt von den übrigen Kontaktdaten im geschützten Passwortspeicher. Das Auge zeigt ein Passwort an, **[[lg_change]]** und **[[lg_remove]]** gelten erst nach dem Speichern.

## SysOp-Passwort

Betreust du eine Station selbst, trage zusätzlich das **[[lg_pw_sysop]]** ein. hamterm sendet es nur, wenn du `sys` oder `priv` eingibst und die Station danach fragt.

## Mailbox hinter einem Knoten {#node}

Erreichst du die Mailbox über Knoten, antwortet hamterm nur, wenn **jeder** Knoten auf dem Weg als **[[sv_kind_Digi]]** in den Kontakten steht. Sonst könnte sich eine Station unterwegs als deine Mailbox ausgeben und das Passwort abfragen.

Beispiel: Du verbindest dich mit `OE0XBB-10` und von dort weiter zu `OE0XBB-8`. Dann brauchst du zwei Kontakte:

| Kontakt | Typ | Anmeldung |
|---|---|---|
| `OE0XBB-10` | [[sv_kind_Digi]] | keine |
| `OE0XBB-8` | [[sv_kind_Mailbox]] | mit Passwort |

## hamterm antwortet nicht?

- **Du hast schon etwas eingegeben.** Sobald du selbst eine Zeile sendest, überlässt hamterm dir die Anmeldung. Warte nach dem Verbinden auf die Abfrage.
- **Die Abfrage kam spät.** hamterm wartet 2 Minuten.
- **Falsches Rufzeichen:** Die Anmeldung gilt nur für das eigene Rufzeichen, bei dem sie eingetragen ist.
- **Ein Knoten fehlt** in den Kontakten oder hat den falschen Typ, siehe oben.
- **Zu viele Versuche:** Je Verbindung antwortet hamterm höchstens dreimal. Danach meldest du dich von Hand an oder verbindest neu.
- **Die Gegenstelle hat dich angerufen.** Bei eingehenden Verbindungen meldet sich hamterm nie automatisch an.
