# Installation

hamterm is available for Windows, Linux and Raspberry Pi. You do not need to install anything else.

## Download

Open the [download page](https://github.com/OE2WAO/hamterm/releases) and pick the right file from the latest release:

| System | File name ends in |
|---|---|
| Windows (64-bit) | `_x64-setup.exe` |
| Debian, Ubuntu, Linux Mint (64-bit) | `_amd64.deb` |
| Raspberry Pi OS 64-bit | `_arm64.deb` |
| Raspberry Pi OS 32-bit “Trixie” (Debian 13), Pi 2 and newer | `_armhf-trixie.deb` |
| Raspberry Pi OS 32-bit “Bookworm” (Debian 12), Pi 2 and newer | `_armhf.deb` |
| 32-bit PC with Debian 12 or newer | `_i386.deb` |
| Fedora | `.x86_64.rpm` |

The 32-bit packages and the one for Fedora are not part of every release. To see which release your Raspberry Pi runs, enter `cat /etc/os-release` in a terminal.

## Windows

1. Open the downloaded file.
2. If Windows reports "Windows protected your PC", click **More info** and then **Run anyway**. The message appears because the installer is not signed. How to check that the file is genuine is described under [Checking a download](../help/code-signing#verify).
3. Follow the installer and keep the suggested folder. Administrator rights are not needed: hamterm is installed for you only, so `Program Files` does not work.

## Debian, Ubuntu, Mint and Raspberry Pi

Open a terminal in the download folder and enter the following, using the name of your file:

```bash
sudo apt install ./hamterm_<version>_amd64.deb
```

hamterm then appears in the menu under "Hamradio".

If you use a TNC, a radio or a PTT circuit on a serial port, give your user the right to access it, then log in again:

```bash
sudo usermod -aG dialout $USER
```

## Updating {#update}

Simply install the new version over the old one. Your settings are kept.

hamterm can tell you about new versions. On first start it asks whether it may check with GitHub. If there is a new version, it is shown at the top next to the name. Click it to see what is new under **[[set_about]]**:

- **[[upd_open]]** opens the download page in your browser.
- **[[upd_skip]]** hides the notice until the next version appears.
- **[[upd_check]]** checks right away.
- **[[upd_auto]]** turns the daily check on or off.

hamterm never downloads or installs anything by itself. Without internet, or with HAMNET only, the daily check stays silent. GitHub sees your IP address when hamterm asks, but neither your callsign nor any other details.

## Removing {#uninstall}

- **Windows:** open **Apps › Installed apps** in the Windows settings, find hamterm and choose **Uninstall**.
- **Debian, Ubuntu, Mint and Raspberry Pi:** `sudo apt remove hamterm`
- **Fedora:** `sudo dnf remove hamterm`

Settings, contacts, log and mail are kept. If you want to delete them as well, remove these folders afterwards:

| System | Folder |
|---|---|
| Windows | `%APPDATA%\oe2wao\hamterm` and `%LOCALAPPDATA%\oe2wao\hamterm` |
| Linux | `~/.config/hamterm`, `~/.local/share/hamterm` and `~/.cache/hamterm` |

Saved passwords are in the operating system's keyring and can be deleted there, on Windows in the **Credential Manager**.

## Choosing the language

Change the language at the top right of the title bar or under **[[nav_settings]] › [[set_program]] › [[set_language]]**.

Continue with [Set up your callsign](./callsign).
