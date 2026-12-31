<p align="center"><a href="https://oe2wao.github.io/hamterm/"><img src="docs/handbook/public/og-en.png" alt="hamterm – communication terminal for amateur radio" width="720"></a></p>

# hamterm – communication terminal for amateur radio

**English** · [Deutsch](#deutsch)

hamterm is a platform for reliable digital communication in amateur radio: messages, chats, structured data and files, also over narrow-band radio links, with direct access to services such as mailboxes. Its focus is the reliability of the exchange of information: information before speed.

**hamterm is also specifically designed for emergency communication: it is meant to carry information reliably when other means fail, and to be so familiar from everyday use that every step comes naturally in an emergency.**

**Transports today:** Packet Radio (AX.25) over HAMNET (AXUDP), KISS (TCP and serial: Direwolf, Kenwood TH-D72/D74/D75, TS-2000) and directly over a sound card (AFSK and FSK/G3RUH, 300 to 9600 Bd, no TNC needed); in addition, connections over an external ARDOP or VARA modem (ardopcf, VARA HF/FM). On top: terminal with tabs, monitor, mail with the mailbox (HAMNET or radio), APRS with map, contacts, logbook, file transfer and hamterm extensions between hamterm stations.

> **Status:** under development, but usable. Current release: **0.10.4**. The user interface is available in English, German, Italian, Spanish and French.

## Download

Installers are on the [Releases](../../releases) page:

- **Windows** (64-bit): `hamterm_<version>_x64-setup.exe`
- **Debian, Ubuntu, Mint** (64-bit): `hamterm_<version>_amd64.deb`
- **Raspberry Pi OS 64-bit**: `hamterm_<version>_arm64.deb`
- **Raspberry Pi OS 32-bit** (Pi 2 and newer): `hamterm_<version>_armhf-trixie.deb` for the current release “Trixie” (Debian 13), `hamterm_<version>_armhf.deb` for “Bookworm” (Debian 12)
- **32-bit PC** with Debian 12 or newer: `hamterm_<version>_i386.deb`
- **Fedora** (64-bit): `hamterm-<version>-1.x86_64.rpm`

No runtime has to be installed separately.

**Windows:** the installer is not code-signed. Windows SmartScreen may show "Windows protected your PC" – choose "More info" → "Run anyway". hamterm installs for the current user, administrator rights are not needed. See [Code signing and privacy](https://oe2wao.github.io/hamterm/en/help/code-signing.html) for how to check your download.

**Linux:** install with `sudo apt install ./hamterm_<version>_amd64.deb` (pulls in the required libraries). hamterm appears in the menu under "Hamradio".

## For emergencies

What helps when other means fail, and is available today:

- **Works without the internet:** directly over radio or over HAMNET; mail, contacts, log and map tiles already loaded are stored locally
- **APRS emergency alert:** opens the map at the station, with a message and a sound until you acknowledge it; every emergency is recorded in the log
- **APRS objects:** mark an assembly point, a hazard or the command post on everyone's map, also as an exercise
- **Practice:** `!TESTALARM!` triggers the same alert as a test alarm
- **Interrupted links:** file transfers continue where they stopped (DIDADIT, YAPP and between hamterm stations)
- **Sensitive data:** signed messages and, for emergencies and disasters, emergency encryption after a legal notice

hamterm is no substitute for emergency calls or official alerting. How to prepare and practise is described in the [handbook](https://oe2wao.github.io/hamterm/en/start/emergency).

## Features

**Connection and terminal**
- Own AX.25 protocol core (connected mode) written in Rust
- **AXUDP** (HAMNET) without a node program in between
- **Sound card** without TNC: AFSK and FSK with G3RUH, 300 to 9600 Bd, several modems on one sound card at the same time, forward error correction FX.25; PTT via RTS, DTR, CI-V for ICOM radios or the GPIO pin of CM108-compatible USB sound cards
- **KISS over TCP** (Direwolf, local or remote) and **KISS serial** (USB/Bluetooth: Kenwood TH-D74/TH-D75, TH-D72/TM-D710, TS-2000, other TNCs); several ports at the same time
- **External ARDOP or VARA modem** (ardopcf; VARA HF/FM by EA5HVK, licence needed for full speed), controlled over the network and started by hamterm if wanted; PTT by the modem or by hamterm; neither yet tried with a real modem or radio
- Several connections as tabs; several own callsigns with their own SSIDs and ports
- Incoming connects with greeting text (CTEXT) and placeholders, remote commands (`//`)

**Monitor and trace:** filters, time stamps, hex view, info/UI/status frames, debug view, classic TNC format, beacons (UI frames)

**Mail**
- Local mirror of personal mail and subscribed bulletin boards
- Access via POP3/SMTP/NNTP of the mailbox on HAMNET (tested with OpenBCM)
- **Over radio:** synchronisation over a Packet Radio connection with OpenBCM, BPQMail and FBB, with airtime estimate and progress
- Attachments, forwarding, signature, drafts; mail per own callsign

**APRS**
- Map with stations, tracks, weather stations, wind and temperature map; map sources selectable, tiles stored locally (also from a HAMNET server)
- Station list with search and sorting, details and weather history of a station, who heard a station where
- Messages with acknowledgement, bulletins, own beacon
- Over radio (per port) and over the NET (APRS-IS) with server list, fallback and own filters

**File transfer:** AutoBIN, DIDADIT and YAPP (sending, receiving, resuming), compression none/ZIP/COMP, 7plus

**Between hamterm stations:** detection of the other side, packed chat, packed and resumable files, pictures, signed messages; emergency encryption (content protection) after a legal notice – for emergencies and disasters, where patient data and other personal data may have to be transmitted and data protection can require that outsiders cannot read them. The method is described openly: [hamterm-protokoll](https://github.com/OE2WAO/hamterm-protokoll).

**Interface:** light/dark, adjustable colours and font sizes, English, German, Italian, Spanish, French; further languages via translation files

**Handbook:** [oe2wao.github.io/hamterm](https://oe2wao.github.io/hamterm/en/) – installation, ports, terminal, mail, APRS and more, in English, German and Italian.

Changes per version: [CHANGELOG.md](CHANGELOG.md) (German). Known limitations: [docs/bekannte-einschraenkungen.md](docs/bekannte-einschraenkungen.md).

## Feedback and contributing

Bugs and ideas are welcome as [issues](../../issues), in English or German. Please read [CONTRIBUTING.md](CONTRIBUTING.md) first; security issues please as described in [SECURITY.md](SECURITY.md).

## Technology

Rust (protocol core, transports, engine) and Tauri with a Svelte user interface. The protocol core is strictly separated from the user interface.

- `crates/hamterm-ax25` – AX.25 core without I/O
- `crates/hamterm-transport` – AXUDP, KISS over TCP and serial
- `crates/hamterm-modem` – sound card modems
- `crates/hamterm-aprs` – APRS
- `crates/hamterm-app` – engine, settings, mail, file transfer
- `crates/hamterm-sim` – simulated counterpart and mailbox for tests
- `src-tauri` – bridge to the user interface
- `ui/` – user interface (Svelte 5)

Build: Rust (see `rust-toolchain.toml`) and Node.js 22; `npm --prefix ui ci`, then `npm --prefix ui run tauri -- build`. Tests: `cargo test --workspace` and `npm --prefix ui test`.

## License

© 2026 OE2WAO Mike and contributors. hamterm is free software under the GNU General Public License v3.0, see [LICENSE](LICENSE). Licenses of third-party components are shipped with the program (About hamterm → "Show license texts").

hamterm is provided without any warranty and, to the extent permitted by law, without liability for damage (sections 15 to 17 of the license). You are responsible for your own transmissions, including automatic ones. hamterm is no substitute for emergency calls or official alerting.

Developed by OE2WAO Mike. 73!

---

<a id="deutsch"></a>

# hamterm – Kommunikationsterminal für den Amateurfunk

[English](#hamterm--communication-terminal-for-amateur-radio) · **Deutsch**

hamterm ist eine Plattform für verlässliche digitale Kommunikation im Amateurfunk: Nachrichten, Chats, strukturierte Daten und Dateien, auch über schmalbandige Funkwege, mit direkter Anbindung an Dienste wie Mailboxen. Im Mittelpunkt steht die Verlässlichkeit des Informationsaustauschs: Information vor Geschwindigkeit.

**hamterm ist speziell auch für die Notfallkommunikation entwickelt: Es soll Informationen dann verlässlich übertragen, wenn andere Wege ausfallen, und sich im Alltag so bedienen lassen, dass im Ernstfall jeder Handgriff sitzt.**

**Transportwege heute:** Packet Radio (AX.25) über HAMNET (AXUDP), KISS (TCP und seriell: Direwolf, Kenwood TH-D72/D74/D75, TS-2000) und direkt über eine Soundkarte (AFSK und FSK/G3RUH, 300 bis 9600 Bd, ohne TNC); außerdem Verbindungen über ein externes ARDOP- oder VARA-Modem (ardopcf, VARA HF/FM). Dazu Terminal mit Tabs, Monitor, Mail über die Mailbox (HAMNET oder Funk), APRS mit Karte, Kontakte, Logbuch, Dateiübertragung und hamterm-Erweiterungen zwischen hamterm-Stationen.

> **Status:** In Entwicklung, aber benutzbar. Aktuelles Release: **0.10.4**. Die Oberfläche gibt es auf Deutsch, Englisch, Italienisch, Spanisch und Französisch.

## Download

Installationsdateien gibt es unter [Releases](../../releases):

- **Windows** (64-bit): `hamterm_<version>_x64-setup.exe`
- **Debian, Ubuntu, Mint** (64-bit): `hamterm_<version>_amd64.deb`
- **Raspberry Pi OS 64-bit**: `hamterm_<version>_arm64.deb`
- **Raspberry Pi OS 32-bit** (Pi 2 und neuer): `hamterm_<version>_armhf-trixie.deb` für die aktuelle Ausgabe „Trixie“ (Debian 13), `hamterm_<version>_armhf.deb` für „Bookworm“ (Debian 12)
- **32-bit-PC** ab Debian 12: `hamterm_<version>_i386.deb`
- **Fedora** (64-bit): `hamterm-<version>-1.x86_64.rpm`

Eine Laufzeit muss nicht nachinstalliert werden.

**Windows:** Der Installer ist nicht signiert. Windows SmartScreen meldet unter Umständen „Der Computer wurde durch Windows geschützt“ – dann „Weitere Informationen“ → „Trotzdem ausführen“. hamterm wird für den angemeldeten Benutzer installiert, Administratorrechte sind nicht nötig. Wie du den Download prüfst, steht unter [Code-Signatur und Datenschutz](https://oe2wao.github.io/hamterm/de/help/code-signing.html).

**Linux:** Installieren mit `sudo apt install ./hamterm_<version>_amd64.deb` (holt die nötigen Bibliotheken mit). hamterm steht danach im Menü unter „Hamradio“.

## Für den Notfall

Was hilft, wenn andere Wege ausfallen, und heute schon vorhanden ist:

- **Betrieb ohne Internet:** direkt über Funk oder über HAMNET; Mails, Kontakte, Logbuch und schon geladene Kartenkacheln liegen lokal
- **APRS-Notfallwarnung:** öffnet die Karte bei der Station, mit Meldung und Ton bis zum Quittieren; jeder Notfall steht im Logbuch
- **APRS-Objekte:** Sammelplatz, Gefahrenstelle oder Einsatzleitung auf der Karte aller markieren, auch als Übung
- **Üben:** `!TESTALARM!` löst dieselbe Warnung als Probealarm aus
- **Abgerissene Verbindungen:** Dateien gehen dort weiter, wo sie stehen geblieben sind (DIDADIT, YAPP und zwischen hamterm-Stationen)
- **Sensible Daten:** signierte Nachrichten und für den Not- und Katastrophenfall die Notfall-Verschlüsselung nach Rechtshinweis

hamterm ist kein Ersatz für Notruf oder behördliche Alarmierung. Wie du dich vorbereitest und übst, steht im [Handbuch](https://oe2wao.github.io/hamterm/de/start/emergency).

## Funktionen

**Verbindung und Terminal**
- Eigener AX.25-Protokollkern (Connected Mode) in Rust
- **AXUDP** (HAMNET) ohne Vermittlungsprogramm
- **Soundkarte** ohne TNC: AFSK und FSK mit G3RUH, 300 bis 9600 Bd, mehrere Modems gleichzeitig auf einer Soundkarte, Fehlerkorrektur FX.25; PTT über RTS, DTR, CI-V für ICOM-Geräte oder den GPIO-Pin CM108-kompatibler USB-Soundkarten
- **KISS über TCP** (Direwolf, lokal oder entfernt) und **KISS seriell** (USB/Bluetooth: Kenwood TH-D74/TH-D75, TH-D72/TM-D710, TS-2000, weitere TNCs); mehrere Ports gleichzeitig
- **Externes ARDOP- oder VARA-Modem** (ardopcf; VARA HF/FM von EA5HVK, für volle Geschwindigkeit mit Lizenz), über das Netzwerk gesteuert und auf Wunsch von hamterm gestartet; PTT durch das Modem oder durch hamterm; beide noch nicht mit echtem Modem und Funkgerät erprobt
- Mehrere Verbindungen als Tabs; mehrere eigene Rufzeichen mit eigenen SSIDs und Ports
- Eingehende Connects mit Begrüßungstext (CTEXT) und Platzhaltern, Fernsteuerbefehle (`//`)

**Monitor und TRACE:** Filter, Zeitstempel, Hex-Ansicht, Info-/UI-/Status-Frames, Debug-Ansicht, klassisches TNC-Format, Baken (UI-Frames)

**Mail**
- Lokaler Spiegel der persönlichen Mails und abonnierten Rubriken
- Zugang über POP3/SMTP/NNTP der Mailbox im HAMNET (getestet mit OpenBCM)
- **Über Funk:** Abgleich über eine Packet-Radio-Verbindung mit OpenBCM, BPQMail und FBB, mit Funkzeit-Schätzung und Fortschritt
- Anhänge, Weiterleiten, Signatur, Entwürfe; Mail je eigenem Rufzeichen

**APRS**
- Karte mit Stationen, Spuren, Wetterstationen, Wind und Temperaturkarte; Kartenquellen wählbar, Kacheln lokal abgelegt (auch von einem HAMNET-Server)
- Stationsliste mit Suche und Sortierung, Detail und Wetterverlauf einer Station, wer eine Station wo gehört hat
- Nachrichten mit Bestätigung, Bulletins, eigene Bake
- Über Funk (je Port) und über NET (APRS-IS) mit Serverliste, Rückfall und eigenen Filtern

**Dateiübertragung:** AutoBIN, DIDADIT und YAPP (senden, empfangen, fortsetzen), Kompression Keine/ZIP/COMP, 7plus

**Zwischen hamterm-Stationen:** Erkennung der Gegenstelle, gepackter Chat, gepackte und fortsetzbare Dateien, Bilder, signierte Nachrichten; Notfall-Verschlüsselung (Inhaltsschutz) nach Rechtshinweis – für den Not- und Katastrophenfall, in dem Patienten- und andere personenbezogene Daten übermittelt werden müssen und der Datenschutz verlangen kann, dass Unbeteiligte sie nicht mitlesen. Das Verfahren ist offen beschrieben: [hamterm-protokoll](https://github.com/OE2WAO/hamterm-protokoll).

**Oberfläche:** Hell/Dunkel, einstellbare Farben und Schriftgrößen, Deutsch, Englisch, Italienisch, Spanisch, Französisch; weitere Sprachen über Übersetzungsdateien

**Handbuch:** [oe2wao.github.io/hamterm](https://oe2wao.github.io/hamterm/de/) – Installation, Ports, Terminal, Mail, APRS und mehr, auf Deutsch, Englisch und Italienisch.

Was sich je Version geändert hat: [CHANGELOG.md](CHANGELOG.md). Bekannte Einschränkungen: [docs/bekannte-einschraenkungen.md](docs/bekannte-einschraenkungen.md).

## Rückmeldungen und Mitarbeit

Fehler und Wünsche gern als [Issue](../../issues), auf Deutsch oder Englisch. Bitte vorher [CONTRIBUTING.md](CONTRIBUTING.md) lesen; Sicherheitslücken bitte wie in [SECURITY.md](SECURITY.md) beschrieben melden.

## Technik

Rust (Protokollkern, Transport, Engine) und Tauri mit Svelte-Oberfläche. Der Protokollkern ist strikt von der Oberfläche getrennt.

- `crates/hamterm-ax25` – AX.25-Kern ohne I/O
- `crates/hamterm-transport` – AXUDP, KISS über TCP und seriell
- `crates/hamterm-modem` – Soundkarten-Modems
- `crates/hamterm-aprs` – APRS
- `crates/hamterm-app` – Engine, Einstellungen, Mail, Dateiübertragung
- `crates/hamterm-sim` – simulierte Gegenstelle und Mailbox für Tests
- `src-tauri` – Brücke zur Oberfläche
- `ui/` – Oberfläche (Svelte 5)

Bauen: Rust (siehe `rust-toolchain.toml`) und Node.js 22; `npm --prefix ui ci`, danach `npm --prefix ui run tauri -- build`. Tests: `cargo test --workspace` und `npm --prefix ui test`.

## Lizenz

© 2026 OE2WAO Mike und Mitwirkende. hamterm ist freie Software unter der GNU General Public License v3.0, siehe [LICENSE](LICENSE). Die Lizenzen der Bestandteile Dritter werden mit dem Programm ausgeliefert („Über hamterm“ → „Lizenztexte anzeigen“).

hamterm wird ohne jede Gewährleistung und, soweit das Gesetz es zulässt, ohne Haftung für Schäden bereitgestellt (Abschnitte 15 bis 17 der Lizenz). Für deine Aussendungen bist du selbst verantwortlich, auch für automatische. hamterm ist kein Ersatz für Notruf oder behördliche Alarmierung.

Entwickelt von OE2WAO Mike. 73!
