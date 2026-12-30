# Domande frequenti

Il **?** in alto a destra in hamterm apre la pagina del manuale relativa alla vista attuale. Lo trovi anche in **[[nc_title]]**, **[[xfer_title]]** e nel modulo della porta. Serve l'accesso a internet.

## Prima di cominciare

### Mi serve una licenza?

Per trasmettere via radio servono una licenza di radioamatore e un nominativo proprio. In molti Paesi chiunque può ascoltare; valgono le norme del tuo Paese. hamterm in sé è gratuito, vedi [Licenza e responsabilità](./license).

### Mi serve un TNC?

No. Basta una [scheda audio](../ports/soundcard) collegata alla radio, e molte radio recenti ne hanno già una integrata. Se hai già un TNC, puoi continuare a usarlo con KISS.

### Mi serve internet?

Per le connessioni via radio no. Internet o HAMNET servono solo per alcune cose: caricare le mappe, usare APRS attraverso la rete e raggiungere BBS e altre stazioni disponibili solo lì.

### Con quali programmi posso collegarmi?

Con qualsiasi stazione che parli Packet Radio con AX.25, qualunque programma usi. Se anche la stazione remota usa hamterm, il [modo hamterm](../terminal/hamterm-mode) offre di più.

## Collegarsi

### Nessuno risponde. Perché?

Di solito per uno di questi motivi:

1. **SSID:** `OE0XBB` e `OE0XBB-8` sono destinazioni diverse.
2. **Modo:** le due stazioni devono usare la stessa velocità e la stessa modulazione.
3. **Frequenza e volume:** nel [monitor](../monitor/) vedi altre stazioni? Se no, il problema è la ricezione.
4. **Trasmissione:** la radio trasmette davvero?

La [ricerca guasti delle porte](../ports/troubleshooting) ti guida passo dopo passo.

### Sono collegato e non so che cosa scrivere.

Nelle BBS e nei nodi aiutano `H` o `?`. Per uscire usa `B` o `Q`.

### Perché tutto è così lento?

A 1200 baud passano al massimo 150 caratteri al secondo, in pratica spesso meno della metà. Anche conferme e ripetizioni richiedono tempo, e la frequenza è condivisa da tutti. Sii breve e, se puoi, invia i file grandi via HAMNET.

### Altri possono leggere quello che invio?

Sì. Il servizio di radioamatore è aperto e normalmente la cifratura non è consentita. Non inviare quindi nulla di riservato e, se possibile, nessuna password in chiaro, vedi [Accesso automatico](../contacts/login).

## Usare hamterm

### Come ingrandisco i caratteri?

In **[[nav_settings]] › [[set_program]] › [[set_appearance]]**, vedi [Aspetto](../settings/appearance).

### Quali scorciatoie da tastiera ci sono?

- [Nel terminal](../terminal/#keys)
- [Sulla mappa APRS](../aprs/map#keys)

### Posso usare più nominativi?

Sì, ognuno con i propri SSID, le proprie porte e la propria posta. Vedi [Configurare il nominativo](../start/callsign).

### Posso avviare hamterm due volte?

No, e non serve: più connessioni e più porte funzionano insieme nella stessa finestra.

## Dati e aggiornamenti

### Come ottengo una nuova versione?

Dalla [pagina dei download](https://github.com/OE2WAO/hamterm/releases). Se vuoi, hamterm ti avvisa quando ce n'è una nuova, vedi [Aggiornare](../start/installation#update). Installala semplicemente sopra la vecchia: i tuoi dati restano.

### Come porto tutto su un nuovo computer?

Con un backup, vedi [Salvare e trasferire](../settings/backup). La posta si trasferisce insieme al nominativo.

### Ho dimenticato una password.

- **Password di una BBS:** se hamterm l'ha salvata, te la mostra l'occhio nel [contatto](../contacts/login). Altrimenti chiedi al gestore della BBS.
- **Password di un backup:** non si può recuperare. Crea un nuovo backup finché il vecchio computer funziona ancora.

## Niente di tutto questo aiuta?

Se una parola non ti è chiara, cercala nel [glossario](./glossary). Che cosa hamterm non sa ancora fare, o che cosa non è stato provato con apparecchi veri, è elencato nelle [limitazioni note](https://github.com/OE2WAO/hamterm/blob/main/docs/bekannte-einschraenkungen.md) (in tedesco, piuttosto tecniche).

Hai trovato un errore? Ecco come [segnalarlo](../settings/diagnostics#report).
