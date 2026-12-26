# Rubriken

Rubriken sind öffentliche Bereiche einer Mailbox, ähnlich einem schwarzen Brett. Die Beiträge werden zwischen den Mailboxen weitergegeben, jeder kann sie lesen.

## Rubrik abonnieren

1. Klicke links unten auf **[[mail_manage_boards]]**.
2. Stelle bei **[[mg_max_age]]** ein, wie weit der erste Abruf zurückreicht. Vorgabe sind 30 Tage.
3. Suche die Rubrik und schalte sie ein.

![Rubriken verwalten](/shots/de/mail-boards.png)

Die Liste holt hamterm über TCP. Hast du nur Funk, trage den Namen bei **[[mg_manual]]** ein, so wie ihn die Mailbox anzeigt, und klicke auf **[[mg_manual_add]]**.

Abonniere nur, was du wirklich liest. Über Funk kostet jede Rubrik Sendezeit. Schaltest du sie wieder aus, holt hamterm nichts Neues mehr.

## Lesen

Klicke links auf die Rubrik. Zuerst siehst du nur die Titel, den Text holt hamterm beim Öffnen.

- **[[mail_load_older]]** holt weitere Titel aus der Vergangenheit.
- Eine Zeile wie „12 Titel nicht geholt – laden“ zeigt eine Lücke. Ein Klick schließt sie.
- **[[mail_board_full]]** im Menü der rechten Maustaste holt alle Titel der Rubrik. Über Funk zeigt hamterm vorher, wie lange das etwa dauert.

Löschen entfernt einen Beitrag nur auf deinem Rechner.

## Einen Beitrag schreiben

::: warning Öffentlich
Ein Beitrag ist für alle lesbar und wird weit verteilt. Zurückholen kannst du ihn nicht.
:::

::: info Stand der Erprobung
Das Senden von Beiträgen ist noch nicht an einer echten Mailbox bestätigt. Sieh nach dem ersten Beitrag in der Mailbox nach, ob er richtig angekommen ist.
:::

1. Öffne die Rubrik und klicke auf **[[mail_new_post]]**. Zum Antworten verwendest du im geöffneten Beitrag **[[mail_reply_board]]**.
2. Prüfe **[[mail_board]]** und **[[mail_dist]]**.
3. Schreibe Betreff und Text und klicke auf **[[mail_send]]**.

Der **Verteiler** bestimmt, wie weit der Beitrag reist. Wähle ihn so klein wie sinnvoll:

| Verteiler | Reichweite |
|---|---|
| `OE` | Österreich |
| `DL` | Deutschland |
| `EU` | Europa |
| `WW` | weltweit |

hamterm schlägt den Verteiler vor, den du in dieser Rubrik zuletzt verwendet hast, sonst `OE`. Welche es in deiner Gegend noch gibt, weiß der SysOp deiner Mailbox.

**[[mail_reply_personal]]** schreibt nur dem Verfasser, nicht in die Rubrik.
