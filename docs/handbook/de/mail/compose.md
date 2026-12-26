# Schreiben und Anhänge

## Eine Mail schreiben

1. Klicke auf **[[mail_compose]]**.
2. Trage den Empfänger ein, siehe Tabelle.
3. Gib **[[mail_subject]]** und Text ein. Der Betreff darf höchstens 80 Zeichen haben.
4. Klicke auf **[[mail_send]]**.

![Neue Mail schreiben](/shots/de/mail-compose.png)

| Empfänger | Wohin |
|---|---|
| `OE0BBB` | an die Station OE0BBB in deiner Heimat-Box |
| `OE0BBB @ OE0XBB` | an OE0BBB, dessen Mailbox OE0XBB ist |

Ist TCP eingeschaltet, geht die Mail gleich hinaus. Sonst wartet sie im **[[mail_outbox]]** auf den nächsten Abgleich. Bis dahin kannst du sie dort öffnen, ändern oder verwerfen. Danach findest du sie unter **[[mail_sent]]**.

**Wie lange es dauert:** Die Mail wandert von Mailbox zu Mailbox. Je nach Strecke sind das Minuten oder Tage, und eine Lesebestätigung gibt es nicht.

### Entwürfe

**[[mail_draft_save]]** legt die Mail in **[[mail_drafts]]** ab, nur auf deinem Rechner. Angehängte Dateien merkt sich hamterm nur mit ihrem Ort. Verschiebst du sie, musst du sie neu anhängen.

### Signatur

**[[mail_signature]]** setzt deine Signatur unter den Text, die Vorschau zeigt sie gleich. Ändern kannst du sie unter [Texte und Vorlagen](../terminal/texts).

## Dateien anhängen {#attachments}

**[[mail_att_add]]** fügt Dateien hinzu, zusammen höchstens 1 MB. Das geht nur bei persönlichen Mails, nicht in Rubriken.

Halte Anhänge klein. Die Mail muss vielleicht über mehrere langsame Funkstrecken: 50 KB brauchen bei 1200 Baud rund eine Viertelstunde, und zwar auf jeder Teilstrecke. Verkleinere Bilder deshalb vorher.

Ist nur Funk eingeschaltet, geht eine Mail mit Anhang nicht von selbst hinaus, siehe [Mail über Funk](./radio#send-attachment).

### Anhänge empfangen

Mails mit Anhang erkennst du in der Liste an der Büroklammer. In der geöffneten Mail:

- **[[mail_att_save]]** legt die Datei in den Download-Ordner.
- **[[mail_att_save_as]]** fragt nach dem Ort.
- **[[mail_att_preview]]** zeigt Bilder direkt an.

Öffne Programme und Dokumente nur, wenn du dem Absender vertraust. hamterm prüft den Inhalt nicht.

## 7plus {#sevenplus}

7plus zerlegt eine Datei in Textteile, die jede Mailbox transportieren kann. Es ist das ältere Verfahren und nützlich, wenn das Programm des Empfängers keine Anhänge lesen kann.

**Senden:** Klicke auf **[[mail_7p_send]]**, wähle die Datei und den Empfänger, dann **[[mail_7p_queue]]**. Der Dialog zeigt vorher, wie viele Mails daraus werden. Jeder Teil ist eine eigene Mail. Alle Mailboxen auf dem Weg müssen 8-Bit-Zeichen unverändert weitergeben, sonst ist die Datei unbrauchbar.

**Empfangen:** Öffne einen Teil. hamterm zeigt, wie viele Teile schon da sind. **[[mail_7p_collect]]** speichert die Datei, sobald alle vorhanden sind.

## Inhaltsschutz für Notfälle

Ist er freigeschaltet, erscheint beim Schreiben **[[mail_enc_toggle]]**. Voraussetzungen, Bedienung und die rechtlichen Grenzen stehen unter [hamterm-Modus](../terminal/hamterm-mode#emergency). Bei Mail kommt dazu:

- An eine Station geht es nur, wenn du mit ihr schon einmal im hamterm-Modus verbunden warst. Dabei lernt hamterm ihren Schlüssel.
- An eine Rubrik geht es nur mit einem Gruppenschlüssel.
- Anhänge sind nicht möglich.
- Rufzeichen von Absender und Empfänger bleiben sichtbar.

## Häufige Probleme

| Meldung | Bedeutung und Abhilfe |
|---|---|
| [[mail_held_hint]] | Die Verbindung brach im letzten Moment ab. Sieh in der Mailbox nach, bevor du auf **[[mail_send_anyway]]** klickst, sonst kommt die Mail doppelt an. |
| [[mail_wait_tcp]] | Die Mail hat einen Anhang, und TCP ist nicht verfügbar. Öffne sie, dann kannst du sie über Funk freigeben. |
| [[mail_long_lines]] | Manche Mailboxen und Terminals schneiden lange Zeilen ab. Setze selbst Zeilenumbrüche. |
