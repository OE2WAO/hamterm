# Registro

Il **[[nav_log]]** contiene ogni connessione, e anche ogni tentativo. hamterm lo tiene da solo.

![Registro con più connessioni](/shots/it/log.png)

In alto ci sono le connessioni in corso, sotto quelle più recenti.

## Le colonne

| Colonna | Significato |
|---|---|
| [[log_th_start]] | ora del tentativo di connessione |
| [[log_th_dur]] | tempo in cui sei stato davvero collegato |
| [[log_th_peer]] | Dopo un `›` ci sono le stazioni verso cui hai proseguito attraverso un nodo. |
| [[log_th_dir]] | In uscita: hai chiamato tu. In arrivo: sei stato chiamato. |
| [[log_th_traffic]] | quantità di dati ricevuta e inviata |
| [[log_th_end]] | perché la connessione è finita |

### Come è finita la connessione?

| Indicazione | Significato |
|---|---|
| [[log_running]] | La connessione è ancora in corso. |
| [[log_end_Local]] | Hai chiuso tu. |
| [[log_end_Remote]] | Ha chiuso la stazione remota. |
| [[log_end_Timeout]] | Non è più arrivata risposta, per esempio perché la stazione non si sente. |
| [[log_end_Refused]] | La stazione non ha accettato la tua chiamata. |
| [[log_end_Rejected]] | hamterm ha rifiutato una chiamata. Chi può chiamarti lo stabilisci in [Connessioni in arrivo](../terminal/incoming). |
| [[log_end_Aborted]] | Hai annullato prima che la connessione fosse stabilita. |
| [[log_end_Shutdown]] | hamterm è stato chiuso. |

Una riga con sfondo rosso e **[[log_end_Emergency]]** non è una connessione ma un'[emergenza](../aprs/map#emergency) ricevuta via APRS. Un **[[log_end_TestAlarm]]** è arancione. Testo e posizione sono sotto il nominativo. Un clic mostra il luogo sulla mappa.

**[[log_end_Bulletin]]** è la prima trasmissione di un [tuo bollettino](../aprs/messages#bulletin-send), con indirizzo e testo.

**[[log_end_Object]]** e **[[log_end_ObjectRemoved]]** riguardano i tuoi [oggetti APRS](../aprs/objects). Un clic mostra il luogo sulla mappa.

## Cercare e filtrare

Quando apri il registro vedi gli ultimi 30 giorni. In alto cambi periodo, direzione e nominativo proprio.

Nel campo di ricerca basta una parte del nominativo:

- `OE0XBB` trova tutti gli SSID, anche se hai raggiunto la stazione solo attraverso un nodo.
- `OE0XBB-8` trova solo esattamente questo SSID.

hamterm mostra al massimo 500 voci alla volta. Per trovare quelle meno recenti, cerca il nominativo e scegli **[[log_allt]]**.

Un clic su una riga apre il contatto della stazione. Se non c'è ancora, puoi crearlo subito.

## Non registrare le connessioni

Preferisci tenere un nominativo fuori dal registro, per esempio per le prove? In **[[nav_settings]] › [[set_station]]** attiva **[[st_nolog]]** per quel nominativo. Queste connessioni non contano allora nemmeno per «[[info_last]]» nella colonna informazioni. Quello che è già nel registro resta.

## Salvare

Se vuoi, il registro fa parte del backup in **[[nav_settings]] › [[set_backup]]**.
