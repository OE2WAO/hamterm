# Posta via radio

Via radio conta ogni secondo di trasmissione. Perciò hamterm recupera per intero i messaggi personali, ma dalle rubriche all'inizio solo i titoli. Quello che vuoi leggere lo recuperi poi singolarmente. L'accesso si configura in [Configurare la posta](./setup#radio).

## Come si svolge una sincronizzazione

1. hamterm si collega alla BBS lungo il percorso impostato. Nel terminal si apre per questo una scheda dedicata alla posta.
2. Invia i tuoi messaggi, elimina quello che hai eliminato e recupera le novità.
3. Esce dalla BBS e la scheda si chiude.

Durante la sincronizzazione in questa scheda non si può scrivere. **[[mail_radio_abort]]** la termina, e la volta dopo prosegue. Dopo un errore la scheda resta aperta, così puoi rileggere che cosa è successo.

## Recuperare il contenuto

Se in un messaggio c'è «[[mail_in_box]]», finora ne hai solo il titolo:

| Pulsante | Effetto |
|---|---|
| **[[mail_radio_fetch]]** | arriva con la prossima sincronizzazione, senza una connessione apposita |
| **[[mail_radio_fetch_now]]** | si collega subito e recupera solo questo messaggio |
| **[[mail_fetch_cancel]]** | rinunciare a recuperarlo |

Se vuoi leggerne diversi, contrassegnali tutti per la prossima sincronizzazione. Così non serve stabilire una connessione per ognuno.

### Messaggi con allegato

Questi hamterm non li recupera mai da solo via radio. **[[mail_radio_fetch_bin]]** chiede prima conferma, perché il trasferimento può durare molti minuti. Se si interrompe, dipende dal tuo account nella BBS se può riprendere: con DIDADIT sì, con AutoBIN no. Con OpenBCM lo cambi nel terminal:

```
ALTER BINMODE DIDADIT
```

## Inviare un messaggio con allegato {#send-attachment}

1. Scrivi il messaggio come al solito. Resterà in attesa in **[[mail_outbox]]**.
2. Aprilo lì e fai clic su **[[mail_radio_send]]**.
3. hamterm ti indica il tempo di trasmissione approssimativo. Con **[[mail_radio_send_now]]** lo autorizzi.

hamterm riunisce più file in un unico ZIP, perché via radio la BBS ne accetta solo uno per messaggio.

I tempi indicati valgono sempre per 1200 baud. Su un collegamento più veloce ci vuole proporzionalmente meno.

## Differenze tra le BBS

| | OpenBCM | BPQMail e FBB |
|---|---|---|
| Stato delle prove | ha funzionato con una BBS vera | verificato solo con BBS simulate |
| Prima sincronizzazione | messaggi non letti per intero, quelli letti come titoli | solo gli ultimi 100 numeri della BBS |
| Lingua della BBS | qualsiasi | con FBB solo tedesco e inglese |

## Problemi frequenti

- **Non va avanti:** guarda la scheda della posta nel terminal. Mostra che cosa sta aspettando la BBS.
- **La sincronizzazione non parte da sola:** se è attivo e raggiungibile anche TCP, la radio resta inutilizzata. È voluto.
- **Con FBB mancano rubriche:** probabilmente nel tuo account è impostato un filtro. `LC *` nella BBS lo rimuove.
- **Un messaggio non si può eliminare via radio:** hamterm non ne conosce il numero nella BBS. Eliminalo nel terminal o sincronizza una volta via TCP.

Se continua a non riuscire, attiva la registrazione in **[[nav_settings]] › [[set_program]] › [[set_diagnostics]]** e ripeti la sincronizzazione. Consegna la registrazione solo a persone di fiducia: può contenere password e il testo dei tuoi messaggi.
