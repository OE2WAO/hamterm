# AXUDP (HAMNET)

Con **[[po_kind_axudp]]** le connessioni Packet Radio passano attraverso la rete invece che via radio. hamterm parla direttamente con un nodo, un hub o un digipeater su HAMNET. Non serve un programma nodo intermedio.

## Che cosa ti serve

- **Accesso a HAMNET** o un altro collegamento di rete con la stazione remota.
- Dalla stazione remota: il suo **indirizzo** e la **porta UDP**. Chiedili al sysop del nodo.
- Di solito anche il sysop deve **inserire i tuoi dati**: il tuo indirizzo IP e la tua porta UDP locale.

::: tip AXUDP ha sempre due lati
Entrambi i lati inviano a un indirizzo fisso. Se solo uno ha la voce giusta, i tuoi pacchetti partono ma non torna nulla.
:::

## Creare la porta

![Modulo per AXUDP](/shots/it/form-axudp.png)

1. Scegli **[[po_kind]]**: **[[po_kind_axudp]]** e inserisci un nome.
2. Inserisci l'indirizzo della stazione remota in **[[po_host]]**.
3. Inserisci la porta della stazione remota in **[[po_remote_port]]**.
4. Inserisci la porta sul tuo computer in **[[po_local_port]]**. Se non è stato concordato altro, usa lo stesso valore della stazione remota.
5. Fai clic su **[[po_add]]**.
6. Comunica al sysop il tuo indirizzo IP e la tua porta UDP locale.

### Esempio

| | Il tuo hamterm | Nodo |
|---|---|---|
| Indirizzo proprio | 192.0.2.10 | 44.143.40.90 |
| Porta UDP locale | 10094 | 10094 |
| Inserisce come destinazione | 44.143.40.90, porta 10094 | 192.0.2.10, porta 10094 |

## I campi

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_host]] | Nome o indirizzo IP della stazione remota, solo IPv4 | vuoto | senza spazi |
| [[po_remote_port]] | Porta UDP su cui riceve la stazione remota | vuoto | da 1 a 65535 |
| [[po_local_port]] | Porta UDP su cui riceve hamterm | vuoto | da 1 a 65535, diversa per ogni porta |
| [[po_keepalive]] | [[po_keepalive_d]] | attivo | attivo, disattivato |

In Linux le porte locali sotto la 1024 sono riservate all'amministratore. Scegline una più alta.

## Router e firewall

- **Firewall di Windows:** consenti a hamterm l'accesso alla rete quando Windows lo chiede al primo avvio. Altrimenti i pacchetti in arrivo vengono scartati.
- **Router con NAT:** se non sei direttamente su HAMNET, il router deve lasciar passare i pacchetti della stazione remota fino al tuo computer. **[[po_keepalive]]** tiene aperta questa via. Lascia l'opzione attiva.
- **Raggiungibile solo dopo un tuo invio:** se le connessioni arrivano solo dopo che hai trasmesso tu, nel router manca una regola di inoltro fissa per la porta UDP locale.

## «[[port_up]]» non significa ancora «collegato»

AXUDP non ha una procedura di accesso. «[[port_up]]» dice solo che la tua porta UDP locale è aperta. Che la stazione remota sia raggiungibile lo sai solo quando arriva qualcosa. Se non è mai arrivato nulla, o nulla da 10 minuti, hamterm mostra «[[port_up_quiet]]».

Per provare il collegamento:

1. Apri il **[[nav_monitor]]**.
2. Collegati al nodo, vedi [Prima connessione](../start/first-connection).
3. Se vedi solo i tuoi pacchetti, manca la via di ritorno. Controlla la voce inserita dal sysop, il firewall e il router.

## Problemi frequenti

- **Stato «[[port_busy]]»:** un altro programma sta usando la porta UDP locale. Chiudilo o concorda un'altra porta.
- **Un errore di somma di controllo nel monitor** (vista debug): la stazione remota invia senza somma di controllo o in un altro formato. hamterm si aspetta AXUDP con somma di controllo.

Altro nella [ricerca guasti](./troubleshooting).
