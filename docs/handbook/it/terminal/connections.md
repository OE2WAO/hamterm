# Connessioni

Come collegarsi la prima volta è spiegato in [Prima connessione](../start/first-connection). Qui trovi tutto il resto.

## Stabilire una connessione

`Ctrl` + `N`, `Esc` o il **+** accanto alle schede aprono **[[nc_title]]**.

![Finestra per una nuova connessione](/shots/it/new-connection.png)

| Campo | Significato |
|---|---|
| [[nc_target]] | Nominativo della destinazione, di solito con un SSID. Dal secondo carattere in poi hamterm propone i contatti corrispondenti, `↓` ne sceglie uno. |
| [[nc_from]] | Il tuo nominativo. Questo campo c'è solo se hai più sottoconfigurazioni. |
| [[nc_via]] | Percorso attraverso digipeater e nodi, vedi [sotto](#path). Vuoto significa diretto. |
| [[nc_port]] | Porta usata per la connessione. hamterm propone quella dei tuoi contatti o l'ultima usata per questa stazione. |

Un clic su un nominativo nella cronologia apre la stessa finestra con il nominativo già inserito.

**Due volte con la stessa stazione:** se esiste già una connessione, per la seconda hamterm usa automaticamente un altro dei tuoi SSID. La finestra indica quale. Per questo nella sottoconfigurazione devono essere spuntati più SSID.

## Digipeater e nodi {#path}

| | Digipeater | Nodo |
|---|---|---|
| Che cosa fa | ripete i tuoi pacchetti senza modificarli | accetta la tua connessione e ne apre una propria verso la destinazione successiva |
| Come si scrive | `V OE0BBB` | `OE0BBB` |
| Adatto a | percorsi brevi con buona ricezione | anche percorsi lunghi, perché ogni tratto ripete per conto suo |

Separa più voci con virgole o spazi, nell'ordine dal primo passo alla destinazione:

| Voce | Percorso |
|---|---|
| `V OE0BBB` | attraverso il digipeater OE0BBB direttamente alla destinazione |
| `OE0BBB` | al nodo OE0BBB, da lì alla destinazione |
| `V OE0BBB, OE0XBB` | attraverso il digipeater OE0BBB al nodo OE0XBB, da lì alla destinazione |
| `OE0XBB, !BBS` | al nodo OE0XBB, poi lì viene inviato il comando `BBS` |

- `V` vale solo per la voce che segue subito dopo. Ogni passo può avere al massimo otto digipeater.
- Un comando con `!` sta sempre alla fine e richiede un nodo prima di sé.
- Con ARDOP e VARA non ci sono digipeater, solo nodi.

Mentre hamterm costruisce il percorso, l'immissione è bloccata e la cronologia mostra a che punto è. Se un nodo non riesce a proseguire, hamterm ti dice quale. Resti allora collegato all'ultimo nodo raggiunto e puoi continuare a mano da lì. Se un nodo non comunica nulla, hamterm aspetta 2 minuti.

::: tip Salvare il percorso
Inserisci il percorso in **[[sv_f_path]]** nei tuoi contatti. hamterm lo compila poi da solo quando ti colleghi.
:::

Puoi anche procedere a mano da un nodo all'altro: collegati al nodo e scrivi lì `C OE0XBB-8`. Quando il nodo segnala la nuova connessione, la scheda mostra la nuova destinazione.

## Lavorare con le schede

- Con i tasti da `F1` a `F12` o con un clic cambi scheda.
- Per spostare una scheda, trascinala con il mouse.
- Il numero sulla scheda indica i nuovi testi che non hai ancora visto. Il numero alla voce **[[nav_terminal]]** a sinistra è la somma di tutte le schede.

| Punto sulla scheda | Stato |
|---|---|
| verde | collegato |
| giallo | connessione o disconnessione in corso |
| vuoto | disconnesso |

## Disconnettersi

**[[term_disconnect]]**, la **×** sulla scheda o `Ctrl` + `D` chiudono la connessione. Prima hamterm invia quello che è ancora in attesa e aspetta la conferma fino a 30 secondi. Se chiudi una seconda volta, la connessione termina subito.

Esci comunque da una BBS con il suo comando, per esempio `B` o `Q`. Alcune solo così memorizzano che cosa hai letto.

La scheda resta poi aperta, così puoi rileggere la cronologia:

- **[[term_reconnect]]** ricollega per lo stesso percorso, compresi i nodi a cui ti eri collegato a mano. In questo caso hamterm scrive da solo i comandi ai nodi.
- **[[term_reconnect_other]]** apre la finestra con destinazione, percorso e porta dell'ultima connessione.
- Un altro clic su **×** chiude la scheda.

## Avvisi quando hamterm è in secondo piano

In partenza, quando arriva qualcosa lampeggia l'icona nella barra delle applicazioni. In **[[nav_settings]] › [[set_program]] › [[set_notify]]** puoi attivare una notifica, un contatore nel titolo della finestra e un suono. Se la notifica o il suono sono attivi, sopra la cronologia compare una campanella con cui silenzi la singola scheda.

## Problemi frequenti

| Messaggio | Significato e rimedio |
|---|---|
| [[sys_disconnected]] ([[reason_Timeout]]) | La stazione remota non risponde. Controlla nominativo, SSID, percorso e frequenza. Guarda nel monitor se senti qualcosa. |
| [[sys_disconnected]] ([[reason_Refused]]) | La stazione è raggiungibile ma non accetta la connessione, per esempio perché è occupata. |
| [[sys_reset]] | La connessione è stata ristabilita. Controlla se il tuo ultimo testo è arrivato, oppure invialo di nuovo. |
| [[nc_all_off]] | Fai clic sulla porta nella barra del titolo e scegli **[[port_enable]]**. |

Se la causa è la porta, vedi la [ricerca guasti delle porte](../ports/troubleshooting).
