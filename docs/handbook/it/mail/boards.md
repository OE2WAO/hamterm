# Rubriche

Le rubriche sono aree pubbliche di una BBS, un po' come una bacheca. I messaggi vengono passati da una BBS all'altra e tutti possono leggerli.

## Abbonarsi a una rubrica

1. Fai clic in basso a sinistra su **[[mail_manage_boards]]**.
2. In **[[mg_max_age]]** stabilisci fino a quando risale il primo recupero. In partenza sono 30 giorni.
3. Cerca la rubrica e attivala.

![Gestione delle rubriche](/shots/it/mail-boards.png)

hamterm recupera l'elenco via TCP. Se hai solo la radio, inserisci il nome in **[[mg_manual]]** esattamente come lo mostra la BBS e fai clic su **[[mg_manual_add]]**.

Abbonati solo a quello che leggi davvero. Via radio ogni rubrica costa tempo di trasmissione. Se la disattivi, hamterm non recupera più nulla di nuovo.

## Leggere

Fai clic sulla rubrica a sinistra. All'inizio vedi solo i titoli; hamterm recupera il testo quando apri un messaggio.

- **[[mail_load_older]]** recupera altri titoli del passato.
- Una riga come «12 titoli non recuperati – carica» indica una lacuna. Un clic la colma.
- **[[mail_board_full]]** nel menu del tasto destro recupera tutti i titoli della rubrica. Via radio hamterm mostra prima quanto tempo ci vuole all'incirca.

L'eliminazione rimuove un messaggio solo dal tuo computer.

## Scrivere un messaggio pubblico

::: warning Pubblico
Un messaggio in una rubrica può essere letto da tutti e viene diffuso ampiamente. Non puoi ritirarlo.
:::

::: info Stato delle prove
L'invio di messaggi pubblici non è ancora stato confermato con una BBS vera. Dopo il primo, controlla nella BBS che sia arrivato correttamente.
:::

1. Apri la rubrica e fai clic su **[[mail_new_post]]**. Per rispondere usa **[[mail_reply_board]]** nel messaggio aperto.
2. Controlla **[[mail_board]]** e **[[mail_dist]]**.
3. Scrivi oggetto e testo e fai clic su **[[mail_send]]**.

La **distribuzione** decide fin dove arriva il messaggio. Sceglila piccola quanto basta:

| Distribuzione | Portata |
|---|---|
| `OE` | Austria |
| `DL` | Germania |
| `EU` | Europa |
| `WW` | tutto il mondo |

hamterm propone la distribuzione che hai usato l'ultima volta in questa rubrica, altrimenti `OE`. Quali altre esistano nella tua zona lo sa il sysop della tua BBS.

**[[mail_reply_personal]]** scrive solo all'autore, non nella rubrica.
