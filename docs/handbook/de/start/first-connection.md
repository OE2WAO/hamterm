# Erste Verbindung

Du hast dein [Rufzeichen](./callsign) eingetragen und einen [Port](../ports/) angelegt? Dann kann es losgehen. Am einfachsten ist für den Anfang eine Mailbox oder ein Knoten in deiner Nähe, dort antwortet immer jemand.

## Verbinden

1. Sieh in der Titelleiste nach, ob dein Port einen grünen Punkt hat. Bei AXUDP ist er hohl, bis das erste Mal etwas empfangen wurde.
2. Öffne links **[[nav_terminal]]** und drücke `Strg` + `N`. Der Dialog **[[nc_title]]** öffnet sich.
3. Trage bei **[[nc_target]]** das Rufzeichen mit SSID ein, zum Beispiel `OE0XBB-8`.
4. Wähle den **[[nc_port]]**.
5. Klicke auf **[[connect]]**.

![Dialog für eine neue Verbindung](/shots/de/new-connection.png)

Es öffnet sich ein Tab. Antwortet die Gegenstelle, erscheint ihre Begrüßung.

**Über einen Knoten oder Digipeater:** Trage den Weg bei **[[nc_via]]** ein, mehrere Einträge durch Komma getrennt:

| Eingabe | Bedeutung |
|---|---|
| `OE0BBB` | Knoten: hamterm verbindet sich dorthin und von dort weiter zum Ziel |
| `V OE0BBB` | Digipeater: `V` und Leerzeichen vor dem Rufzeichen |
| `OE0BBB, !BBS` | am letzten Knoten den Befehl `BBS` senden |

## Schreiben

- Tippe in das Eingabefeld unten und sende mit `Enter`.
- `Umschalt` + `Enter` beginnt eine neue Zeile, ohne zu senden.
- Bei einer Mailbox oder einem Knoten hilft meist der Befehl `H` oder `?` weiter.

## Trennen

Melde dich bei einer Mailbox mit ihrem Befehl ab, oft `B` oder `Q`. Oder drücke `Strg` + `D`.

## Wenn keine Antwort kommt

Prüfe der Reihe nach:

1. **Rufzeichen und SSID:** Viele Mailboxen verwenden eine SSID wie `-8`.
2. **Monitor:** Siehst du dort deine eigenen Pakete? Und Antworten?
3. **Port:** Hilfe nach Anzeichen findest du in der [Fehlersuche](../ports/troubleshooting).
