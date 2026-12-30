# Terminal: panoramica

Nel **[[nav_terminal]]** parli con altre stazioni, BBS e nodi. Ogni connessione ha la sua scheda.

![Terminal con una connessione a una BBS](/shots/it/terminal.png)

| Zona | A che cosa serve |
|---|---|
| **Schede** in alto | Una connessione per scheda. Il punto mostra lo stato, il numero i nuovi testi. |
| **Barra** sotto | Percorso verso la stazione remota, **[[term_disconnect]]**, ricerca, stile e colonna informazioni |
| **Cronologia** al centro | Quello che invia la stazione remota e quello che hai inviato tu |
| **Campo di immissione** in basso | Qui scrivi. È sempre attivo, quindi puoi cominciare subito. |
| **Colonna informazioni** a destra | Dati della stazione remota e qualità della connessione. Se collegandosi la stazione indica il proprio software, questo compare in alto come etichetta grigia. |

## Scrivere e inviare

- `Invio` invia, `Maiusc` + `Invio` inizia una nuova riga.
- `Invio` nel campo vuoto invia una riga vuota. Ti serve quando una BBS chiede di premere Invio per continuare.
- `↑` e `↓` richiamano le immissioni precedenti di questa scheda.
- `Ctrl` + `Z` invia il testo con il segno di fine ^Z. Molte BBS lo usano per concludere un messaggio.
- `Ctrl` + `X` invia con il segno di annullamento ^X. Se c'è del testo selezionato, il tasto lo taglia come al solito.

Inserisci gli **emoji** con il pulsante 🙂. Se partono come emoji o in forma di testo, come `:-)`, dipende dalla connessione: te lo mostra la finestra di scelta. Nella cronologia compaiono più grandi del testo, e ancora più grandi se sono da soli su una riga.

### È arrivato?

Accanto a ogni riga inviata ne vedi lo stato:

| Segno | Significato |
|---|---|
| Orologio | [[ack_pending]] |
| Orologio giallo | La conferma manca ancora, hamterm sta ripetendo la riga. |
| Segno di spunta | [[ack_ok]] |
| – | [[ack_unconfirmed]] |
| ! | [[ack_failed]] |

Il segno di spunta significa che la stazione collegata direttamente ha ricevuto la riga. Se prosegui attraverso un nodo, a confermare è il nodo, non la destinazione dietro di esso.

La freccia accanto rimette la riga nel campo di immissione, così puoi ripeterla.

## Leggere

- `Pag su` e `Pag giù` scorrono la cronologia.
- **Link e nominativi** sono cliccabili. Un nominativo apre un menu, per esempio con **[[cm_connect]]**, da cui puoi anche aggiungere la stazione ai contatti.
- Se nel frattempo è arrivato nuovo testo, una linea sottile mostra fin dove avevi letto.
- `Ctrl` + `F` cerca nella cronologia. `Invio` passa al risultato meno recente, `Maiusc` + `Invio` a quello più recente, `Esc` chiude la ricerca.

### Leggere messaggi da un elenco

Quando una BBS (OpenBCM, BPQMail o FBB) mostra un elenco di messaggi, fai clic sui numeri di quelli che vuoi e poi su **[[read_start]]** sopra il campo di immissione. hamterm li recupera uno dopo l'altro. **[[read_stop]]** non ne richiede altri, quello in corso arriva comunque alla fine.

### Orari

Sul margine destro, in piccolo, vedi quando è arrivata una riga: le tue nel colore principale, tutto il resto in grigio. Se nello stesso secondo arrivano più righe, l'ora compare solo sulla prima. L'orologio nella barra nasconde e mostra gli orari in tutte le schede. La stessa impostazione si chiama **[[ap_term_times]]** e si trova in **[[nav_settings]] › [[set_program]] › [[set_appearance]]**.

### Due stili

**[[tstyle_messenger]]** distingue nettamente le tue righe, **[[tstyle_simple]]** mostra il testo compatto come nei programmi packet classici. Il pulsante nella barra cambia solo la scheda attuale. Lo stile predefinito per tutte le schede si chiama **[[ap_term_style]]** e si trova in **[[nav_settings]] › [[set_program]] › [[set_appearance]]**.

## La colonna informazioni

Il pulsante **[[term_info]]** mostra e nasconde la colonna. In alto c'è una riga breve con i valori della connessione:

| Indicazione | Significato |
|---|---|
| Orologio con un tempo | Quanto aspetta hamterm una conferma prima di chiedere di nuovo. |
| `U2` | Due pacchetti non sono ancora confermati. |
| `M4` | Partono fino a quattro pacchetti insieme. Se si perdono pacchetti, hamterm abbassa da solo questo valore. |
| `T1` | Prima ripetizione. Se il numero sale, il percorso è cattivo. |
| `Q3` | Tre pacchetti aspettano di essere inviati. |
| `RNR` | La stazione remota è occupata e al momento non accetta nulla. |
| `DCD` | Solo con la scheda audio: mostra se il canale è occupato in questo momento. |

Sotto trovi nome, località e distanza dai tuoi contatti, se sono noti, e i dati della connessione.

## Cronologia dopo un riavvio

hamterm salva le schede aperte con la loro cronologia e al prossimo avvio le mostra di nuovo, disconnesse. È compreso anche quello che hai scritto. Puoi disattivarlo con **[[te_restore]]** in **[[nav_settings]] › [[set_terminal]] › [[set_nav_display]]**. Lì **[[te_max_entries]]** stabilisce anche quanto conserva hamterm: da 100 a 20000 voci, 1500 in partenza.

## Tasti {#keys}

| Tasto | Effetto |
|---|---|
| `Ctrl` + `N` o `Esc` | nuova connessione |
| `Ctrl` + `D` | disconnettere |
| `Ctrl` + `F` | cercare nella cronologia |
| da `F1` a `F12` | scheda da 1 a 12 |
| `Ctrl` + `Maiusc` + `←` / `→` | spostare la scheda, quando è selezionata |
| `Pag su` / `Pag giù` | scorrere |

## Per proseguire

- [Connessioni](./connections): collegarsi, usare i nodi, disconnettersi
- [Connessioni in arrivo](./incoming): chi può chiamarti
- [Testi e comandi remoti](./texts): saluto e risposte automatiche
- [Trasferire file](./files)
- [Modo hamterm](./hamterm-mode): più funzioni tra due stazioni hamterm
