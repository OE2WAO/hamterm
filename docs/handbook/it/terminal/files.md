# Trasferire file

Invii file e immagini direttamente su una connessione esistente, a una BBS o a un'altra stazione. Un file può avere al massimo 10 MB.

::: warning Stato delle prove
AutoBIN, DIDADIT e YAPP sono stati realizzati in base alle descrizioni di questi metodi e verificati con stazioni simulate. Con BBS vere, TNT e LinPac non sono ancora stati provati a fondo. Prova prima con un file piccolo.
:::

## Inviare un file

![Finestra per trasferire un file](/shots/it/transfer.png)

1. Collegati alla stazione remota.
2. Prepara la stazione remota a ricevere. Che cosa serve è indicato in basso nella finestra e nella [tabella](#methods).
3. Fai clic sulla graffetta accanto al campo di immissione.
4. Scegli **[[xfer_file]]**, **[[xfer_method]]** e **[[xfer_compression]]**.
5. Fai clic su **[[xfer_send]]**.

Puoi anche trascinare un file sulla finestra o incollare un'immagine con `Ctrl` + `V`. La finestra di trasferimento si apre allora da sola.

L'avanzamento è visibile sopra il campo di immissione, insieme a **[[xfer_abort]]**.

## Quale metodo? {#methods}

| Metodo | Adatto a | Prima, alla stazione remota | Riprende dopo un'interruzione |
|---|---|---|---|
| **[[xfer_proto_hamterm]]** | altre stazioni hamterm in [modo hamterm](./hamterm-mode) | niente | sì |
| **[[xfer_proto_autobin]]** | la maggior parte delle BBS e dei terminali | il comando di invio alla BBS, per esempio `S OE0AAA Titolo` | no |
| **[[xfer_proto_didadit]]** | OpenBCM | `S …`; per leggere, una volta `ALTER BINMODE DIDADIT` | sì |
| **[[xfer_proto_yapp]]** | LinPac, TNT, area file di OpenBCM | per esempio `:yapp` con LinPac o `FS YPUT nome` con OpenBCM | sì |

Se non sai che cosa supporta la stazione remota, comincia con **[[xfer_proto_autobin]]**.

In modo hamterm è disponibile solo **[[xfer_proto_hamterm]]** e gli altri sono bloccati. Altrimenti è il contrario, e la finestra ne indica il motivo.

## Compressione

| [[xfer_compression]] | Quando |
|---|---|
| **[[xfer_c_none]]** | per i file già compressi, come ZIP, JPG o PDF |
| **[[xfer_c_zip]]** | per tutto il resto. Il destinatario riceve un file ZIP. |
| **[[xfer_c_huffman]]** | solo verso TNT, LinPac, GP o hamterm, non verso OpenBCM. Non è possibile con DIDADIT. |

hamterm contrassegna la scelta adatta con **[[xfer_suggested]]**.

## Immagini {#images}

Con JPG e PNG puoi ridurre l'immagine prima di inviarla. In partenza sono selezionati 640 pixel e qualità media. La finestra mostra subito quanto sarà grande l'immagine e quanto tempo richiede all'incirca. **[[xfer_img_asis]]** invia l'originale.

Una foto presa direttamente dal telefono ha spesso diversi megabyte: a 1200 baud ci vogliono ore. Ridotta, è questione di minuti.

## Ricevere file

Quando la stazione remota annuncia un file, hamterm lo accetta da solo. Il file finisce nella cartella `hamterm` all'interno della cartella dei download. I file esistenti non vengono mai sovrascritti: quello nuovo riceve un numero. **[[xfer_open_folder]]** te lo mostra.

Puoi cambiarlo in **[[nav_settings]] › [[set_terminal]] › [[set_transfer]]**:

- **[[tr_dir]]**: un'altra cartella
- **[[tr_autobin]]**: se è disattivato, tutto compare solo come testo.

::: warning Attenzione ai file altrui
Apri programmi e documenti solo se ti fidi del mittente. hamterm non controlla il contenuto e non apre nulla da solo.
:::

### 7plus

Alcune BBS distribuiscono i file come testo 7plus in più parti. Leggi semplicemente le parti una dopo l'altra, per esempio con `R 123`. hamterm le raccoglie e ricompone il file appena ci sono tutte.

## Problemi frequenti

- **Il trasferimento aspetta e si interrompe dopo 2 minuti:** la stazione remota non era pronta a ricevere o non supporta il metodo. Controlla il comando nella [tabella](#methods).
- **La BBS non reagisce dopo che hai annullato AutoBIN:** aspetta ancora il resto del file. Chiudi la connessione e ricollegati.
- **Dopo l'annullamento per un po' non arriva testo:** la stazione remota sta ancora inviando dati, che hamterm scarta. Fai prima a disconnetterti.
- **[[xfer_res_crc_bad]]:** chiedi di inviare di nuovo il file.
- **La ricezione si è interrotta a metà:** chiedi di inviare di nuovo lo stesso file. Con DIDADIT, YAPP e in modo hamterm riprende dallo stesso punto. **[[xfer_discard]]** cancella la parte ricevuta se non ti serve più.
