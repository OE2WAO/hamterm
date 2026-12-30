# Impostare oggetti {#objects}

Un oggetto è un segno che tutti vedono sulla propria mappa APRS: un punto di raccolta, un pericolo, un ripetitore. Tu lo imposti, hamterm lo invia e lo ripete.

![Impostare un oggetto: posizione sulla mappa, anteprima nel modulo](/shots/it/aprs-object.png)

::: danger Non sostituisce la chiamata di emergenza
Nessuno conferma un oggetto, quindi non sai se qualcuno lo ha visto. In caso di pericolo chiama i servizi di emergenza e contatta direttamente le stazioni.
:::

## Impostare un oggetto

1. In **[[aprs_tab_stations]]** fai clic su **+ [[aprs_obj_new]]**.
2. Scegli un modello. Compila simbolo e nome, e puoi cambiarli entrambi. **[[aprs_obj_symbol]]** mostra tutti i simboli.
3. Fai clic sulla mappa dove deve stare l'oggetto. Una cornice tratteggiata indica il punto, un altro clic lo sposta. Puoi anche scrivere la posizione o usare la tua con **[[aprs_obj_own_pos]]**.
4. Se vuoi, aggiungi un breve testo, al massimo 43 caratteri.
5. Controlla in **[[aprs_own_preview]]** che cosa verrà inviato, poi fai clic su **[[aprs_own_send]]**.

Per un'esercitazione metti la spunta su **[[aprs_obj_exercise]]**.

## Il nome

Il nome ha al massimo 9 caratteri ed è comune a tutti: se due stazioni inviano lo stesso nome, l'oggetto successivo sovrascrive il precedente. Per questo hamterm blocca i nomi che conosce da altre stazioni. Quello che non ha sentito non può riconoscerlo. Aiuta un'aggiunta personale, come `LUOGO7`.

## Ogni quanto e per quanto

| Impostazione | Uso |
|---|---|
| **[[aprs_own_repeat_once]]** | breve avviso |
| **[[aprs_obj_repeat_min10]]** | intervento ed esercitazione |
| **[[aprs_obj_repeat_min30]]** | manifestazione di un giorno |
| **[[aprs_obj_repeat_always]]** | qualcosa di permanente, come un ripetitore |

**[[aprs_obj_kind_object]]** è il caso normale. **[[aprs_obj_kind_item]]** è adatto alle cose permanenti e richiede un nome di almeno 3 caratteri. I modelli impostano entrambi in modo adatto.

## I tuoi oggetti

**[[aprs_obj_title]]** sopra l'elenco delle stazioni mostra la prossima trasmissione e il tempo rimanente. Sulla mappa hanno una cornice.

- **[[aprs_obj_edit]]:** cambia testo, simbolo o posizione e invia subito. Il nome resta.
- **[[aprs_own_now]]:** invia fuori programma.
- **[[aprs_own_end]]:** elimina l'oggetto anche presso le altre stazioni. hamterm invia la cancellazione tre volte, a un minuto di distanza, nel caso una trasmissione vada persa. Fino ad allora lascia hamterm in funzione.

Se il tempo scade da solo, hamterm smette semplicemente di inviare. Per gli altri l'oggetto scompare quando il loro programma lo considera superato. Per eliminarlo subito, fai clic su **[[aprs_obj_delete]]**.

Se nessuna via è pronta, hamterm aspetta e lo indica. Dopo un riavvio chiede prima di riprendere l'invio.

Impostazione e cancellazione sono annotate nel [registro](../contacts/log).

::: warning Simbolo di emergenza
Con il simbolo di emergenza o una parola chiave come `!EMERGENCY!` nel testo, altri programmi fanno scattare l'allarme. hamterm lo segnala prima dell'invio. Usali solo in una vera emergenza.
:::
