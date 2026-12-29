# Terminal: Überblick

Im **[[nav_terminal]]** sprichst du mit anderen Stationen, Mailboxen und Knoten. Jede Verbindung hat ihren eigenen Tab.

![Terminal mit einer Verbindung zu einer Mailbox](/shots/de/terminal.png)

| Bereich | Wozu |
|---|---|
| **Tabs** oben | Eine Verbindung je Tab. Der Punkt zeigt den Zustand, die Zahl neue Ausgaben. |
| **Leiste** darunter | Weg zur Gegenstelle, **[[term_disconnect]]**, Suche, Uhrzeiten, Stil und Info-Spalte |
| **Verlauf** in der Mitte | Was die Gegenstelle sendet und was du gesendet hast |
| **Eingabefeld** unten | Hier tippst du. Es hat immer den Fokus, du kannst also einfach losschreiben. |
| **Info-Spalte** rechts | Angaben zur Gegenstelle und zur Güte der Verbindung. Nennt die Station beim Verbinden ihre Software, steht sie oben als graues Abzeichen. |

## Schreiben und senden

- `Enter` sendet, `Umschalt` + `Enter` beginnt eine neue Zeile.
- `Enter` im leeren Feld sendet eine Leerzeile. Das brauchst du, wenn eine Mailbox „weiter mit Return“ verlangt.
- `↑` und `↓` holen frühere Eingaben dieses Tabs zurück.
- `Strg` + `Z` sendet die Eingabe mit der Endmarke ^Z. Damit schließt du in vielen Mailboxen eine Mail ab.
- `Strg` + `X` sendet mit dem Abbruchzeichen ^X. Ist Text markiert, schneidet die Taste ihn wie gewohnt aus.

**Emojis** fügst du mit dem Knopf 🙂 ein. Ob sie als Emoji oder als Textform wie `:-)` hinausgehen, hängt von der Verbindung ab. Die Auswahl zeigt es an. Im Verlauf erscheinen sie größer als der Text, allein in einer Zeile noch größer.

### Ist es angekommen?

Neben jeder gesendeten Zeile steht ihr Zustand:

| Zeichen | Bedeutung |
|---|---|
| Uhr | [[ack_pending]] |
| gelbe Uhr | Die Bestätigung fehlt noch, hamterm wiederholt gerade. |
| Haken | [[ack_ok]] |
| – | [[ack_unconfirmed]] |
| ! | [[ack_failed]] |

Der Haken heißt: Die direkt verbundene Station hat die Zeile empfangen. Bist du über einen Knoten weiterverbunden, bestätigt der Knoten, nicht das Ziel dahinter.

Mit dem Pfeilsymbol daneben übernimmst du eine Zeile zum Wiederholen ins Eingabefeld.

## Lesen

- `Bild auf` und `Bild ab` blättern im Verlauf.
- **Links und Rufzeichen** sind anklickbar. Ein Rufzeichen öffnet ein Menü, zum Beispiel mit **[[cm_connect]]**, und du kannst die Station in die Kontakte übernehmen.
- Ein feiner Strich zeigt, bis wohin du zuletzt gelesen hast, wenn inzwischen neuer Text gekommen ist.
- `Strg` + `F` sucht im Verlauf. `Enter` springt zum älteren Treffer, `Umschalt` + `Enter` zum neueren, `Esc` schließt die Suche.

### Nachrichten aus einer Liste lesen

Zeigt eine Mailbox (OpenBCM, BPQMail oder FBB) eine Nachrichtenliste, klicke auf die Nummern der gewünschten Nachrichten und dann über dem Eingabefeld auf **[[read_start]]**. hamterm holt sie nacheinander. **[[read_stop]]** fordert keine weiteren mehr an, die laufende kommt noch zu Ende.

### Uhrzeiten

Am rechten Rand steht klein, wann eine Zeile kam: bei deinen eigenen Zeilen in der Akzentfarbe, sonst in Grau. Kommen mehrere Zeilen in derselben Sekunde, steht die Uhrzeit nur bei der ersten. Das Uhrsymbol in der Leiste blendet die Uhrzeiten in allen Tabs aus und wieder ein. Dieselbe Einstellung heißt **[[ap_term_times]]** und steht unter **[[nav_settings]] › [[set_program]] › [[set_appearance]]**.

### Zwei Darstellungen

**[[tstyle_messenger]]** setzt eigene Zeilen deutlich ab, **[[tstyle_simple]]** zeigt den Text eng untereinander wie klassische Packet-Programme. Der Knopf in der Leiste schaltet nur den aktuellen Tab um. Die Vorgabe für alle Tabs heißt **[[ap_term_style]]** und steht unter **[[nav_settings]] › [[set_program]] › [[set_appearance]]**.

## Die Info-Spalte

Der Knopf **[[term_info]]** blendet die Spalte ein und aus. Oben steht eine Kurzzeile mit den Werten der Verbindung:

| Anzeige | Bedeutung |
|---|---|
| Uhr mit Zeit | So lange wartet hamterm auf eine Bestätigung, bevor es nachfragt. |
| `U2` | Zwei Pakete sind noch unbestätigt. |
| `M4` | Bis zu vier Pakete gehen auf einmal hinaus. hamterm verringert den Wert bei Verlusten selbst. |
| `T1` | Erste Wiederholung. Steigt die Zahl, ist die Strecke schlecht. |
| `Q3` | Drei Pakete warten auf das Senden. |
| `RNR` | Die Gegenstelle ist beschäftigt und nimmt gerade nichts an. |
| `DCD` | Nur bei der Soundkarte: zeigt, ob der Kanal gerade belegt ist. |

Darunter stehen Name, Standort und Entfernung aus den Kontakten, soweit sie bekannt sind, und die Einzelheiten der Verbindung.

## Verlauf nach dem Neustart

hamterm speichert offene Tabs samt Verlauf und zeigt sie beim nächsten Start getrennt wieder an. Gespeichert wird auch, was du getippt hast. Ausschalten kannst du das mit **[[te_restore]]** unter **[[nav_settings]] › [[set_terminal]] › [[set_nav_display]]**. Dort stellst du mit **[[te_max_entries]]** auch ein, wie viel hamterm behält: 100 bis 20000, ab Werk 1500.

## Tasten {#keys}

| Taste | Wirkung |
|---|---|
| `Strg` + `N` oder `Esc` | neue Verbindung |
| `Strg` + `D` | trennen |
| `Strg` + `F` | im Verlauf suchen |
| `F1` bis `F12` | Tab 1 bis 12 |
| `Strg` + `Umschalt` + `←` / `→` | Tab verschieben, wenn er den Fokus hat |
| `Bild auf` / `Bild ab` | blättern |

## Weiter

- [Verbindungen](./connections): aufbauen, über Knoten, trennen
- [Eingehende Verbindungen](./incoming): wer dich anrufen darf
- [Texte und Fernsteuerbefehle](./texts): Begrüßung und automatische Antworten
- [Dateien übertragen](./files)
- [hamterm-Modus](./hamterm-mode): mehr Möglichkeiten zwischen zwei hamterm-Stationen
