# Installazione

hamterm è disponibile per Windows, Linux e Raspberry Pi. Non devi installare altro.

## Scaricare

Apri la [pagina dei download](https://github.com/OE2WAO/hamterm/releases) e scegli il file giusto della versione più recente:

| Sistema | Il nome del file termina con |
|---|---|
| Windows (64 bit) | `_x64-setup.exe` |
| Debian, Ubuntu, Linux Mint (64 bit) | `_amd64.deb` |
| Raspberry Pi OS a 64 bit | `_arm64.deb` |
| Raspberry Pi OS a 32 bit «Trixie» (Debian 13), Pi 2 e successivi | `_armhf-trixie.deb` |
| Raspberry Pi OS a 32 bit «Bookworm» (Debian 12), Pi 2 e successivi | `_armhf.deb` |
| PC a 32 bit con Debian 12 o successiva | `_i386.deb` |
| Fedora | `.x86_64.rpm` |

I pacchetti a 32 bit e quello per Fedora non ci sono in ogni versione. Quale edizione usa il tuo Raspberry Pi lo mostra `cat /etc/os-release` in un terminale.

## Windows

1. Apri il file scaricato.
2. Se Windows segnala «PC protetto da Windows», fai clic su **Ulteriori informazioni** e poi su **Esegui comunque**. Il messaggio compare perché il programma di installazione non è firmato. Come verificare che il file sia autentico è spiegato in [Verificare un download](../help/code-signing#verify).
3. Segui il programma di installazione e mantieni la cartella proposta. Non servono diritti di amministratore: hamterm viene installato solo per te, perciò `Program Files` non è utilizzabile.

## Debian, Ubuntu, Mint e Raspberry Pi

Apri un terminale nella cartella dei download e scrivi quanto segue, con il nome del tuo file:

```bash
sudo apt install ./hamterm_<versione>_amd64.deb
```

hamterm compare poi nel menu alla voce «Radioamatori» («Hamradio»).

Se usi un TNC, una radio o un circuito PTT su una porta seriale, dai al tuo utente il diritto di accedervi e poi esegui di nuovo l'accesso:

```bash
sudo usermod -aG dialout $USER
```

## Aggiornare {#update}

Installa semplicemente la nuova versione sopra la vecchia. Le impostazioni restano.

hamterm può avvisarti delle nuove versioni. Al primo avvio ti chiede se può controllare su GitHub. Se c'è una nuova versione, compare in alto accanto al nome. Fai clic per vedere le novità in **[[set_about]]**:

- **[[upd_open]]** apre la pagina dei download nel browser.
- **[[upd_skip]]** nasconde l'avviso fino alla versione successiva.
- **[[upd_check]]** controlla subito.
- **[[upd_auto]]** attiva o disattiva il controllo giornaliero.

hamterm non scarica e non installa mai nulla da solo. Senza internet, o con la sola HAMNET, il controllo giornaliero resta silenzioso. Quando hamterm chiede, GitHub vede il tuo indirizzo IP, ma non il nominativo né altri dati.

## Rimuovere {#uninstall}

- **Windows:** nelle impostazioni di Windows apri **App › App installate**, cerca hamterm e scegli **Disinstalla**.
- **Debian, Ubuntu, Mint e Raspberry Pi:** `sudo apt remove hamterm`
- **Fedora:** `sudo dnf remove hamterm`

Impostazioni, contatti, registro e posta restano. Se vuoi eliminare anche quelli, cancella poi queste cartelle:

| Sistema | Cartella |
|---|---|
| Windows | `%APPDATA%\oe2wao\hamterm` e `%LOCALAPPDATA%\oe2wao\hamterm` |
| Linux | `~/.config/hamterm`, `~/.local/share/hamterm` e `~/.cache/hamterm` |

Le password salvate si trovano nel portachiavi del sistema operativo e si possono cancellare da lì, in Windows nella **Gestione credenziali**.

## Scegliere la lingua

Cambi la lingua in alto a destra nella barra del titolo oppure in **[[nav_settings]] › [[set_program]] › [[set_language]]**.

Prosegui con [Configurare il nominativo](./callsign).
