# Modem esterno (ARDOP, VARA)

Con **[[po_kind_ext_modem]]** hamterm comanda un programma modem che usa da sé la scheda audio. Il modem genera i toni, ripete quello che arriva danneggiato e adatta la velocità al collegamento. Tu usi come sempre il terminal, la posta via radio e il trasferimento di file.

::: info Dalla versione 0.9.8
Le versioni precedenti non hanno questo tipo di porta.
:::

::: warning Non ancora provato con un modem vero
Finora questo tipo di porta è stato provato solo con un modem simulato, non con ARDOP o VARA veri e non via radio. Segui con attenzione le prime connessioni. I resoconti sono benvenuti, preferibilmente come [segnalazione su GitHub](https://github.com/OE2WAO/hamterm/issues).
:::

## Quale modem?

| [[po_em_type]] | Uso | Sistema operativo | Costo |
|---|---|---|---|
| **ARDOP** | HF | Windows, Linux, Raspberry Pi | gratuito (programma [ardopcf](https://github.com/pflarue/ardop)) |
| **VARA HF** | HF | Windows, in Linux con wine | più lento senza licenza |
| **VARA FM** | VHF/UHF in FM | Windows, in Linux con wine | più lento senza licenza |

VARA è di EA5HVK ed è disponibile sul [sito dello sviluppatore](https://rosmodem.wordpress.com/). Secondo la pagina del progetto lo sviluppo di ardopcf è terminato, ma il programma è ancora disponibile.

Le due stazioni di una connessione hanno bisogno dello stesso modem. ARDOP e VARA non si capiscono né tra loro né con il normale Packet Radio.

## Che cosa cambia rispetto al Packet Radio

- **Una connessione per porta.** Una seconda richiesta di connessione viene rifiutata.
- **Nessun digipeater.** Si prosegue solo attraverso i nodi.
- **Niente beacon e niente APRS** su questa porta.
- **Trasferimenti lunghi:** se su un collegamento molto lento per due minuti non passa alcun blocco, YAPP e DIDADIT si interrompono.

## Configurare ARDOP

![Modulo per ARDOP](/shots/it/form-ardop.png)

### Passo 1: preparare ardopcf

1. Scarica ardopcf dalla [pagina dei download](https://github.com/pflarue/ardop/releases/latest) e mettilo in una cartella tutta sua.
2. Collega la radio e accendila.
3. Avvia una volta `ardopcf` in un terminale. In Windows mostra un elenco numerato dei dispositivi audio.
4. Annota i numeri della tua radio, prima quello di registrazione (capture), poi quello di riproduzione (playback). In Linux usi invece nomi come `plughw:1,0`.
5. Chiudi ardopcf con `Ctrl` + `C`.

### Passo 2: creare la porta

1. Scegli **[[po_kind]]**: **[[po_kind_ext_modem]]** e inserisci un nome.
2. Scegli ARDOP in **[[po_em_type]]**. L'indirizzo `127.0.0.1` e la porta 8515 sono giusti se il modem funziona sullo stesso computer.
3. Imposta la **[[po_em_bandwidth]]**. 500 Hz è un buon inizio.
4. Imposta **[[po_sc_ptt]]**, vedi [sotto](#ptt).
5. Se deve essere hamterm ad avviare il modem, inserisci il percorso di ardopcf in **[[po_em_program]]** e, per esempio, `{port} 1 1` in **[[po_em_args]]**. Al posto degli uno metti i tuoi numeri del passo 1.
6. Fai clic su **[[po_add]]** e conferma la domanda sul programma modem.

::: tip I numeri possono cambiare
In Windows i numeri dei dispositivi audio cambiano quando ricolleghi apparecchi USB o spegni e riaccendi la radio. Se il modem all'improvviso non sente nulla, controlla prima quelli.
:::

## Configurare VARA

![Modulo per VARA HF](/shots/it/form-vara.png)

### Passo 1: preparare VARA

1. Installa VARA HF o VARA FM e avvialo una volta a mano.
2. In VARA scegli i dispositivi audio della tua radio e regola il livello.
3. Controlla in VARA quale porta TCP è impostata per i comandi. hamterm si aspetta 8300.

### Passo 2: creare la porta

1. Scegli **[[po_kind]]**: **[[po_kind_ext_modem]]** e inserisci un nome.
2. Scegli VARA HF o VARA FM in **[[po_em_type]]**.
3. Inserisci il valore di VARA in **[[po_em_port]]**.
4. Per VARA HF imposta la **[[po_em_bandwidth]]**. Con VARA FM questo campo non c'è: la imposti in VARA.
5. Imposta **[[po_sc_ptt]]**, vedi [sotto](#ptt).
6. Fai clic su **[[po_add]]**.

> [[po_hint_ext_modem_vara]]

## PTT: modem o hamterm {#ptt}

> [[po_em_hint]]

| Chi comanda il trasmettitore? | Impostazione in hamterm | Impostazione nel modem |
|---|---|---|
| Il modem | [[po_sc_ptt_none]] | RTS, CAT o quello che serve alla tua radio |
| hamterm | RTS, DTR, CI-V o CM108 | nessun PTT |

Le nuove porte partono con **[[po_sc_ptt_none]]**. È allora il modem a dover comandare il trasmettitore. Se deve farlo hamterm, la pagina [PTT](./ptt) descrive i singoli tipi.

Quando è hamterm a comandare il trasmettitore, interrompe la trasmissione al più tardi dopo 30 secondi. Attiva comunque sulla radio il limite di tempo di trasmissione (TOT): se il programma termina in modo imprevisto, altrimenti il trasmettitore può restare acceso.

## Far avviare il modem da hamterm {#program}

Se in **[[po_em_program]]** c'è un programma, hamterm lo avvia quando si apre la porta e lo chiude quando si chiude. Se il modem è già in funzione, hamterm lo usa e poi lo lascia attivo.

- **[[po_em_cmdline]]** mostra che cosa verrà eseguito.
- Se negli argomenti c'è un percorso con spazi, mettilo tra virgolette doppie.
- Per un programma nuovo o modificato hamterm chiede conferma in una finestra separata. Conferma solo quello che hai inserito tu. Senza conferma non viene salvato nulla.
- Dopo il ripristino di un backup, di solito devi inserire di nuovo programma e argomenti. Così il backup di qualcun altro non può avviare un programma sconosciuto.

| Sistema | Modem | [[po_em_program]] | [[po_em_args]] |
|---|---|---|---|
| Windows | ARDOP | `C:\ardop\ardopcf.exe` | `{port} 1 1` |
| Linux | ARDOP | `/usr/local/bin/ardopcf` | `{port} plughw:1,0 plughw:1,0` |
| Windows | VARA | percorso di `VARA.exe` o `VARAFM.exe` | vuoto |
| Linux | VARA | `wine` | percorso del file exe |

## Connessioni in arrivo {#incoming}

In partenza la porta non accetta chiamate. Se vuoi cambiarlo, attiva **[[po_em_listen]]**. [[po_em_listen_d]] Si trova in **[[nav_settings]] › [[set_station]] › [[set_incoming]]**.

Sei raggiungibile con gli SSID spuntati per questa porta. Di questi il modem ne conosce al massimo 11 con ARDOP e 5 con VARA.

## I campi

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_em_type]] | Programma modem delle due stazioni | ARDOP | ARDOP, VARA HF, VARA FM |
| [[po_em_host]] | Computer su cui funziona il modem | 127.0.0.1 (questo computer) | nome, IPv4 o IPv6 |
| [[po_em_port]] | Porta TCP per i comandi. La porta dati è sempre quella successiva: «[[po_em_data_port]]» | ARDOP 8515, VARA 8300 | da 1 a 65534 |
| [[po_em_bandwidth]] | Larghezza massima del segnale. Più larga è più veloce, ma richiede un collegamento migliore e più spazio in banda. | ARDOP 500, VARA HF 2300 | ARDOP 200, 500, 1000, 2000; VARA HF 500, 2300, 2750 |
| [[po_em_attempts]] | Solo ARDOP: quante volte il modem chiama la stazione remota | 5 | da 2 a 15 |
| [[po_em_listen]] | vedi [sopra](#incoming) | disattivato | attivo, disattivato |
| [[po_sc_ptt]] | vedi [sopra](#ptt) | [[po_sc_ptt_none]] | cinque tipi |
| [[po_em_program]] | [[po_em_program_d]] Con VARA: [[po_em_program_d_vara]] | vuoto | fino a 300 caratteri |
| [[po_em_args]] | [[po_em_args_d]] Con VARA: [[po_em_args_d_vara]] | vuoto | fino a 300 caratteri |

I [parametri del TNC](./parameters#tnc) qui non ci sono, perché se ne occupa il modem. Dei valori avanzati resta solo **[[po_paclen]]**.

::: warning Larghezza di banda e band plan
Rispetta la larghezza di banda consentita dal band plan per la tua frequenza. In HF 2300 o 2750 Hz non sono ammessi ovunque.
:::

## Modem su un altro computer

Inserisci il suo indirizzo in **[[po_em_host]]** e lascia vuoto **[[po_em_program]]**, perché hamterm avvia programmi solo sul proprio computer. Nel firewall dell'altro computer apri entrambe le porte, quindi con ARDOP 8515 e 8516.

::: danger Nessuna protezione dell'accesso
Chiunque raggiunga le porte del modem può trasmettere con la tua radio. Usa questa soluzione solo nella tua rete e non aprire mai le porte verso internet.
:::

## Problemi frequenti

- **Il programma modem non è stato trovato:** il percorso in **[[po_em_program]]** è sbagliato.
- **Il programma modem è stato avviato ma non risponde:** hamterm aspetta 15 secondi. Con ARDOP controlla che `{port}` sia all'inizio degli argomenti; con VARA che lì sia impostata la stessa porta.
- **La porta non diventa verde, senza un programma inserito:** il modem è in funzione? Indirizzo e porta sono giusti?
- **Il modem trasmette, la radio no:** il PTT non è impostato da nessuna delle due parti, vedi [PTT](#ptt).
- **Nessuno riesce a chiamarti:** **[[po_em_listen]]** è attivo, e la regola in **[[set_incoming]]** ammette le chiamate?
- **La disconnessione richiede tempo:** hamterm aspetta che il modem abbia inviato tutto. Se chiudi una seconda volta, la connessione termina subito.
