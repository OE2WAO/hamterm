# Code-Signatur und Datenschutz

Hier steht, wer die Windows-Dateien von hamterm signieren darf, wie sie entstehen und welche Verbindungen hamterm aufbaut. Auf Englisch heißt diese Seite [Code signing policy](/en/help/code-signing).

::: info Aktueller Stand
Der Windows-Installer ist **noch nicht signiert**. Die Regeln auf dieser Seite gelten ab dem ersten signierten Release. Was Windows bis dahin anzeigt, steht unter [Installation](../start/installation#windows).
:::

## Signatur

Signierte Releases verwenden diesen Dienst: Kostenlose Code-Signatur durch [SignPath.io](https://about.signpath.io/), Zertifikat von der [SignPath Foundation](https://signpath.org/).

Windows zeigt dann **SignPath Foundation** als Herausgeber an.

- Signiert werden nur das Programm und der Installer von hamterm, beide gebaut aus dem [öffentlichen Quelltext](https://github.com/OE2WAO/hamterm).
- Gebaut wird auf den Servern von GitHub, nicht auf einem privaten Rechner.
- Jede Signatur wird von Hand freigegeben.

## Zuständigkeiten

| Aufgabe | Wer |
|---|---|
| Entwicklung und Prüfung | [OE2WAO](https://github.com/OE2WAO) |
| Freigabe der Signatur | [OE2WAO](https://github.com/OE2WAO) |

Beiträge anderer werden vor der Übernahme geprüft.

## Datenschutz {#privacy}

hamterm hat kein Benutzerkonto, keine Werbung und keine Nutzungsstatistik. Es meldet nichts über deine Nutzung.

Daten verlassen deinen Rechner nur durch Funktionen, die du selbst einrichtest, einschaltest oder öffnest:

| Funktion | Ziel | Was übertragen wird |
|---|---|---|
| Ports, Verbindungen, Baken | dein Funkgerät oder die eingetragene Gegenstelle | Rufzeichen und Inhalt; **Funk kann jeder mithören** |
| APRS über Internet oder HAMNET, ab Werk aus | die APRS-IS-Server der Liste | Rufzeichen, Nachrichten und bei eingeschalteter Bake dein Standort; **diese Daten sind öffentlich** und erscheinen auch auf Websites |
| Karte öffnen | die Server der [Kartenquellen](../aprs/sources) | der angezeigte Kartenausschnitt |
| Mail | die eingerichtete Mailbox oder der eingerichtete Maildienst | Anmeldung und deine Mails |
| Suche nach neuen Versionen, nur nach deiner Zustimmung | GitHub | weder Rufzeichen noch andere Angaben |
| Links und diese Hilfe öffnen | die jeweilige Website, in deinem Browser | was dein Browser sendet |

Jeder Server, mit dem du über das Internet verbunden bist, sieht außerdem deine IP-Adresse. Für GitHub gilt dessen [Datenschutzerklärung](https://docs.github.com/de/site-policy/privacy-policies/github-general-privacy-statement).

Für sein Fenster verwendet hamterm die Komponente WebView2 von Microsoft. Fehlt sie, lädt der Installer sie bei Microsoft herunter.

Einstellungen, Kontakte, Logbuch und Mails bleiben auf deinem Rechner. Passwörter liegen im Schlüsselspeicher des Betriebssystems.

## hamterm entfernen

Wie du hamterm deinstallierst und seine Daten löschst, steht unter [Installation](../start/installation#uninstall).

## Verdacht melden

Du glaubst, eine signierte Datei stammt nicht aus diesem Projekt oder verhält sich verdächtig? Dann [melde es bitte vertraulich](https://github.com/OE2WAO/hamterm/security).
