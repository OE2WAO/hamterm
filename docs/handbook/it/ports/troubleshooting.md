# Ricerca guasti delle porte

Cerca il sintomo che corrisponde. Nella parte bassa sono elencati tutti i messaggi di errore del modulo.

::: tip Il monitor mostra dove si blocca
Apri il **[[nav_monitor]]**. Se vedi pacchetti di altri, la ricezione funziona. Se vedi solo i tuoi, manca la via di ritorno.
:::

## La porta non diventa verde {#not-ready}

Passa con il mouse sulla porta nella barra del titolo per vedere il motivo preciso.

| Messaggio | Causa | Rimedio |
|---|---|---|
| La porta UDP è in uso | La usa un altro programma, oppure hamterm è avviato due volte | Chiudi l'altro programma, poi **[[port_retry]]** |
| La stazione remota non si può risolvere (AXUDP) | Nome sbagliato, rete o VPN non ancora attive all'avvio, oppure indirizzo IPv6 | Controlla rete e indirizzo (solo IPv4), poi **[[port_retry]]**. Qui hamterm non riprova da solo. |
| Collegamento al TNC non riuscito | Direwolf non è in funzione, indirizzo sbagliato o firewall | Avvia Direwolf, controlla l'indirizzo e la porta 8001 |
| Apparecchio non trovato | Cavo, driver, oppure la porta seriale ha un altro numero | Accendi l'apparecchio, **[[po_rescan]]**, selezionalo di nuovo |
| L'apparecchio è in uso | Un altro programma o una seconda porta | Chiudilo lì, poi **[[port_reconnect]]** |
| L'apparecchio non si può aprire (Linux) | Manca il permesso | [[po_hint_linux]] |
| Dispositivo audio non trovato | Scheda audio scollegata o con un altro nome | Collegala, selezionala di nuovo nel modulo |
| Il PTT non si può comandare | Porta seriale sbagliata o in uso | Vedi [PTT](./ptt) |
| La frequenza di campionamento non basta per FSK | La scheda audio è impostata su un valore troppo basso | Scegli 48.000 Hz nel sistema operativo |
| [[port_base_off]] | Modem aggiuntivo senza la sua porta base | Accendi la porta base |

Se compare «[[port_base_missing]]» o «[[port_base_not_soundcard]]», scegli un'altra **[[po_md_base]]** nel modulo del modem aggiuntivo.

## Non si riceve nulla {#nothing-received}

**AXUDP**
1. Il sysop ha inserito il tuo indirizzo IP e la tua porta UDP locale?
2. Il firewall lascia passare hamterm? Il router inoltra la porta?
3. **[[po_keepalive]]** è attivo?

**KISS**
1. Il TNC o Direwolf stesso mostra che riceve? Se no, il problema è la radio o l'audio.
2. Il TNC è in modo KISS? Controlla la **[[po_init]]**.
3. **[[po_baud]]** e **[[po_channel]]** sono giusti?

**Scheda audio**
1. L'indicatore **[[po_sc_level]]** si muove? Se no, è selezionato l'ingresso sbagliato.
2. Il livello è tra −20 e −6 dBFS?
3. Con un segnale si accende **[[po_sc_dcd]]**? Se no, modo o velocità non corrispondono.
4. I miglioramenti audio del sistema operativo sono disattivati? Vedi [Scheda audio](./soundcard).

## Il trasmettitore non si accende {#no-ptt}

1. Il tuo nominativo è spuntato in **[[po_calls]]**?
2. Il canale è sempre occupato? hamterm aspetta che sia libero.
3. Scheda audio: controlla [PTT](./ptt), tipo e porta seriale.
4. KISS su TCP: a comandare il PTT è l'altro programma, per esempio Direwolf.

## Il trasmettitore si accende ma nessuno risponde {#no-answer}

1. Frequenza, nominativo e SSID della stazione remota sono giusti?
2. Il **[[po_sc_tx_level]]** è troppo alto? È la causa più frequente. Abbassalo e riprova.
3. Porta **[[po_tnc_txdelay]]** a 400 o 500 ms.
4. Le due stazioni usano lo stesso modo e la stessa velocità?
5. Ascolta con un secondo ricevitore se viene davvero trasmesso dell'audio.

## La connessione funziona ma è lenta {#slow}

1. Abbassa **[[po_paclen]]** a 128 o 64.
2. Abbassa **[[po_maxframe]]** a 1 o 2.
3. Controlla che **[[po_radio_baud]]** corrisponda al collegamento radio.
4. Alza **[[po_tnc_txdelay]]** a passi di 50 ms.

Che cosa fanno questi valori è spiegato nei [Parametri](./parameters).

## Il trasmettitore resta acceso {#stuck-ptt}

1. Spegni subito la radio.
2. Attiva sulla radio il limite di tempo di trasmissione (TOT).
3. Controlla il tipo di PTT, vedi [PTT](./ptt).

Se hamterm termina in modo imprevisto, dipende dal tipo di PTT:

- **CI-V:** la radio non riceve il comando di fine e può continuare a trasmettere. Qui non serve staccare la spina, perché la radio aspetta quel comando.
- **CM108/CM119:** il trasmettitore resta acceso finché non si stacca la spina USB.

## Messaggi nel modulo {#messages}

Questi messaggi compaiono quando salvi. La porta viene salvata solo quando tutto è corretto. Al posto delle parole tra parentesi graffe hamterm mostra il nome o il valore, per esempio il nome dell'altra porta invece di {name}.

### Tutti i tipi di connessione

| Messaggio | Rimedio |
|---|---|
| [[po_err_name]] | Ogni porta ha bisogno di un nome. |
| [[po_err_paclen]] | Predefinito: 256 |
| [[po_err_maxframe]] | Predefinito: 4 |
| [[po_err_n2]] | Predefinito: 10 |
| [[po_err_t1]] | Ripristina con **[[po_defaults]]**. |
| [[po_err_t3]] | Predefinito: 180000 |
| [[po_err_tnc]] | I valori predefiniti sono nei [Parametri](./parameters#tnc). |

### Rete (AXUDP, KISS su TCP)

| Messaggio | Rimedio |
|---|---|
| [[po_err_host]] | Inserisci l'indirizzo della stazione remota o del computer con Direwolf. |
| [[po_err_host_invalid]] | Inserisci solo l'indirizzo, senza `http://` e senza numero di porta. |
| [[po_err_host_ipv4]] | Gli indirizzi IPv6 funzionano solo con KISS su TCP e con il modem esterno. |
| [[po_err_remote]] | Il valore te lo comunica il sysop della stazione remota. |
| [[po_err_local]] | Se non è stato concordato nulla, usa lo stesso valore della destinazione. |
| [[po_err_dup_local]] | Scegli un'altra porta locale o spegni l'altra porta. |
| [[po_err_tcp_port]] | 8001 per Direwolf. |
| [[po_err_channel]] | Di solito 0. |
| [[po_err_dup_tcp]] | Per un secondo canale inserisci un altro numero di canale. |

### Porta seriale

| Messaggio | Rimedio |
|---|---|
| [[po_err_device]] | Collega l'apparecchio e fai clic su **[[po_rescan]]**. |
| [[po_err_dup_device]] | Spegni l'altra porta o scegli lì un altro apparecchio. |
| [[po_err_baud]] | Di solito 9600, con CI-V 115200. |
| [[po_err_init_lines]] | Inserisci i comandi del tuo TNC, vedi [KISS seriale](./kiss-serial). |

### Scheda audio e PTT

| Messaggio | Rimedio |
|---|---|
| [[po_sc_err_input]] | Scegli il dispositivo audio della radio. |
| [[po_sc_err_output]] | Scegli il dispositivo audio della radio. |
| [[po_sc_err_level]] | Comincia con il 30 %. |
| [[po_sc_err_ptt_device]] | Per regolare prima la ricezione, scegli per ora **[[po_sc_ptt_none]]**. |
| [[po_sc_err_civ_addr]] | L'indirizzo è nel menu CI-V della radio. |
| [[po_sc_err_dup_input]] | Per un secondo modo crea un [modem aggiuntivo](./modems#second). |
| [[po_sc_err_dup_output]] | Come sopra. |
| [[po_sc_err_dup_ptt]] | Ogni PTT appartiene a una sola porta. |

### Modi e modem aggiuntivi

| Messaggio | Rimedio |
|---|---|
| [[po_md_err_base]] | Crea prima una porta con scheda audio. |
| [[po_md_err_baud]] | Scegli un valore dall'elenco. |
| [[po_md_err_fsk_baud]] | Scegli al massimo 9600. |
| [[po_md_err_tones]] | Per 1200 baud: centro 1700, shift 1000. |
| [[po_md_err_dup]] | Scegli un altro modo o un'altra velocità. |
| [[po_md_err_base_used]] | Modifica o elimina prima il modem aggiuntivo. |

### Modem esterno

| Messaggio | Rimedio |
|---|---|
| [[po_em_err_port]] | ARDOP 8515, VARA 8300. |
| [[po_em_err_attempts]] | Predefinito: 5 |
| [[po_em_err_dup]] | Ogni modem appartiene a una sola porta. Per un secondo modem scegli una porta comandi più alta di almeno 2. |

## Niente di tutto questo aiuta?

Segnala il problema su [GitHub](https://github.com/OE2WAO/hamterm/issues), in inglese o in tedesco. Indica tipo di connessione, radio, sistema operativo e il testo esatto del messaggio.
