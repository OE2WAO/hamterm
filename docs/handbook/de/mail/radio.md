# Mail über Funk

Über Funk zählt jede Sekunde Sendezeit. hamterm holt deshalb persönliche Mails vollständig, von Rubriken aber zunächst nur die Titel. Was du davon lesen willst, holst du einzeln. Den Zugang richtest du unter [Mail einrichten](./setup#radio) ein.

## So läuft ein Abgleich ab

1. hamterm verbindet sich über den eingestellten Weg mit der Mailbox. Im Terminal öffnet sich dafür ein Tab „Mail“.
2. Es sendet deine Mails, löscht, was du gelöscht hast, und holt Neues.
3. Es meldet sich ab, und der Tab schließt sich.

Solange der Abgleich läuft, ist die Eingabe in diesem Tab gesperrt. **[[mail_radio_abort]]** beendet ihn, beim nächsten Mal geht es weiter. Nach einem Fehler bleibt der Tab offen, damit du nachlesen kannst, was passiert ist.

## Inhalte holen

Steht bei einer Nachricht „[[mail_in_box]]“, hast du bisher nur den Titel:

| Knopf | Wirkung |
|---|---|
| **[[mail_radio_fetch]]** | kommt mit dem nächsten Abgleich, ohne eigene Verbindung |
| **[[mail_radio_fetch_now]]** | verbindet sofort und holt nur diese Nachricht |
| **[[mail_fetch_cancel]]** | doch nicht holen |

Willst du mehrere lesen, merke sie alle für den nächsten Abgleich vor. Das spart den Aufbau der einzelnen Verbindungen.

### Mails mit Anhang

Solche Mails holt hamterm über Funk nie von selbst. **[[mail_radio_fetch_bin]]** fragt vorher nach, denn die Übertragung kann viele Minuten dauern. Bricht sie ab, hängt es von deinem Konto in der Mailbox ab, ob sie fortgesetzt wird: mit DIDADIT ja, mit AutoBIN nicht. Bei OpenBCM stellst du das im Terminal um:

```
ALTER BINMODE DIDADIT
```

## Mail mit Anhang senden {#send-attachment}

1. Schreibe die Mail wie gewohnt. Sie liegt dann im **[[mail_outbox]]** und wartet.
2. Öffne sie dort und klicke auf **[[mail_radio_send]]**.
3. hamterm nennt die ungefähre Funkzeit. Mit **[[mail_radio_send_now]]** gibst du sie frei.

Mehrere Dateien packt hamterm in eine ZIP-Datei, denn die Mailbox nimmt über Funk nur eine je Mail an.

Die angegebenen Zeiten gelten immer für 1200 Baud. Auf einer schnelleren Strecke geht es entsprechend flotter.

## Unterschiede je Mailbox

| | OpenBCM | BPQMail und FBB |
|---|---|---|
| Stand der Erprobung | an einer echten Mailbox gelaufen | nur gegen nachgebildete Mailboxen geprüft |
| Erster Abgleich | ungelesene Mails ganz, gelesene als Titel | nur die letzten 100 Nummern der Mailbox |
| Sprache der Mailbox | beliebig | bei FBB nur Deutsch und Englisch |

## Häufige Probleme

- **Es geht nicht weiter:** Sieh im Terminal in den Tab „Mail“. Dort steht, worauf die Mailbox wartet.
- **Der Abgleich startet nicht von selbst:** Ist auch TCP eingeschaltet und erreichbar, bleibt Funk ungenutzt. Das ist Absicht.
- **Bei FBB fehlen Rubriken:** In deinem Konto ist vermutlich ein Filter gesetzt. In der Mailbox hebt ihn `LC *` auf.
- **Eine Mail lässt sich über Funk nicht löschen:** hamterm kennt ihre Nummer in der Mailbox nicht. Lösche sie im Terminal oder gleiche einmal über TCP ab.

Klappt es dauerhaft nicht, schalte unter **[[nav_settings]] › [[set_program]] › [[set_diagnostics]]** den Mitschnitt ein und wiederhole den Abgleich. Gib den Mitschnitt nur an jemanden weiter, dem du vertraust: Er kann Passwörter und den Text deiner Mails enthalten.
