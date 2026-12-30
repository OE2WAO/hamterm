# APRS: panoramica

Con APRS le stazioni comunicano posizione, dati meteo e brevi messaggi. hamterm le mostra su una mappa, se vuoi invia la tua posizione e scambia messaggi.

![APRS con mappa, elenco delle stazioni e barra del beacon](/shots/it/aprs.png)

| Zona | A che cosa serve |
|---|---|
| **Mappa** | stazioni con simbolo, nominativo e traccia, vedi [Usare la mappa](./map) |
| **In alto a destra** | dati della stazione selezionata |
| **[[aprs_tab_stations]]** | elenco di tutte le stazioni ricevute |
| **[[aprs_tab_messages]]** | le tue conversazioni, vedi [Messaggi](./messages) |
| **[[aprs_tab_bulletins]]** | annunci e avvisi per tutti, vedi [Bollettini](./messages#bulletins) |
| **Barra in basso** | stato del tuo beacon e del collegamento di rete |

## Due vie: radio e NET

- **Radio:** senti e trasmetti tu, in Europa di solito su 144,800 MHz. Ti serve una [porta](../ports/) con una radio.
- **NET:** hamterm si collega a un server APRS su HAMNET o su internet e da lì riceve le stazioni intorno a te. Per questo non serve una radio.

Puoi usarle entrambe insieme. Come attivarle è spiegato in [Configurare APRS](./setup).

## L'elenco delle stazioni

- Un clic sul titolo di una colonna ordina per nominativo, distanza o ora.
- **[[aprs_way_all]]**, **[[aprs_way_rf]]** e **[[aprs_way_net]]** filtrano per via. Una stazione conta come ricevuta via radio per 30 minuti, poi come NET se arriva anche da lì.
- Un doppio clic mostra la stazione sulla mappa.
- Distanza e direzione compaiono solo quando hai inserito la tua posizione.

Sotto il nominativo vedi come ti è arrivata la stazione:

| Indicazione | Significato |
|---|---|
| [[aprs_via_direct]] | La senti tu stesso. |
| via e un nominativo | L'ha ripetuta un digipeater. |
| [[aprs_via_net]] | È arrivata dal server. |

Le stazioni scompaiono dopo 24 ore senza segnali di vita. Lo cambi in **[[nav_settings]] › [[set_aprs]] › [[set_nav_general]]** con **[[aps_keep_label]]**.

## Per proseguire

- [Configurare APRS](./setup): posizione, beacon, porte, NET
- [Usare la mappa](./map): tracce, meteo, scorciatoie da tastiera
- [Messaggi](./messages)
- [Impostare oggetti](./objects): punto di raccolta, pericolo, ripetitore
- [Fonti delle mappe](./sources): altre mappe, uso senza internet
