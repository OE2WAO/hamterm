# TRACE: seguire le connessioni

TRACE mostra la connessione tra due stazioni come una conversazione: solo il testo, senza conferme e ripetizioni.

![Una connessione seguita nella scheda TRACE](/shots/it/trace.png)

## Seguire una connessione

1. Apri la vista **[[nav_monitor]]** a sinistra. Sotto il terminal TRACE non c'è.
2. Fai clic con il tasto destro su un pacchetto della connessione.
3. Scegli **[[trace_menu]]**.

Si apre una scheda con i due nominativi. Comincia da quello che il monitor ha già sentito e poi segue la connessione. Puoi seguirne più di una insieme, ognuna nella sua scheda. Fermare o svuotare il monitor non le tocca.

La **×** sulla scheda termina.

Per i pacchetti UI, come beacon e APRS, TRACE non c'è, perché non appartengono a una connessione.

## Visualizzazione

Il pulsante in alto a destra passa dai fumetti alle righe semplici e viceversa. Vale solo per questa scheda. Con i fumetti la stazione che ha stabilito la connessione è a destra.

## Righe grigie

| Indicazione | Significato |
|---|---|
| connessione, disconnessione | inizio e fine della connessione |
| [[trace_sys_gap]] | Una parte non l'hai ricevuta. Con le righe semplici c'è solo «…». |
| testo hamterm compresso … | Il testo non si può ancora decomprimere perché manca l'inizio. Diventerà leggibile più avanti. |
| [[trace_empty]] | Finora non è arrivato testo. |

Via radio le lacune sono normali: magari le due stazioni si sentono bene tra loro, ma tu ne senti solo una.

## Ascoltare e divulgare

Il servizio di radioamatore è aperto e chiunque può ascoltare. Se e come puoi divulgare quello che ascolti lo stabiliscono le norme del tuo Paese.
