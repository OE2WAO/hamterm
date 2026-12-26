# Mail: Überblick

Unter **[[nav_mail]]** liest und schreibst du Nachrichten deiner Mailbox, ohne deren Befehle zu kennen. hamterm holt die Mails auf deinen Rechner. Lesen und schreiben kannst du deshalb auch ohne Verbindung.

![Mail mit Posteingang und geöffneter Nachricht](/shots/de/mail.png)

| Bereich | Wozu |
|---|---|
| **[[mail_box_label]]** links oben | Postfach wählen, wenn du mehrere Rufzeichen hast |
| **[[mail_route_tcp]]** und **[[mail_route_radio]]** | Zustand der beiden Wege zur Mailbox, siehe [unten](#routes) |
| **Ordner** | [[mail_inbox]], [[mail_outbox]], [[mail_sent]], [[mail_drafts]] |
| **[[mail_boards]]** | öffentliche Beiträge, die du abonniert hast, siehe [Rubriken](./boards) |
| **Liste** in der Mitte | Nachrichten des gewählten Ordners, darüber Filter und Stand des Abgleichs |
| **Rechts** | die geöffnete Nachricht oder das Schreibfenster |

Steht hier noch „[[mail_disabled_title]]“, klicke auf **[[ml_setup]]** und folge der Anleitung unter [Mail einrichten](./setup).

## Abgleich

Beim Abgleich sendet hamterm deine Mails, holt neue und löscht in der Mailbox, was du gelöscht hast. Das geschieht von selbst in dem Abstand, den du eingestellt hast. Sofort geht es mit **[[mail_sync_now]]** über der Liste. Dort steht auch, wann zuletzt abgeglichen wurde und ob ein Fehler auftrat.

### Die Wege TCP und Funk {#routes}

| Punkt am Knopf | Bedeutung |
|---|---|
| grün gefüllt | Der letzte Abgleich lief über diesen Weg. |
| grüner Ring | eingeschaltet, zuletzt aber nicht verwendet |
| blau | Hier läuft gerade ein Abgleich. |
| orange | Der letzte Versuch ist gescheitert. Zeige mit der Maus auf den Knopf, dann siehst du den Grund. |
| kein Punkt | [[mail_route_off]] oder [[mail_route_unset]] |

Ein Klick öffnet ein Menü. Damit schaltest du den Weg ein oder aus, gleichst nur über ihn ab oder öffnest seine Einstellungen.

Sind beide Wege eingeschaltet, nimmt hamterm zuerst TCP. Nur wenn die Mailbox darüber nicht erreichbar ist, geht es über Funk weiter. Ein falsches Passwort löst diesen Wechsel nicht aus.

## Lesen

Klicke auf eine Nachricht, um sie zu öffnen. Ungelesene sind fett und haben einen Punkt.

- **[[mail_reply]]**, **[[mail_forward]]** und **[[mail_delete]]** stehen über dem Text.
- **[[mail_mark_unread]]** und **[[mail_mark_all_read]]** gelten nur in hamterm, nicht in der Mailbox.
- **[[mail_headers]]** zeigt den originalen Kopf der Mail, etwa den Weg durch das Netz.
- `Strg` + `F` sucht im Text der geöffneten Mail.
- Das Feld über der Liste filtert nach Rufzeichen und Betreff.
- Links und Rufzeichen im Text sind anklickbar.

## Löschen

| Ordner | Was gelöscht wird |
|---|---|
| [[mail_inbox]] | [[mail_confirm_inbox]] |
| [[mail_sent]], [[mail_boards]] | nur auf deinem Rechner |
| [[mail_outbox]] | Die Mail wird nicht mehr gesendet. |

## Gut zu wissen

- **In der Mailbox gelten abgeholte Mails als gelesen.** Beim Abholen über TCP markiert die Mailbox sie selbst.
- **Mails sind nicht im Backup.** Eine Sicherung enthält die Einstellungen, aber keine Nachrichten.
- **Mehrere Rufzeichen** haben getrennte Postfächer, Zugänge und Rubriken.
- **[[mail_gone]]** heißt: Die Nachricht gibt es nur noch auf deinem Rechner.

## Weiter

- [Mail einrichten](./setup): Zugang über HAMNET oder Funk
- [Schreiben und Anhänge](./compose)
- [Rubriken](./boards): öffentliche Beiträge lesen und schreiben
- [Mail über Funk](./radio): sparsam mit Funkzeit umgehen
