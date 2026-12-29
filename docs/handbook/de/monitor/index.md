# Monitor: Überblick

Der **[[nav_monitor]]** zeigt jedes Paket, das hamterm hört oder sendet, auch das fremder Stationen. Damit siehst du, was auf der Frequenz los ist und woran es liegt, wenn eine Verbindung nicht klappt.

![Monitor mit Paketen mehrerer Stationen](/shots/de/monitor.png)

Es gibt ihn an zwei Stellen: als eigenen Bereich in der Leiste links und verkleinert unter dem Terminal. Dort ziehst du am oberen Rand, um die Höhe zu ändern. Der Pfeil rechts klappt ihn ein und aus.

## Eine Zeile lesen

| Teil | Bedeutung |
|---|---|
| Uhrzeit und Port | wann und worüber |
| ▶ oder ◀ | von dir gesendet oder empfangen |
| `OE0BBB>OE0XBB-8` | Absender und Ziel |
| `via OE0XBB-10*` | Weg über einen Digipeater. Der Stern heißt, dass er das Paket schon wiederholt hat. |
| Kürzel | Art des Pakets, siehe unten |
| Text | Inhalt |
| rechts | Protokollkennung (PID) und Länge in Byte |

Zeige mit der Maus auf das Kürzel, dann erklärt hamterm die Zahlen darin.

### Die wichtigsten Kürzel {#frames}

| Kürzel | Bedeutung |
|---|---|
| `SABM` | „Ich möchte mich verbinden.“ |
| `UA` | „Einverstanden.“ Bestätigt Aufbau oder Trennung. |
| `DM` | „Nein“ oder „Wir sind nicht verbunden.“ |
| `I42` | Text einer Verbindung: Paket Nummer 4, als nächstes wird Nummer 2 der Gegenseite erwartet |
| `RR3` | „Alles vor Nummer 3 ist angekommen.“ |
| `REJ3` | „Ab Nummer 3 bitte noch einmal.“ |
| `RNR` | „Gerade nicht aufnahmebereit, bitte warten.“ |
| `DISC` | „Ich trenne.“ |
| `UI` | Nachricht ohne Verbindung, zum Beispiel eine Bake oder APRS |

Ein `+` am Ende bittet um Antwort, ein `-` ist die Antwort darauf.

## Anzeige einstellen

Die Knöpfe über der Liste schalten einzelne Teile ein und aus:

- **[[mon_time]]**, **[[mon_port]]** und **[[mon_details]]** blenden Spalten ein und aus.
- **[[mon_hex]]** zeigt zusätzlich die ersten 64 Byte jedes Pakets in Hexadezimalschreibweise.
- **[[mon_info]]** und **[[mon_ui]]** blenden nur den Text dieser Pakete aus. Die Zeile bleibt.
- **[[mon_status]]** blendet Bestätigungen, Auf- und Abbau ganz aus. Praktisch, wenn du nur mitlesen willst.
- **[[mon_debug]]** zeigt, was hamterm intern entscheidet. Das hilft bei Fehlermeldungen.

Das Suchfeld zeigt nur Pakete, in denen das Rufzeichen als Absender, Ziel oder Digipeater vorkommt. Ein Teil davon genügt.

### hamterm oder TNC

Die Auswahlliste wechselt zwischen zwei Darstellungen. **[[mon_fmt_hamterm]]** ordnet alles in Spalten. **[[mon_fmt_tnc]]** sieht aus wie bei einem klassischen TNC:

```
OE0BBB>OE0XBB-8 <I42+>:
Hallo Max
```

### Wie viele Zeilen?

Der Monitor zeigt die letzten 500 Pakete. Mehr stellst du unter **[[nav_settings]] › [[set_monitor]]** bei **[[mo_lines]]** ein, bis zu 5000. Auf einem Raspberry Pi sind 500 bis 1000 sinnvoll.

## Anhalten, kopieren, aufzeichnen

- **[[mon_pause]]** friert die Anzeige ein. Beim Fortsetzen erscheint alles, was inzwischen kam.
- **[[mon_clear]]** entfernt die angezeigten Pakete.
- **Kopieren:** Markiere Zeilen und drücke `Strg` + `C`, oder klicke mit der rechten Maustaste. Kopiert wird in der gewählten Darstellung.
- **[[mon_capture]]** schreibt alle Pakete in eine Datei im Ordner „Dokumente“, unabhängig von Filter und Schaltern. Ein zweiter Klick beendet die Aufzeichnung. Öffnen kannst du die Datei zum Beispiel mit Wireshark.

::: warning Mitschnitte enthalten auch Passwörter
Was du im Klartext sendest, steht in der Datei, auch Passwörter und der Text von Mails. Gib sie nur an jemanden weiter, dem du vertraust.
:::

## Gepackter Text

Stationen im [hamterm-Modus](../terminal/hamterm-mode) senden Text gepackt. Der Monitor zeigt die übertragenen Zeichen und darunter den **[[mon_plain]]**. Hörst du erst mitten in einer Verbindung zu oder verpasst dein Port ein Paket, kann es etwas dauern, bis er lesbar wird. Sendet die Station mit hamterm 0.10.3 oder neuer, ist es meist der erste Text nach spätestens 15 Minuten.

## Deine Verbindungen

Rechts steht für jede deiner Verbindungen, wie viele Pakete hin und her gingen, wie viele wiederholt werden mussten und wie lange eine Antwort dauert.

## Was sagt mir das Bild?

| Du siehst | Mögliche Ursache |
|---|---|
| gar nichts | Port nicht verbunden, falsche Frequenz oder Lautstärke. Siehe [Fehlersuche bei Ports](../ports/troubleshooting). |
| nur eigene `SABM+`, keine Antwort | Du wirst nicht gehört, oder Rufzeichen oder Weg stimmen nicht. |
| `SABM+`, dann `DM-` | Die Station hört dich, nimmt aber gerade keine Verbindung an. |
| viele gleiche Pakete oder `REJ` | schlechte Strecke oder viel Betrieb auf der Frequenz |
| `RNR` | Die Gegenstelle ist beschäftigt. Warte ab. |

## Weiter

- [TRACE](./trace): eine fremde Verbindung als Unterhaltung mitlesen
- [Bake senden](./beacon)
- [Vom Monitor auf die APRS-Karte](../aprs/map)
