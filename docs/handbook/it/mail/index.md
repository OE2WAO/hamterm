# Posta: panoramica

In **[[nav_mail]]** leggi e scrivi i messaggi della tua BBS senza doverne conoscere i comandi. hamterm porta i messaggi sul tuo computer, così leggi e scrivi anche senza connessione.

![Posta con i messaggi in arrivo e un messaggio aperto](/shots/it/mail.png)

| Zona | A che cosa serve |
|---|---|
| **[[mail_box_label]]** in alto a sinistra | scegliere la casella, se hai più nominativi |
| **[[mail_route_tcp]]** e **[[mail_route_radio]]** | stato delle due vie verso la BBS, vedi [sotto](#routes) |
| **Cartelle** | [[mail_inbox]], [[mail_outbox]], [[mail_sent]], [[mail_drafts]] |
| **[[mail_boards]]** | messaggi pubblici a cui ti sei abbonato, vedi [Rubriche](./boards) |
| **Elenco** al centro | messaggi della cartella scelta, con sopra il filtro e lo stato della sincronizzazione |
| **A destra** | il messaggio aperto o il modulo per scrivere |

Se c'è ancora scritto «[[mail_disabled_title]]», fai clic su **[[ml_setup]]** e segui la guida [Configurare la posta](./setup).

## Sincronizzazione

Durante una sincronizzazione hamterm invia i tuoi messaggi, recupera quelli nuovi ed elimina nella BBS quello che hai eliminato tu. Avviene da sola all'intervallo impostato. Per farla subito, fai clic su **[[mail_sync_now]]** sopra l'elenco. Lì vedi anche quando è avvenuta l'ultima e se c'è stato un errore.

### Le vie TCP e radio {#routes}

| Punto sul pulsante | Significato |
|---|---|
| verde pieno | L'ultima sincronizzazione è passata di qui. |
| anello verde | attiva, ma l'ultima volta non usata |
| blu | Qui è in corso una sincronizzazione. |
| arancione | L'ultimo tentativo è fallito. Passa con il mouse sul pulsante per vedere il motivo. |
| nessun punto | [[mail_route_off]] o [[mail_route_unset]] |

Un clic apre un menu. Da lì attivi o disattivi la via, sincronizzi solo attraverso di essa o ne apri le impostazioni.

Se sono attive entrambe, hamterm usa prima TCP. Solo se così la BBS non è raggiungibile prosegue via radio. Una password sbagliata non provoca questo passaggio.

## Leggere

Fai clic su un messaggio per aprirlo. Quelli non letti sono in grassetto e hanno un punto.

- **[[mail_reply]]**, **[[mail_forward]]** e **[[mail_delete]]** sono sopra il testo.
- **[[mail_mark_unread]]** e **[[mail_mark_all_read]]** valgono solo in hamterm, non nella BBS.
- **[[mail_headers]]** mostra l'intestazione originale del messaggio, per esempio il suo percorso nella rete.
- `Ctrl` + `F` cerca nel testo del messaggio aperto.
- Il campo sopra l'elenco filtra per nominativo e oggetto.
- Link e nominativi nel testo sono cliccabili.

## Eliminare

| Cartella | Che cosa viene eliminato |
|---|---|
| [[mail_inbox]] | [[mail_confirm_inbox]] |
| [[mail_sent]], [[mail_boards]] | solo sul tuo computer |
| [[mail_outbox]] | Il messaggio non viene più inviato. |

## Buono a sapersi

- **Nella BBS i messaggi recuperati risultano letti.** Quando li recuperi via TCP, è la BBS stessa a segnarli.
- **I messaggi non fanno parte del backup.** Un backup contiene le impostazioni ma non la posta.
- **Più nominativi** hanno caselle, accessi e rubriche separati.
- **[[mail_gone]]** significa: il messaggio esiste ormai solo sul tuo computer.

## Per proseguire

- [Configurare la posta](./setup): accesso via HAMNET o radio
- [Scrivere e allegati](./compose)
- [Rubriche](./boards): leggere e scrivere messaggi pubblici
- [Posta via radio](./radio): risparmiare tempo di trasmissione
