# Installation

hamterm gibt es für Windows, Linux und Raspberry Pi. Du musst nichts weiter installieren.

## Herunterladen

Öffne die [Download-Seite](https://github.com/OE2WAO/hamterm/releases) und wähle beim neuesten Release die passende Datei:

| System | Datei endet auf |
|---|---|
| Windows (64-Bit) | `_x64-setup.exe` |
| Debian, Ubuntu, Linux Mint (64-Bit) | `_amd64.deb` |
| Raspberry Pi OS 64-Bit | `_arm64.deb` |
| Raspberry Pi OS 32-Bit, ab Pi 2 | `_armhf.deb` |
| 32-Bit-PC ab Debian 12 | `_i386.deb` |
| Fedora | `.x86_64.rpm` |

Die letzten drei gibt es nicht bei jedem Release.

## Windows

1. Öffne die heruntergeladene Datei.
2. Meldet Windows „Der Computer wurde durch Windows geschützt“, klicke auf **Weitere Informationen** und dann auf **Trotzdem ausführen**. Die Meldung erscheint, weil der Installer noch nicht signiert ist.
3. Folge dem Installer. Administratorrechte sind nicht nötig.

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

## Aktualisieren

Installiere die neue Version einfach über die alte. Deine Einstellungen bleiben erhalten.

## Sprache wählen

Die Sprache wechselst du oben rechts in der Titelleiste oder unter **[[nav_settings]] › [[set_program]] › [[set_language]]**.

Weiter mit [Rufzeichen einrichten](./callsign).
