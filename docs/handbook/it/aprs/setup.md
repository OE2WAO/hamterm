# Configurare APRS

Apri **[[nav_settings]] › [[set_aprs]]**. Nominativo, posizione e beacon sono in **[[set_nav_general]]**, porte e NET in **[[set_aprs_conn]]**.

![Impostazioni di APRS](/shots/it/aprs-setup.png)

::: warning Il beacon trasmette da solo
Appena APRS è attivo e sono inseriti nominativo, posizione e una porta per trasmettere, hamterm invia regolarmente la tua posizione. Succede anche a ogni avvio del programma. Se vuoi solo ricevere, non mettere spunte in **[[aps_col_tx]]**.

Con NET la tua posizione è visibile in tutto il mondo anche su internet, e lì viene conservata.
:::

## Solo ricevere

1. Attiva **[[aps_switch]]**.
2. In **[[set_aprs_conn]] › [[aps_ports]]** metti la spunta su **[[aps_col_rx]]** per la tua porta.
3. Imposta la radio sulla frequenza APRS, in Europa di solito 144,800 MHz FM.

Le stazioni compaiono sulla mappa una dopo l'altra. Senza radio usa invece [NET](#net).

## La tua stazione {#station}

| Campo | Significato |
|---|---|
| [[aps_call]], [[aps_ssid]] | Trasmetti con questo nominativo. In APRS l'SSID fa capire il tipo di stazione, vedi sotto. |
| [[aps_position]] | la tua posizione in gradi decimali, gradi e minuti o come locatore. **[[aps_pick]]** la prende da un clic sulla mappa. |
| [[aps_comment]] | breve testo, al massimo 43 caratteri, senza lettere accentate. Sono possibili segnaposto come `%myname%`. |
| [[aps_symbol]] | immagine sulla mappa. **[[aps_sym_all]]** mostra tutta la scelta. Il codice `\!` è il [simbolo di emergenza](./map#emergency) e fa scattare l'allarme presso altre stazioni. hamterm ti avverte. |
| [[aps_passcode]] | solo per [NET](#net) |

SSID comuni sono: nessuno per la stazione di casa, `-7` per il portatile, `-9` per l'auto. Due apparecchi non devono usare lo stesso, altrimenti la tua traccia salta avanti e indietro.

Con un locatore indichi la posizione solo in modo approssimativo. È pratico se il tuo indirizzo preciso non riguarda nessuno.

## Beacon {#beacon}

1. Scegli l'**[[aps_interval]]**. Per una stazione fissa bastano 30 minuti o più.
2. Scegli il **[[aps_path]]**, vedi la tabella.
3. In **[[set_aprs_conn]] › [[aps_ports]]** metti la spunta su **[[aps_col_tx]]** per la tua porta.
4. Controlla l'**[[aps_preview]]**: viene inviato esattamente quello.

| [[aps_path]] | Quando |
|---|---|
| [[aps_path_none]] | Predefinito. Basta se un digipeater o un gateway ti sente direttamente e non deve ripeterti. |
| `WIDE2-1` | Ti ripete un digipeater. |
| `WIDE1-1,WIDE2-1` | Due digipeater, per stazioni deboli in movimento. |

Ogni passaggio occupa il canale per tutti un'altra volta. Per questo hamterm ne permette al massimo due.

Il primo beacon parte da 10 a 60 secondi dopo l'avvio. La barra sotto la mappa indica quando segue il prossimo:

- **[[aprs_bc_now]]** invia subito, al massimo ogni 30 secondi.
- **[[aprs_bc_pause]]** sospende il beacon finché non lo riprendi o non riavvii hamterm.

Se un digipeater ha ripetuto il tuo beacon, è indicato sulla tua stazione: una buona prova che ti sentono.

## NET {#net}

![NET e porte per APRS](/shots/it/aprs-connectivity.png)

1. Inserisci la tua posizione, così hamterm conosce i tuoi dintorni.
2. In **[[set_aprs_conn]]** attiva **[[aps_net_switch]]**. Deve essere attivo anche APRS.
3. Per ascoltare basta questo. Se vuoi anche inviare, inserisci il **[[aps_passcode]]** in **[[set_nav_general]]**.

Il **passcode** è un numero che appartiene al tuo nominativo senza SSID. hamterm lo verifica ma non lo genera. Come radioamatore lo ricevi dai gestori APRS o dal gestore del tuo server.

| Impostazione | Significato |
|---|---|
| [[aps_net_servers]] | hamterm usa il primo dall'alto che riesce a raggiungere. Ne sono già impostati uno su HAMNET e uno su internet. |
| [[aps_net_radius]] | stazioni entro questa distanza dalla tua posizione, 150 km in partenza. |
| [[aps_net_filter]] | per esperti: altri filtri nella notazione dei server APRS. |
| [[aps_net_beacon]] | Se è attivo, ogni beacon va anche al server. Se è disattivato, hamterm ne invia comunque uno al momento dell'accesso. |

Se sotto l'interruttore c'è «solo ricezione (passcode)», manca il passcode o il server non lo ha accettato.

## Ignorare mittenti {#ignore}

Se una stazione ti disturba, inserisci il suo nominativo in **[[nav_settings]] › [[set_aprs]] › [[set_aprs_filter]]**. hamterm non mostra più nulla di essa: né la stazione, né oggetti, messaggi, bollettini o segnalazioni di emergenza. Non risponde nemmeno alle sue richieste e non conferma i suoi messaggi.

![Elenco dei mittenti ignorati](/shots/it/aprs-filter.png)

| Voce | Vale per |
|---|---|
| `OE0AAA` | il nominativo con tutti gli SSID |
| `OE0AAA-7` | solo questo SSID |
| `OE0AAA-0` | solo il nominativo senza SSID |

La voce ha effetto subito. Se la rimuovi, tornano i messaggi precedenti e le stazioni sentite prima. Manca ciò che la stazione ha inviato nel frattempo.

Si ignora il mittente, non il percorso: vedi ancora i pacchetti di altre stazioni che passano da questo nominativo. Anche il monitor continua a mostrare tutto ciò che arriva via radio.

::: warning Anche le vere emergenze restano mute
Se una stazione ignorata segnala un'emergenza, hamterm non avvisa e nel registro non compare nulla. Ignora solo ciò che disturba davvero e ricontrolla l'elenco di tanto in tanto.
:::

## Problemi frequenti

| Indicazione | Rimedio |
|---|---|
| [[aprs_bc_off]] | Attiva **[[aps_switch]]**. |
| Il beacon è in attesa | La barra indica che cosa manca: nominativo, posizione o una porta per trasmettere. |
| [[aprs_bc_what_port_not_assigned]] | Assegna la porta al tuo nominativo in **[[set_station]] › [[set_nav_callsign]]**. |
| Manca: [[aps_net_miss_position_or_filter]] | Inserisci la tua posizione, altrimenti il server non sa quali stazioni inviare. |

- **Nessuna stazione via radio:** nel monitor vedi pacchetti? Se no, la causa è la radio o la [porta](../ports/troubleshooting).
- **Le porte con ARDOP, VARA o modem aggiuntivi** non sono utilizzabili per APRS.
- **Un Kenwood con APRS integrato** deve funzionare in modo KISS, vedi [Kenwood](../ports/kenwood).
