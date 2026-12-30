# Parametri

I valori predefiniti vanno bene per la maggior parte delle stazioni. Cambia qualcosa qui solo se hai un motivo, e sempre **un valore alla volta**. Così vedi che cosa ha aiutato.

## Che cosa devo cambiare?

| Sintomo | Valore | Direzione |
|---|---|---|
| La stazione remota ti sente ma capisce solo alcuni pacchetti | [[po_tnc_txdelay]] | più alto |
| Trasmetti spesso insieme ad altri | [[po_tnc_persist]] | più basso |
| Gli ultimi pacchetti arrivano rovinati alla stazione remota | [[po_tnc_txtail]] | più alto |
| Molte ripetizioni su un collegamento scarso | [[po_paclen]] | più basso |
| Molte ripetizioni su un canale molto occupato | [[po_maxframe]] | più basso |
| Le lettere accentate appaiono sbagliate alla stazione remota | [[po_charset]] | vedi [set di caratteri](#charset) |

## [[po_tnc]] {#tnc}

Stabiliscono quando e per quanto tempo il trasmettitore è acceso. Ci sono per KISS e scheda audio, non per AXUDP.

**Con KISS** è attivo **[[po_tnc_device]]**: [[po_tnc_device_d]] Disattivalo solo se deve essere hamterm a impostare i valori. hamterm non può rileggerli dall'apparecchio. Per i tuoi valori:

> [[po_tnc_hint]]

**Con la scheda audio** i valori valgono sempre, perché il TNC è hamterm stesso.

| Campo | Significato | Predefinito | Effetto |
|---|---|---|---|
| [[po_tnc_txdelay]] | Attesa tra l'accensione del trasmettitore e i dati | 300 | **più alto:** più sicuro se trasmettitore o ricevitore commutano lentamente<br>**più basso:** più veloce, ma l'inizio dei pacchetti può andare perso |
| [[po_tnc_txtail]] | Quanto resta acceso il trasmettitore dopo i dati | 10, scheda audio 50 | **più alto:** la fine del pacchetto esce in modo sicuro<br>**più basso:** fa risparmiare tempo |
| [[po_tnc_duplex]] | Trasmette senza aspettare che il canale sia libero | disattivato | vedi avviso |

I tempi vanno da 0 a 2550 ms. **[[po_tnc_persist]]** e **[[po_tnc_slottime]]** si trovano più in basso, in [[po_advanced]], vedi [Accesso al canale](#access).

::: warning [[po_tnc_duplex]] solo con frequenze separate
Attivalo solo se trasmetti su una frequenza e ricevi su un'altra. Altrimenti trasmetti sopra le altre stazioni.
:::

**Trovare un buon TX delay:** comincia con 300 ms. Se funziona tutto, scendi a passi di 50 ms finché non compaiono ripetizioni, poi torna indietro di due passi.

Se una radio Kenwood comunica dei valori all'apertura della porta, il modulo li mostra: «[[port_dev_title]]».

## [[po_radio_baud]]

Questo campo c'è con KISS. [[po_radio_baud_hint]] **Non** modifica il TNC. Fanno eccezione le [radio Kenwood](./kenwood), in cui hamterm imposta così anche la velocità della radio.

## [[po_charset]] {#charset}

[[po_charset_hint]] La ricezione non cambia.

| Scelta | Quando? |
|---|---|
| [[cs_Utf8]] | Predefinito per le nuove porte. Per i programmi attuali, anche per emoji e altre scritture |
| [[cs_Windows1252]] | se alla stazione remota le lettere accentate appaiono come due caratteri sbagliati |
| [[cs_Cp437]] | BBS meno recenti e programmi DOS |

## [[po_advanced]] {#ax25}

Apri la sezione in fondo al modulo. Questi valori regolano come le connessioni trasferiscono i dati e rimediano agli errori.

![Impostazioni avanzate](/shots/it/form-advanced.png)

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_paclen]] | Lunghezza di un pacchetto. Quelli corti passano più facilmente sui collegamenti scarsi, quelli lunghi sono più veloci su quelli buoni. | 256 | da 1 a 256 |
| [[po_maxframe]] | Quanti pacchetti partono prima che hamterm aspetti una conferma | 4 | da 1 a 7 |
| [[po_n2]] | Quante volte hamterm riprova senza risposta prima di considerare fallita la connessione | 10 | da 1 |
| [[po_t1]] | Attesa di una conferma finché non ci sono misure | 3000 | tra minimo e massimo |
| [[po_t1min]] | Attesa più breve | 1000 | da 1000 |
| [[po_t1max]] | Attesa più lunga | 30000 | fino a 30000 |
| [[po_t3]] | Dopo questo tempo di silenzio hamterm chiede se la stazione remota c'è ancora | 180000 | da 10000 |

**[[po_defaults]]** ripristina i valori predefiniti.

### Cambiare i valori durante una connessione {#live}

Non devi disconnetterti per provare i valori: [[po_live_hint]]

| Che cosa cambi | Da quando vale |
|---|---|
| Valori della tabella qui sopra | subito, anche per le connessioni in corso |
| Persistence, slot time, [[po_tnc_txdelay]], [[po_tnc_txtail]], [[po_sc_tx_level]] | dalla trasmissione successiva |
| Apparecchio, PTT, indirizzo, modem compreso FX.25 | la porta si riavvia e le connessioni aperte terminano. hamterm ti avvisa prima |

Con KISS c'è un'eccezione: se riattivi **[[po_tnc_device]]**, la porta si riavvia, perché i valori già inviati non si possono ritirare. A seconda del TNC devi poi riavviarlo tu, perché tornino validi i suoi valori.

Con un modem esterno questo vale solo per [[po_paclen]]; le altre impostazioni riavviano la porta.

### Accesso al canale: persistence e slot time {#access}

Questi due valori ci sono per le porte KISS e con scheda audio. Con KISS all'inizio sono bloccati: [[po_access_device]]

I modem aggiuntivi di una scheda audio non hanno questi campi: [[po_access_base]]

> [[po_access_hint]]

| Campo | Significato | Predefinito | Effetto |
|---|---|---|---|
| [[po_tnc_persist]] | Quanto facilmente hamterm trasmette su un canale libero | 63 | **più alto:** trasmette prima, più collisioni<br>**più basso:** aspetta più spesso, più rispettoso degli altri |
| [[po_tnc_slottime]] | Pausa prima di verificare di nuovo se può trasmettere | 100 | **più alto:** più calmo<br>**più basso:** reagisce più in fretta |

Il valore 63 significa: su un canale libero, ogni verifica porta a una trasmissione con una probabilità di circa il 25 %. 255 significa: subito.

| Uso | Persistence | Slot time |
|---|---|---|
| APRS e accessi con più stazioni | 63 | 100 ms |
| canale tranquillo, poche stazioni | 128 | da 50 a 100 ms |
| solo tu e un'altra stazione | 192 | da 20 a 30 ms |

hamterm non adatta da solo questi valori. Con una persistence alta su un canale condiviso, le stazioni si sovrappongono più spesso, e ogni ripetizione costa più tempo di quanto si guadagni.

### Alla maggior parte pensa hamterm

- **Attesa T1:** hamterm misura quanto impiegano le risposte e adatta di continuo l'attesa. Il valore iniziale vale solo per i primi pacchetti. Con la scheda audio l'attesa si ferma mentre il canale è occupato; il traffico di altre stazioni la allunga al massimo a circa il doppio. Non supera mai i 30 secondi.
- **Numero di pacchetti:** se si perdono pacchetti, hamterm ne invia meno alla volta e poi risale gradualmente fino a **MAXFRAME**.

### Valori consigliati

| Collegamento | PACLEN | MAXFRAME |
|---|---|---|
| HAMNET (AXUDP) | 256 | da 4 a 7 |
| 9600 baud, buon collegamento | 256 | da 4 a 7 |
| 1200 baud, buon collegamento | 256 | 4 |
| 1200 baud, debole o molto occupato | da 64 a 128 | da 1 a 2 |
| 300 baud, HF | da 32 a 64 | da 1 a 2 |

Sono valori indicativi da provare.
