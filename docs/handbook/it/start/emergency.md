# Per le emergenze

hamterm è pensato in modo particolare anche per le comunicazioni di emergenza: deve trasmettere le informazioni in modo affidabile quando gli altri mezzi non funzionano più, ed esserti così familiare dall'uso quotidiano che in emergenza ogni gesto venga spontaneo.

::: danger Non sostituisce la chiamata di emergenza
Se il telefono funziona, chiama prima i servizi di emergenza: in Europa il 112. hamterm non allerta i soccorsi e non garantisce che un messaggio arrivi.
:::

## Prepararsi

Quello che configuri adesso, dopo non ti mancherà:

1. **Un collegamento radio senza rete:** configura almeno una [porta](../ports/) che funzioni direttamente via radio e provala. HAMNET serve solo finché i suoi nodi hanno corrente.
2. **Altre stazioni:** crea i [contatti](../contacts/) delle stazioni importanti, con porta e percorso.
3. **Mappe:** visualizza la tua zona a tutti i livelli di zoom che ti servono. Così la mappa è disponibile anche [senza rete](../aprs/sources).
4. **La tua posizione:** inseriscila in [Configurare APRS](../aprs/setup#station). Senza di essa mancano distanza e direzione, e i beacon di emergenza ricevuti via NET non fanno scattare l'allarme.
5. **Chiavi:** confrontate prima, di persona, il [codice di controllo](../terminal/hamterm-mode#signature). Se vi serve la [protezione del contenuto](../terminal/hamterm-mode#emergency), attivatela su tutti i computer.
6. **Backup:** tieni un [backup](../settings/backup) su una chiavetta USB, insieme al programma di installazione.
7. **Alimentazione:** prevedi che manchi la corrente anche al computer e al suo alimentatore, non solo alla radio.

Questo manuale si trova su internet. Stampa le pagine che ti servirebbero in emergenza.

## Esercitarsi

- Invia `!TESTALARM!` nel commento del tuo beacon oppure come messaggio. hamterm mostra agli altri un **[[aprs_emg_test]]** in arancione. Annuncialo prima e togli la parola chiave dopo la prova.
- Non usare mai il segnale di emergenza vero per le prove.
- Stacca una volta il cavo di rete e lavora solo via radio.
- Usa hamterm anche tutti i giorni. Quello che fai spesso ti riesce anche sotto pressione.

## In caso di emergenza

### Ricevi una segnalazione di emergenza

1. hamterm apre la mappa e mostra il [messaggio di emergenza](../aprs/map#emergency). Con **[[aprs_emg_ack]]** fai tacere il suono.
2. Copia la posizione con **[[aprs_emg_copy]]** e comunicala ai servizi di emergenza.
3. Chiedi con **[[aprs_emg_msg]]**: che cosa è successo, quante persone sono coinvolte, quale aiuto serve?

Ora, testo e posizione sono anche nel [registro](../contacts/log).

### Hai bisogno di aiuto tu

1. Prova prima con la chiamata di emergenza e in fonia.
2. Se così non raggiungi nessuno, scegli in **[[aps_symbol]]** il [simbolo di emergenza](../aprs/setup#station) `\!`, oppure scrivi nel commento `!EMERGENCY!` e le informazioni più importanti.
3. Invia subito il beacon e lascialo attivo.
4. Quando l'aiuto è arrivato, togli il simbolo e la parola chiave. Le altre stazioni hamterm vedono così che l'emergenza è finita.

### Trasmettere informazioni

- Sii breve: chi, che cosa, dove, quando, che cosa serve.
- Se riguarda tutti, invia un [bollettino](../aprs/messages#bulletin-send). hamterm lo ripete da solo, ma nessuno ne conferma la ricezione.
- Segna un punto di raccolta, un pericolo o il posto di comando con un [oggetto](../aprs/objects) sulla mappa di tutti.
- Controlla la [conferma di ricezione](../terminal/) e fatti ripetere le cose importanti.
- Se il trasferimento di un file si interrompe, riavvialo. Con [DIDADIT, YAPP o in modo hamterm](../terminal/files#methods) riprende da dove si era fermato.
