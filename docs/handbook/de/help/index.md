# Häufige Fragen

Das **?** rechts oben in hamterm öffnet die Handbuchseite zur gerade offenen Ansicht. Auch **[[nc_title]]**, **[[xfer_title]]** und das Port-Formular haben eins. Dafür brauchst du Internet.

## Vor dem Start

### Brauche ich eine Lizenz?

Zum Senden über Funk brauchst du eine Amateurfunkgenehmigung und dein eigenes Rufzeichen. Zuhören darf in vielen Ländern jeder, die Regeln deines Landes gelten. hamterm selbst ist kostenlos, siehe [Lizenz und Haftung](./license).

### Brauche ich einen TNC?

Nein. Eine [Soundkarte](../ports/soundcard) am Funkgerät genügt, viele neuere Geräte haben sie schon eingebaut. Einen vorhandenen TNC mit KISS kannst du aber weiter verwenden.

### Brauche ich Internet?

Nicht für Funkverbindungen. Internet oder HAMNET brauchst du nur für bestimmte Dinge: Karten laden, APRS über das Netz, Mailboxen und Gegenstellen, die nur dort erreichbar sind.

### Mit welchen Programmen kann ich mich verbinden?

Mit jeder Station, die Packet Radio nach AX.25 spricht, egal welches Programm dort läuft. Ist auf der anderen Seite auch hamterm, geht mit dem [hamterm-Modus](../terminal/hamterm-mode) mehr.

## Verbinden

### Es antwortet niemand. Woran liegt es?

Meist an einem dieser Punkte:

1. **SSID:** `OE0XBB` und `OE0XBB-8` sind verschiedene Ziele.
2. **Verfahren:** Beide Seiten müssen dieselbe Geschwindigkeit und Modulation verwenden.
3. **Frequenz und Lautstärke:** Siehst du im [Monitor](../monitor/) andere Stationen? Wenn nicht, liegt es am Empfang.
4. **Senden:** Geht das Funkgerät wirklich auf Sendung?

Die [Fehlersuche für Ports](../ports/troubleshooting) führt dich Schritt für Schritt durch.

### Ich bin verbunden und weiß nicht, was ich eingeben soll.

Bei Mailboxen und Knoten hilft `H` oder `?`. Mit `B` oder `Q` meldest du dich ab.

### Warum dauert alles so lange?

Bei 1200 Baud gehen höchstens 150 Zeichen in der Sekunde durch, in der Praxis oft weniger als die Hälfte. Bestätigungen und Wiederholungen brauchen ebenfalls Zeit, und alle auf der Frequenz teilen sie sich. Fasse dich kurz und verschicke große Dateien besser über HAMNET.

### Kann jemand mitlesen?

Ja. Amateurfunk ist offen, und verschlüsseln ist normalerweise nicht erlaubt. Sende deshalb nichts Vertrauliches und nach Möglichkeit keine Passwörter im Klartext, siehe [Automatisch anmelden](../contacts/login).

## Bedienen

### Wie vergrößere ich die Schrift?

Unter **[[nav_settings]] › [[set_program]] › [[set_appearance]]**, siehe [Darstellung](../settings/appearance).

### Welche Tastenkürzel gibt es?

- [Im Terminal](../terminal/#keys)
- [Auf der APRS-Karte](../aprs/map#keys)

### Kann ich mehrere Rufzeichen verwenden?

Ja, jedes mit eigenen SSIDs, Ports und Mails. Siehe [Rufzeichen einrichten](../start/callsign).

### Kann ich hamterm zweimal starten?

Nein, das ist auch nicht nötig: Mehrere Verbindungen und Ports laufen in einem Fenster nebeneinander.

## Daten und Aktualisierung

### Wie bekomme ich eine neue Version?

Von der [Download-Seite](https://github.com/OE2WAO/hamterm/releases). Auf Wunsch weist dich hamterm auf eine neue Version hin, siehe [Aktualisieren](../start/installation#update). Installiere die neue einfach über die alte, deine Daten bleiben erhalten.

### Wie nehme ich alles auf einen neuen Rechner mit?

Mit einer Sicherung, siehe [Sichern und umziehen](../settings/backup). Mails überträgst du zusammen mit dem Rufzeichen.

### Ich habe ein Passwort vergessen.

- **Passwort einer Mailbox:** Hat hamterm es gespeichert, zeigt es das Auge im [Kontakt](../contacts/login). Sonst hilft der Betreiber der Mailbox.
- **Passwort einer Sicherung:** Es lässt sich nicht wiederherstellen. Erstelle eine neue Sicherung, solange der alte Rechner noch läuft.

## Nichts davon hilft?

Sieh in den [Fachbegriffen](./glossary) nach, wenn dir ein Wort unklar ist. Was hamterm noch nicht kann oder nicht mit echten Geräten erprobt ist, steht in den [bekannten Einschränkungen](https://github.com/OE2WAO/hamterm/blob/main/docs/bekannte-einschraenkungen.md) (recht technisch).

Einen Fehler gefunden? So [meldest du ihn](../settings/diagnostics#report).
