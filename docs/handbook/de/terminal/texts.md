# Texte und Fernsteuerbefehle

hamterm kann einen Anrufer begrüßen und auf einfache Befehle selbst antworten, auch wenn du gerade nicht am Gerät bist.

::: info Automatisch gesendet
Diese Texte gehen ohne dein Zutun hinaus. Beachte die Regeln deines Landes für den unbeaufsichtigten Betrieb.
:::

## Texte bearbeiten

Öffne **[[nav_settings]] › [[set_terminal]] › [[set_texts]]** und wähle oben den Text.

![Begrüßungstext mit Platzhaltern und Vorschau](/shots/de/texts.png)

| Text | Wann er gesendet wird |
|---|---|
| [[tx_ctext_known]] | nach einem Anruf, wenn die Station in deinen Kontakten steht |
| [[tx_ctext_unknown]] | nach einem Anruf von allen anderen |
| [[tx_info]] | wenn die Gegenstelle `//INFO` sendet |
| [[tx_news]] | wenn die Gegenstelle `//NEWS` sendet |
| [[tx_bye]] | bevor hamterm auf `//QUIT` trennt |
| [[tx_mail_signature]] | unter deinen Mails |

- **[[tx_send]]** schaltet den einzelnen Text ein und aus. Ab Werk sind alle eingeschaltet, auf Englisch.
- Änderungen werden gespeichert, sobald du das Feld verlässt.
- **[[tx_restore]]** holt den ursprünglichen Text zurück.

Halte die Begrüßung kurz. Bei 1200 Baud dauern 200 Zeichen schon etwa zwei Sekunden, und sie kommen bei jedem Anruf.

## Platzhalter

Platzhalter stehen zwischen Prozentzeichen und werden beim Senden ersetzt. Ein Klick auf den Platzhalter fügt ihn ein, die Vorschau zeigt das Ergebnis. Unbekannte Platzhalter sind dort hervorgehoben, sie würden wörtlich gesendet.

| Platzhalter | Inhalt |
|---|---|
| `%call%` | [[ph_call]] |
| `%name%` | [[ph_name]] |
| `%qth%` | [[ph_qth]] |
| `%last_conn%` | [[ph_last_conn]] |
| `%mycall%` | [[ph_mycall]] |
| `%myname%` | [[ph_myname]] |
| `%myqth%` | [[ph_myqth]] |
| `%mylocator%` | [[ph_mylocator]] |
| `%myemail%` | [[ph_myemail]] |
| `%mywebsite%` | [[ph_mywebsite]] |
| `%mynote%` | [[ph_mynote]] |
| `%date%`, `%time%` | aktuelles Datum und Uhrzeit |
| `%version%` | [[ph_version]] |
| `%uptime%` | [[ph_uptime]] |

- Deine eigenen Angaben kommen aus **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. Was dort leer ist, bleibt auch im Text leer.
- Ein einzelnes Prozentzeichen schreibst du als `%%`.
- In der Mail-Signatur gibt es nur deine eigenen Angaben, Datum, Uhrzeit, Version und Laufzeit.

## Fernsteuerbefehle {#remote}

Beginnt eine Zeile der Gegenstelle mit `//`, antwortet hamterm selbst:

| Befehl | Kurzform | Antwort |
|---|---|---|
| `//HELP` | `//H`, `//?` | Liste der Befehle |
| `//INFO` | `//I` | dein Info-Text |
| `//NEWS` | | dein News-Text |
| `//NAME Anna` | `//N` | speichert den Namen der Gegenstelle in deinen Kontakten |
| `//RT` | `//RTT` | misst, wie lange ein Paket hin und zurück braucht |
| `//UPTIME` | `//UP` | wie lange hamterm und die Verbindung schon laufen |
| `//ACTIVITY` | `//ACT` | wann du zuletzt etwas eingegeben hast |
| `//MHEARD` | `//MH` | die zehn zuletzt gehörten Stationen |
| `//CSTAT` | `//CS` | wer gerade mit deinem Rufzeichen verbunden ist, mit Port, Dauer und Weg |
| `//TIME` | `//DATE` | Datum und Uhrzeit bei dir |
| `//VERSION` | `//VER`, `//V` | Version von hamterm |
| `//ECHO Text` | `//E` | schickt den Text unverändert zurück; mit `//E //MH` löst die Gegenstelle so `//MH` bei sich selbst aus. Hast du selbst angerufen, steht vor anderem Text ein `>`, damit eine Mailbox ihn nicht als Befehl ausführt. |
| `//RING` | | ruft dich mit Ton und Hinweis, außer bei **[[avail_dnd]]** |
| `//QUIT` | `//BYE`, `//Q`, `//B` | sendet den Abschied und trennt |

Groß- und Kleinschreibung ist egal. Dieselben Befehle kannst du auch an andere hamterm-Stationen senden: Tippe sie einfach ein. Viele Packet-Programme kennen einen Teil davon ebenfalls.

- Im Terminal steht vor diesen Antworten **[[term_auto_reply]]**, vor deiner Begrüßung **[[term_greeting]]**.
- Ausschalten kannst du die Antworten mit **[[st_remote]]** unter **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**.
- hamterm beantwortet höchstens 20 Befehle je Minute und Verbindung.
- Mailboxen und Digis aus deinen Kontakten bekommen keine Antwort, damit sich nicht zwei Automaten gegenseitig beschäftigen. Trage solche Stationen deshalb mit dem richtigen Typ ein.
