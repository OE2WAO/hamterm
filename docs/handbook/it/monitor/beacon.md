# Inviare un beacon

Un beacon è un breve messaggio per tutti, senza connessione. Serve a segnalare la tua stazione o a verificare se un digipeater ti sente.

Per la tua posizione sulla mappa usa invece il [beacon APRS](../aprs/setup#beacon). I due sono indipendenti.

## Inviare una volta

1. Apri la vista **[[nav_monitor]]** e fai clic su **[[bc_title]]**.
2. Compila i campi, vedi la tabella.
3. Fai clic su **[[bc_once]]**.

![Riga per l'invio di un beacon](/shots/it/beacon.png)

| Campo | Significato |
|---|---|
| [[bc_port]] | su quale porta viene inviato |
| [[bc_from]] | il tuo nominativo con SSID |
| [[bc_to]] | destinazione, di solito `BEACON` o `CQ` |
| [[bc_via]] | digipeater, separati da spazi. Vuoto significa diretto. |
| [[bc_text]] | al massimo 256 byte. All'invio hamterm sostituisce i segnaposto come `%mycall%` e `%mylocator%`. |

«[[bc_sent]]» significa che hamterm ha consegnato il beacon per la trasmissione. Nel monitor lo vedi come `UI`. Se un digipeater lo ripete, lì compare una seconda volta, con un asterisco dopo il nominativo del digipeater.

## Inviare regolarmente

Imposta l'intervallo in **[[bc_every]]**, da 10 a 1440 minuti, e fai clic su **[[bc_repeat]]**. Accanto è indicata l'ora del prossimo. **[[bc_stop]]** lo termina.

Dopo un riavvio hamterm non riprende da solo questo beacon. Quello che hai inserito però resta.

::: tip Meno è meglio
Ogni beacon occupa la frequenza per tutti. Basta un testo breve ogni 30-60 minuti, e digipeater solo se servono.
:::

## Problemi frequenti

- **«[[bc_no_port]]»:** accendi una porta e assegnale il tuo nominativo.
- **La porta manca nell'elenco o è indicata come porta modem:** ARDOP e VARA non possono inviare pacchetti singoli. Scegli un'altra porta.
- **I pulsanti sono grigi:** manca la destinazione o il testo, oppure il testo è troppo lungo. La lunghezza è indicata a destra del campo.
