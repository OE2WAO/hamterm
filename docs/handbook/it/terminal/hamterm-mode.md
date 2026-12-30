# Modo hamterm

Quando due stazioni hamterm si collegano, passano automaticamente a un modo tutto loro. Non devi impostare nulla.

![Connessione in modo hamterm](/shots/it/hamterm-mode.png)

## Che cosa ti offre

- **Scrivere e trasferire file insieme:** puoi continuare a scrivere mentre passa un file. Anche invio e ricezione funzionano contemporaneamente.
- **Meno tempo di trasmissione:** i testi vengono compressi prima dell'invio.
- **Ripresa:** se il trasferimento di un file si interrompe, la volta dopo riprende dallo stesso punto.
- **Firma:** vedi se stai davvero parlando con la stessa stazione dell'ultima volta.
- **Lettere accentate ed emoji** arrivano sempre corrette.

::: info Tutto resta leggibile
Compressione e firma non nascondono nulla. Il metodo è [descritto pubblicamente](https://github.com/OE2WAO/hamterm-protokoll), qualsiasi stazione può leggere e il monitor di hamterm mostra il testo in chiaro.
:::

::: warning Stato delle prove
Il modo è stato verificato su un percorso radio simulato, anche con perdite. I resoconti da percorsi reali sono benvenuti, preferibilmente come [segnalazione su GitHub](https://github.com/OE2WAO/hamterm/issues).
:::

## Come riconoscerlo

- Il nominativo ha uno sfondo colorato nella scheda e davanti al campo di immissione.
- Nella cronologia compare «[[sys_hmode_on]]».
- Nella colonna informazioni, alla voce **[[info_conn_mode]]** c'è «[[info_conn_mode_active]]». Più sotto vedi anche quanto fa risparmiare la compressione.

Funziona anche attraverso i nodi. Se da lì prosegui verso un'altra stazione, il modo termina e ricomincia con la nuova, purché anche questa usi hamterm.

## È la stazione giusta? {#signature}

Ogni stazione hamterm ha una propria chiave. Lo scudo sopra la cronologia mostra che cosa sa hamterm della chiave della stazione remota:

| Colore | Significato | Che cosa fare? |
|---|---|---|
| verde | [[info_sec_sig_confirmed]] | niente |
| giallo | [[info_sec_sig_unconfirmed]] | normale la prima volta, verifica quando ne hai l'occasione |
| rosso | [[info_sec_sig_disputed]] | verificare, vedi sotto |

**Come confermare una stazione:**

1. Fai clic sullo scudo.
2. Leggetevi a vicenda il codice di controllo, al telefono o di persona. Non usate la stessa connessione, perché è proprio quella che volete verificare.
3. Se tutti gli otto gruppi coincidono, fai clic su **[[kw_match]]**.

**Rosso** significa che il nominativo usa una chiave diversa da prima. Il motivo è spesso innocuo: un nuovo computer o una reinstallazione senza la vecchia chiave. Ma potrebbe anche essere qualcun altro a usare il nominativo. Chiedi e confronta il codice di controllo. Poi scegli:

- **[[kw_add]]**: la stazione usa entrambi i computer.
- **[[kw_replace]]**: la vecchia chiave non è più valida.
- **[[kw_later]]**: non decidere ancora

::: tip Salva la tua chiave
Se usi hamterm su due computer o lo reinstalli, porta con te la tua chiave. In **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**, accanto a **[[st_key]]**, trovi i pulsanti per esportarla e importarla.
:::

## Recuperare i dati della stazione

**[[info_fetch]]** nella colonna informazioni copia nei tuoi contatti nome, località e altri dati che la stazione remota ha inserito su di sé.

Allo stesso modo qualsiasi stazione hamterm può recuperare i tuoi dati. In **[[set_nav_callsign]]** lascia vuoto quello che nessuno deve vedere.

## Disattivarlo

**[[adv_hamterm]]** in **[[nav_settings]] › [[set_program]] › [[set_advanced]]** lo disattiva, anche durante una connessione. Ti serve solo se vuoi inviare a una stazione hamterm con AutoBIN, DIDADIT o YAPP.

Con le stazioni inserite nei contatti come BBS, hamterm non avvia il modo.

## Protezione del contenuto per le emergenze {#emergency}

In caso di emergenze e catastrofi hamterm può cifrare contenuti come i dati dei pazienti. In partenza questa funzione è disattivata.

::: danger [[emg_legal_title]]
[[emg_legal_text]]
:::

**Attivarla:** attiva **[[emg_enable]]** in **[[nav_settings]] › [[set_program]] › [[set_advanced]]** e conferma l'avviso. Va fatto da entrambe le parti. Finché è attiva, in alto compare «[[emcom_title]]».

**Usarla:**

1. In modo hamterm fai clic sul lucchetto sopra la cronologia.
2. Scegli **[[enc_station]]** o una chiave di gruppo.
3. La stazione remota fa clic su **[[enc_accept]]**. Senza risposta la richiesta scade dopo 60 secondi.

Le righe protette sono contrassegnate, e anche davanti al campo di immissione compare l'indicazione che la protezione è attiva. Un clic sul lucchetto termina la protezione. Se finisce senza il tuo intervento, hamterm non invia più nulla finché non confermi **[[enc_plain_confirm]]**.

Se la chiave della stazione remota è rossa, cioè contestata, non c'è protezione del contenuto.

Le **chiavi di gruppo** sono pensate per i gruppi di comunicazione di emergenza: chi ha la chiave può leggere le connessioni del gruppo. Creala nella stessa pagina, in **[[gk_title]]**, e consegnala solo di persona.

## Problemi frequenti

| Messaggio | Significato |
|---|---|
| [[sys_hm_no_signature]] | Finora la stazione si identificava con una firma, questa volta no. Se non sai spiegartelo, chiedi. |
| [[term_unverified]] | Il valore di controllo di questa riga era sbagliato. Non fare affidamento sul suo contenuto. |
| [[tab_hm_ended_unverified]] | [[tab_hm_ended_unverified_tip]] |

**Il modo non si attiva:** è abilitato da entrambe le parti? La stazione è stata inserita per errore come BBS nei contatti?
