# Messaggi APRS

I messaggi APRS sono brevi, al massimo 67 caratteri, e raggiungono anche le radio portatili.

::: info Tutti possono leggere
I messaggi viaggiano in chiaro via radio e di solito anche su internet. Non scrivere nulla di riservato.
:::

## Inviare un messaggio

1. Apri a destra **[[aprs_tab_messages]]**, il simbolo del fumetto.
2. Inserisci in alto il nominativo con SSID e conferma con `Invio`.
3. Scrivi il testo e invialo con `Invio`.

![Conversazione via APRS](/shots/it/aprs-messages.png)

Sotto ci sono le conversazioni avute finora, con l'ultimo messaggio e il suo stato, le più recenti in alto. Il campo di immissione cerca anche tra queste. Un clic apre una conversazione, **[[aprs_conv_all]]** torna indietro; il numero accanto conta i messaggi non letti delle altre.

È più rapido selezionare la stazione sulla mappa e fare clic su **[[aprs_detail_msg]]** o premere `M`.

Con `↑` e `↓` nel campo di immissione richiami i tuoi messaggi precedenti a questa stazione.

hamterm riscrive senza accento le lettere accentate, perché molti apparecchi non le sanno mostrare.

**Per inviare servono** nominativo e posizione, e una porta con **[[aps_col_tx]]** oppure NET con passcode, vedi [Configurare APRS](./setup).

## È arrivato?

| Indicazione | Significato |
|---|---|
| in attesa · tentativo 2 di 20 | Ancora nessuna conferma. hamterm ripete a intervalli sempre più lunghi. |
| ✓ confermato | La stazione remota lo ha ricevuto. |
| [[aprs_st_rejected]] | La stazione remota non lo accetta. |
| [[aprs_st_gave_up]] | Dopo 20 tentativi non è arrivata conferma. Ci vuole circa mezza giornata. |
| [[aprs_st_sent]] | È partita una richiesta come `?APRSP`. Non viene né confermata né ripetuta. |

- **[[aprs_msg_again]]** invia subito un'altra volta.
- **[[aprs_msg_pause]]** e **[[aprs_msg_resume]]** interrompono e riprendono le ripetizioni.
- **[[aprs_msg_discard]]** rinuncia al messaggio.

hamterm prosegue con i messaggi in sospeso anche dopo un riavvio.

## Quale via?

| [[aprs_route_label]] | Significato |
|---|---|
| **[[aprs_route_auto]]** | Via radio, se la stazione è stata ricevuta via radio negli ultimi 30 minuti, altrimenti via NET. |
| **[[aprs_route_rf]]** | solo via radio |
| **[[aprs_route_net]]** | solo attraverso il server |

Fai clic su **[[aprs_route_label]]** in alto nella conversazione per vedere la scelta. Vale per la singola conversazione e viene ricordata. Ogni messaggio inviato mostra quale via ha preso.

## Richieste {#queries}

Altre stazioni possono interrogare la tua con brevi messaggi. hamterm risponde da solo, finché nelle opzioni APRS è attivo **[[aps_queries]]** e puoi trasmettere.

| Richiesta | Risposta |
|---|---|
| `?APRSP` o `?APRS?` | la tua posizione, come beacon e come messaggio a chi la chiede |
| `?APRSS` | il tuo stato: versione del programma e commento, a tutti e come messaggio a chi lo chiede |
| `?APRST` o `?PING?` | il percorso da cui è arrivata la richiesta |
| `?APRSD` | le stazioni che hai sentito direttamente via radio negli ultimi 30 minuti |
| `?APRSH OE0BBB-9` | se e quando hai sentito questa stazione |
| `?APRSM` | invia subito un'altra volta i messaggi in sospeso per la stazione che chiede; «No messages» se non ce ne sono, oppure il numero di quelli in pausa o abbandonati («Messages on hold: 1») |
| `?APRSO` | i nomi dei tuoi [oggetti](./objects); se non ne hai, «No objects» |
| `?WX?` o `?WX` | «No weather service active», perché hamterm non invia dati meteo |
| `?IGATE?` o `?IGATE` | «No IGate service active», perché hamterm non è un IGate |
| `?VER`, `?APRSV` o `?ABOUT` | programma e versione, per esempio «hamterm 0.10.0» |
| `?APRS?` a tutti | la tua posizione, solo via radio e dopo qualche secondo |

- La risposta prende la stessa via della richiesta, radio o NET.
- Le richieste a cui è stato risposto non compaiono nella cronologia. Se hamterm non può rispondere, vedi la richiesta come un messaggio normale.
- Alla stessa richiesta di una stazione hamterm risponde al massimo ogni dieci secondi, e al massimo ogni 30 secondi se è identica e senza numero. In tutto le risposte sono al massimo dieci al minuto.
- Se sospendi il beacon con **[[aprs_bc_pause]]**, hamterm non comunica la posizione nemmeno su richiesta.

Anche tu puoi chiedere: invia alla stazione per esempio `?APRST` come messaggio. Le richieste note hamterm le invia una sola volta e senza numero, come prevede lo standard APRS. Se non arriva risposta, chiedi semplicemente di nuovo. Alcuni programmi non rispondono a `?APRSP` con un messaggio: la posizione della stazione compare allora solo sulla mappa.

## Ricevere

I messaggi per il tuo nominativo vengono confermati da hamterm, se può trasmettere. Il numero alla voce di menu **[[nav_aprs]]** indica quelli non letti. La campanella in alto a destra sulla mappa silenzia notifiche e suono.

I link web nei messaggi e nei bollettini sono cliccabili se iniziano con `http://` o `https://`.

**[[aprs_msg_delete]]** rimuove la cronologia dal tuo computer. I messaggi ancora in sospeso che contiene non vengono più inviati.

## Bollettini {#bulletins}

I bollettini sono annunci per tutti. Nessuno li conferma, chi li invia li ripete. Come inviarne uno è spiegato [sotto](#bulletin-send).

![Bollettini, prima gli avvisi](/shots/it/aprs-bulletins.png)

| Sezione | Indirizzo | Contenuto |
|---|---|---|
| **[[aprs_bln_warning]]** | `BLN1WX`, `BLN1ALERT`, `NWS-WARN` … | gruppi per meteo e pericoli |
| **[[aprs_bln_general]]** | da `BLN0` a `BLN9` | cose urgenti, di solito valide poche ore |
| **[[aprs_bln_announce]]** | da `BLNA` a `BLNZ` | avvisi di appuntamenti, spesso validi per giorni |
| Gruppo | `BLN1EQ` … | tutti gli altri gruppi, per esempio i terremoti |
| **[[aprs_bln_old]]** | | non ripetuti da un giorno, gli annunci da una settimana |

### Come sono fatti gli indirizzi {#bulletin-address}

Un bollettino non va a un nominativo ma a un indirizzo che comincia con `BLN`. hamterm mostra solo la parte che li distingue: l'identificativo a sinistra nella riga, il gruppo nell'intestazione della scheda o come titolo della sezione.

| Indirizzo | Struttura | In hamterm |
|---|---|---|
| `BLN1` | `BLN` + cifra | **[[aprs_bln_general]]**, identificativo `1` |
| `BLNA` | `BLN` + lettera | **[[aprs_bln_announce]]**, identificativo `A` |
| `BLN0FRA` | `BLN` + cifra + gruppo | gruppo `FRA`, identificativo `0` |
| `BLN1WX` | `BLN` + cifra + gruppo | **[[aprs_bln_warning]]**, gruppo `WX`, identificativo `1` |
| `NWS-WARN` | servizio meteo USA, senza `BLN` | **[[aprs_bln_warning]]**, gruppo `NWS`, identificativo `WARN` |

La cifra sta **prima** del nome del gruppo, che ha al massimo cinque caratteri. Non tutti rispettano la regola: `BLN-2137` non ha cifra e compare come gruppo `-2137`, e `BLNFRA0` sarebbe il gruppo `FRA0`, non `FRA`. Negli avvisi meteo dopo `WX` c'è spesso la zona, che compare allora a sinistra: `BLN1WXHOL` appare come `HOL`.

### Come sono ordinati

- Ogni mittente ha una scheda, con le righe nell'ordine degli identificativi.
- Se un mittente invia un nuovo testo per un identificativo, questo sostituisce il vecchio. Quelli precedenti si possono aprire sotto.
- Le novità sono in grassetto e contate accanto al simbolo. Se tra queste c'è un avviso, il numero diventa rosso. **[[aprs_bln_read]]** lo azzera.
- In partenza vedi i mittenti entro 200 km e tutto quello che è arrivato via radio. **[[aprs_bln_all]]** mostra anche il resto.
- Gli avvisi senza posizione nota compaiono sempre, così non te ne sfugge nessuno. Per gli altri bollettini senza posizione serve **[[aprs_bln_all]]**.

### Inviare un bollettino {#bulletin-send}

**[[aprs_own_new]]** apre il modulo.

![Nuovo bollettino con anteprima](/shots/it/aprs-bulletin-send.png)

1. Scegli il tipo: **[[aprs_own_kind_general]]** per le cose urgenti, **[[aprs_own_kind_announce]]** per gli appuntamenti, **[[aprs_own_kind_group]]** per un nome di gruppo concordato, per esempio la tua sezione. hamterm propone il prossimo identificativo libero.
2. Scrivi il testo. Un bollettino contiene 67 caratteri, quello più lungo viene diviso da hamterm in più bollettini. Anche andare a capo ne inizia uno nuovo.
3. Controlla indirizzo e testo in **[[aprs_own_preview]]**. Viene inviato esattamente quello, comprese le lettere accentate riscritte.
4. Scegli ogni quanto ripeterlo e la via: **[[aprs_route_rf]]**, **[[aprs_route_net]]** o **[[aprs_own_way_both]]**.
5. **[[aprs_own_send]]** lo trasmette subito. Più righe si susseguono a cinque secondi l'una dall'altra.

Per un'esercitazione metti la spunta. Davanti a ogni riga c'è allora `UEBUNG:` («esercitazione» in tedesco), perché ognuna può arrivare da sola. Per chi non conosce il tedesco aggiungi «ESERCITAZIONE» nel testo.

**[[aprs_own_title]]** mostra poi quando è prevista la prossima trasmissione e per quanto continuerà:

- **[[aprs_own_edit]]** invia un nuovo testo con lo stesso identificativo. Per gli altri sostituisce il vecchio.
- **[[aprs_own_now]]** trasmette subito un'altra volta.
- **[[aprs_own_end]]** smette. Quello che gli altri hanno già ricevuto resta da loro. Se qualcosa è finito, cambia prima il testo.
- Se nessuna via è pronta, hamterm aspetta e trasmette appena può. **[[aprs_own_failed]]** significa che non è partito nulla.

Dopo un riavvio hamterm chiede prima di continuare, perché il contenuto potrebbe non essere più attuale. Lo segnala il numero su **[[nav_aprs]]**. La prima trasmissione è annotata nel [registro](../contacts/log).

::: warning Non sostituisce la chiamata di emergenza
Nessuno conferma un bollettino, quindi non sai se qualcuno lo ha letto. In caso di pericolo chiama i servizi di emergenza e contatta direttamente le stazioni.
:::

::: warning Non sostituisce gli avvisi ufficiali
Se un avviso arriva, è corretto ed è ancora valido dipende da chi lo invia e dalla ricezione. I bollettini non fanno scattare allarmi.
:::
