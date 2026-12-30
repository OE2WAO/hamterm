# Connessioni in arrivo

Altre stazioni possono chiamarti finché hamterm è in esecuzione e una porta è pronta. Per la chiamata si apre una nuova scheda. Se la stessa stazione era già stata collegata, si prosegue nella sua vecchia scheda.

## Chi può chiamarti?

Apri **[[nav_settings]] › [[set_station]] › [[set_incoming]]**.

![Regole per le connessioni in arrivo](/shots/it/incoming.png)

| [[in_accept]] | Effetto | Indicazione nella barra del titolo |
|---|---|---|
| [[in_all]] (predefinito) | [[in_all_sub]] | verde: [[avail_online]] |
| [[in_known]] | [[in_known_sub]] | giallo: [[avail_private]] |
| [[in_none]] | [[in_none_sub]] | rosso: [[avail_dnd]] |

Dalla barra del titolo è più rapido: fai clic in alto a destra su **[[avail_online]]** e scegli la tua disponibilità.

**[[in_focus]]** passa alla nuova scheda appena arriva una chiamata. In partenza è disattivato, per non interromperti mentre scrivi.

## Con quale nominativo sei raggiungibile? {#reachable}

hamterm risponde solo ai nominativi e agli SSID che hai spuntato per la porta in questione in **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. Se qualcuno chiama un altro SSID, hamterm tace. Così non disturba un altro programma che funziona con il tuo nominativo.

## Che cosa vede chi chiama

1. Una riga di identificazione come `[hamterm-0.9.8-H]`. È così che le stazioni hamterm si riconoscono. Non si può disattivare.
2. Il tuo saluto. Ci sono due testi, uno per le stazioni note e uno per quelle sconosciute, vedi [Testi e comandi remoti](./texts).

Poi vi scrivete come in qualsiasi altra connessione.

## Problemi frequenti

- **Nessuno riesce a collegarsi:** la tua disponibilità è su **[[avail_dnd]]**? L'SSID chiamato è spuntato per questa porta?
- **Le stazioni sconosciute vengono rifiutate:** con **[[in_known]]** la stazione deve essere nei tuoi contatti. Una voce senza SSID vale per tutti i suoi SSID.
- **Via HAMNET non arriva nulla:** chi chiama deve aver inserito il tuo indirizzo, vedi [AXUDP](../ports/axudp).
- **Con ARDOP o VARA:** le chiamate vanno [abilitate](../ports/external-modem#incoming) a parte nella porta.

Le chiamate rifiutate si trovano nel registro.
