# Installation

hamterm gibt es für Windows, Linux und Raspberry Pi. Du musst nichts weiter installieren.

## Herunterladen

Öffne die [Download-Seite](https://github.com/OE2WAO/hamterm/releases) und wähle beim neuesten Release die passende Datei:

| System | Datei endet auf |
|---|---|
| Windows (64-Bit) | `_x64-setup.exe` |
| Debian, Ubuntu, Linux Mint (64-Bit) | `_amd64.deb` |
| Raspberry Pi OS 64-Bit | `_arm64.deb` |
| Raspberry Pi OS 32-Bit „Trixie“ (Debian 13), ab Pi 2 | `_armhf-trixie.deb` |
| Raspberry Pi OS 32-Bit „Bookworm“ (Debian 12), ab Pi 2 | `_armhf.deb` |
| 32-Bit-PC ab Debian 12 | `_i386.deb` |
| Fedora | `.x86_64.rpm` |

Die 32-Bit-Pakete und das für Fedora gibt es nicht bei jedem Release. Welche Ausgabe auf deinem Raspberry Pi läuft, zeigt `cat /etc/os-release` im Terminal.

## Windows

1. Öffne die heruntergeladene Datei.
2. Meldet Windows „Der Computer wurde durch Windows geschützt“, klicke auf **Weitere Informationen** und dann auf **Trotzdem ausführen**. Die Meldung erscheint, weil der Installer nicht signiert ist. Wie du prüfst, ob die Datei echt ist, steht unter [Echtheit prüfen](../help/code-signing#verify).
3. Folge dem Installer und lass den vorgeschlagenen Ordner stehen. Administratorrechte sind nicht nötig: hamterm wird nur für dich installiert, deshalb geht `Program Files` nicht.

## Debian, Ubuntu, Mint und Raspberry Pi

Öffne im Download-Ordner ein Terminal und gib ein, mit dem Namen deiner Datei:

```bash
sudo apt install ./hamterm_<version>_amd64.deb
```

hamterm steht danach im Menü unter „Hamradio“.

Verwendest du einen TNC, ein Funkgerät oder eine PTT an einer seriellen Schnittstelle, gib deinem Benutzer das Recht dazu und melde dich danach neu an:

```bash
sudo usermod -aG dialout $USER
```

## Aktualisieren {#update}

Installiere die neue Version einfach über die alte. Deine Einstellungen bleiben erhalten.

hamterm kann dich auf neue Versionen hinweisen. Beim ersten Start fragt es, ob es dafür bei GitHub nachsehen darf. Gibt es eine neue Version, steht sie oben neben dem Namen. Ein Klick darauf zeigt unter **[[set_about]]** die Neuerungen:

- **[[upd_open]]** öffnet die Seite zum Herunterladen im Browser.
- **[[upd_skip]]** blendet den Hinweis aus, bis die nächste Version erscheint.
- **[[upd_check]]** fragt sofort nach.
- **[[upd_auto]]** schaltet die tägliche Prüfung ein oder aus.

hamterm lädt und installiert nichts von selbst. Ohne Internet oder nur im HAMNET bleibt die tägliche Prüfung still. GitHub sieht bei der Abfrage deine IP-Adresse, aber weder dein Rufzeichen noch andere Angaben.

## Entfernen {#uninstall}

- **Windows:** Öffne in den Windows-Einstellungen **Apps › Installierte Apps**, suche hamterm und wähle **Deinstallieren**.
- **Debian, Ubuntu, Mint und Raspberry Pi:** `sudo apt remove hamterm`
- **Fedora:** `sudo dnf remove hamterm`

Einstellungen, Kontakte, Logbuch und Mails bleiben dabei erhalten. Willst du auch sie löschen, entferne danach diese Ordner:

| System | Ordner |
|---|---|
| Windows | `%APPDATA%\oe2wao\hamterm` und `%LOCALAPPDATA%\oe2wao\hamterm` |
| Linux | `~/.config/hamterm`, `~/.local/share/hamterm` und `~/.cache/hamterm` |

Gespeicherte Passwörter stehen im Schlüsselspeicher des Betriebssystems und lassen sich dort löschen, unter Windows in der **Anmeldeinformationsverwaltung**.

## Sprache wählen

Die Sprache wechselst du oben rechts in der Titelleiste oder unter **[[nav_settings]] › [[set_program]] › [[set_language]]**.

Weiter mit [Rufzeichen einrichten](./callsign).
