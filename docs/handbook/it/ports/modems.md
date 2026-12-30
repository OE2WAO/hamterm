# Modi e modem aggiuntivi

Questa pagina riguarda le [porte con scheda audio](./soundcard). Qui stabilisci **come** vengono trasmessi i dati. Le due stazioni di una connessione devono usare lo stesso modo alla stessa velocità.

## Quale impostazione?

| Uso | [[po_md_mode]] | [[po_md_baud]] | Collegamento alla radio |
|---|---|---|---|
| VHF/UHF, normale traffico packet e APRS | [[po_md_mode_afsk]] | 1200 | microfono/altoparlante, presa dati o USB |
| HF | [[po_md_mode_afsk]] | 300 | banda laterale singola con modo dati |
| VHF/UHF, accessi veloci | [[po_md_mode_fsk]] | 9600 | solo presa dati a 9600 |
| Collegamenti propri | a scelta | 2400, 4800 o [[po_md_baud_other]] | come concordato |

::: warning 9600 baud richiede la presa giusta
L'FSK a 9600 baud non funziona attraverso microfono e altoparlante, perché i loro filtri alterano il segnale. Usa la presa dati e imposta la radio su 9600.
:::

## I campi

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_md_mode]] | Due toni (AFSK) o spostamento diretto della frequenza (FSK) | [[po_md_mode_afsk]] | |
| [[po_md_baud]] | Velocità via radio | 1200 | 300, 1200, 2400, 4800, 9600 |
| [[po_md_baud_value]] | compare con «[[po_md_baud_other]]» | | da 50 a 19200, con FSK al massimo 9600 |
| [[po_md_mid]] | Solo AFSK: punto medio tra i due toni | 1700 | toni da 100 a 6000 Hz |
| [[po_md_shift]] | Solo AFSK: distanza tra i due toni | 1000, a 300 baud 200 | toni da 100 a 6000 Hz |
| [[po_md_scrambler]] | Solo FSK. [[po_md_scrambler_d]] | attivo | attivo, disattivato |
| [[po_md_fx25]] | vedi sotto | [[po_md_fx25_off]] | disattivato, 16, 32, 64 |

A 300 e 1200 baud hamterm inserisce da solo i toni consueti. Il risultato è indicato sotto i campi: «[[po_md_tones]]», quindi 1200 Hz e 2200 Hz a 1200 baud. Per le altre velocità non c'è uno standard fisso, da qui la nota: [[po_md_hint_tones]]

## [[po_md_fx25]] {#fx25}

FX.25 aggiunge a ogni pacchetto dei dati di controllo. Con questi il ricevitore può correggere singoli errori invece di richiedere di nuovo il pacchetto. Aiuta sui collegamenti deboli o disturbati.

> [[po_md_fx25_d]]

| Scelta | [[po_paclen]]: al massimo | Quando? |
|---|---|---|
| [[po_md_fx25_off]] | 256 | buon collegamento, o stazione remota senza FX.25 |
| 16 byte di controllo | 200 | disturbi leggeri |
| 32 byte di controllo | 180 | disturbi medi |
| 64 byte di controllo | 150 | disturbi forti |

Anche l'elenco indica l'effetto: «[[po_md_fx25_on]]». Se la lunghezza del pacchetto è troppo grande, hamterm avvisa:

> [[po_md_fx25_paclen]]

La lunghezza del pacchetto si cambia nei [Parametri](./parameters#ax25).

## Modem aggiuntivo sulla stessa scheda audio {#second}

Con **[[po_kind_soundcard_modem]]** hamterm ascolta e trasmette sullo stesso canale in un secondo modo, per esempio AFSK a 1200 baud e FSK a 9600 baud insieme. Così ti raggiungono stazioni con entrambi i modi, senza che tu debba cambiare nulla.

![Modulo per un modem aggiuntivo](/shots/it/form-modem.png)

1. Configura prima completamente una porta con scheda audio. È la **[[po_md_base]]**.
2. Crea una nuova porta, **[[po_kind]]**: **[[po_kind_soundcard_modem]]**.
3. Scegli la prima porta in **[[po_md_base]]**. Se lì c'è «[[po_md_base_none]]», manca il passo 1.
4. Imposta modo, velocità e livello di trasmissione e fai clic su **[[po_add]]**.

> [[po_md_hint]]

In pratica significa:

- Ogni modem ha il proprio **[[po_sc_tx_level]]** e i propri TX delay e TX tail. [[po_md_tnc_hint]]
- Se spegni la porta base, è spento anche il modem aggiuntivo. hamterm mostra allora «[[port_base_off]]».
- Se cambi dispositivo, PTT o modo di una delle porte, si riavviano tutti i modem di questa scheda audio. Livelli e tempi valgono [senza riavvio](./parameters#live).
- La porta base si può eliminare solo quando nessun modem aggiuntivo dipende più da essa.

A parità di posizione del cursore, l'FSK sembra più debole dell'AFSK. Regola il livello separatamente per ogni modem.

## Che cosa è stato provato?

- 1200 baud sull'IC-705 via USB
- 1200, 2400, 4800 e 9600 baud su un'altra radio
- FX.25 in scambio con Direwolf tramite file audio, non ancora via radio
