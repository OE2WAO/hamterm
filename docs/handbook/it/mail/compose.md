# Scrivere e allegati

## Scrivere un messaggio

1. Fai clic su **[[mail_compose]]**.
2. Inserisci il destinatario, vedi la tabella.
3. Inserisci **[[mail_subject]]** e testo. L'oggetto può avere al massimo 80 caratteri.
4. Fai clic su **[[mail_send]]**.

![Scrittura di un nuovo messaggio](/shots/it/mail-compose.png)

| Destinatario | Va a |
|---|---|
| `OE0BBB` | la stazione OE0BBB presso la tua home BBS |
| `OE0BBB @ OE0XBB` | OE0BBB, la cui BBS è OE0XBB |

Se TCP è attivo, il messaggio parte subito. Altrimenti aspetta in **[[mail_outbox]]** fino alla prossima sincronizzazione. Fino ad allora puoi aprirlo, modificarlo o scartarlo. Poi lo trovi in **[[mail_sent]]**.

**Quanto ci vuole:** il messaggio passa da una BBS all'altra. A seconda del percorso impiega minuti o giorni, e non c'è conferma di lettura.

### Bozze

**[[mail_draft_save]]** mette il messaggio in **[[mail_drafts]]**, solo sul tuo computer. Dei file allegati hamterm ricorda solo dove si trovano. Se li sposti, devi allegarli di nuovo.

### Firma

**[[mail_signature]]** aggiunge la tua firma sotto il testo, e l'anteprima la mostra subito. La modifichi in [Testi e comandi remoti](../terminal/texts).

## Allegare file {#attachments}

**[[mail_att_add]]** aggiunge file, al massimo 1 MB in tutto. Funziona solo con i messaggi personali, non nelle rubriche.

Tieni piccoli gli allegati. Il messaggio deve forse passare per più collegamenti radio lenti: a 1200 baud 50 KB richiedono circa un quarto d'ora, su ogni singolo collegamento. Riduci quindi prima le immagini.

Se è attiva solo la radio, un messaggio con allegato non parte da solo, vedi [Posta via radio](./radio#send-attachment).

### Ricevere allegati

Nell'elenco una graffetta indica i messaggi con allegato. Nel messaggio aperto:

- **[[mail_att_save]]** mette il file nella cartella dei download.
- **[[mail_att_save_as]]** chiede dove salvarlo.
- **[[mail_att_preview]]** mostra direttamente le immagini.

Apri programmi e documenti solo se ti fidi del mittente. hamterm non controlla il contenuto.

## 7plus {#sevenplus}

7plus divide un file in parti di testo che qualsiasi BBS può trasportare. È il metodo più vecchio e serve se il programma del destinatario non legge gli allegati.

**Inviare:** fai clic su **[[mail_7p_send]]**, scegli il file e il destinatario, poi **[[mail_7p_queue]]**. La finestra mostra prima quanti messaggi ne risultano. Ogni parte è un messaggio a sé. Ogni BBS lungo il percorso deve trasmettere intatti i caratteri a 8 bit, altrimenti il file è inutilizzabile.

**Ricevere:** apri una delle parti. hamterm mostra quante ne sono già arrivate. **[[mail_7p_collect]]** salva il file appena ci sono tutte.

## Protezione del contenuto per le emergenze

Se è abilitata, quando scrivi compare **[[mail_enc_toggle]]**. Requisiti, uso e limiti di legge sono descritti in [Modo hamterm](../terminal/hamterm-mode#emergency). Per la posta vale inoltre:

- Verso una stazione funziona solo se in precedenza sei stato collegato con lei in modo hamterm. È allora che hamterm ne conosce la chiave.
- Verso una rubrica funziona solo con una chiave di gruppo.
- Gli allegati non sono possibili.
- I nominativi di mittente e destinatario restano visibili.

## Problemi frequenti

| Messaggio | Significato e rimedio |
|---|---|
| [[mail_held_hint]] | La connessione è caduta all'ultimo momento. Guarda nella BBS prima di fare clic su **[[mail_send_anyway]]**, altrimenti il messaggio arriva due volte. |
| [[mail_wait_tcp]] | Il messaggio ha un allegato e TCP non è disponibile. Aprilo: lì puoi autorizzarne l'invio via radio. |
| [[mail_long_lines]] | Alcune BBS e alcuni terminali tagliano le righe lunghe. Vai a capo tu. |
