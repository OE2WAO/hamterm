# Code-Signatur und Datenschutz

Hier steht, woran du eine echte Windows-Datei von hamterm erkennst und welche Verbindungen hamterm aufbaut.

## Signatur

Der Windows-Installer ist **nicht signiert**. Windows zeigt deshalb keinen Herausgeber an und warnt unter Umständen beim Start. Was du dann tust, steht unter [Installation](../start/installation#windows).

## Echtheit prüfen {#verify}

Lade hamterm nur von der [Release-Seite auf GitHub](https://github.com/OE2WAO/hamterm/releases). Dort steht unter „Assets“ bei jeder Datei eine Prüfsumme, die mit `sha256:` beginnt.

Öffne im Download-Ordner die PowerShell und gib ein, mit dem Namen deiner Datei:

```powershell
Get-FileHash .\hamterm_x64-setup.exe
```

Stimmt der angezeigte Wert mit dem auf GitHub überein, ist die Datei unverändert. Groß- und Kleinschreibung spielen keine Rolle.

Den Windows-Installer baut [OE2WAO](https://github.com/OE2WAO) aus dem [öffentlichen Quelltext](https://github.com/OE2WAO/hamterm), die Linux-Pakete baut GitHub. Beiträge anderer werden vor der Übernahme geprüft.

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

Du glaubst, eine Datei stammt nicht aus diesem Projekt oder verhält sich verdächtig? Dann [melde es bitte vertraulich](https://github.com/OE2WAO/hamterm/security).
