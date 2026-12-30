# Contatti

In **[[nav_stations]]** salvi le stazioni con cui hai spesso a che fare: altri radioamatori, BBS e digipeater. hamterm ne conosce poi il nome, la porta migliore e il percorso.

![Contatti con una voce aperta](/shots/it/contacts.png)

A sinistra c'è l'elenco, a destra il contatto scelto. Il campo di ricerca trova nominativi, nomi e località. I pulsanti sotto mostrano un solo tipo.

## Aggiungere un contatto

1. Fai clic su **[[sv_new]]**.
2. Inserisci il nominativo e scegli il tipo.
3. Compila quello che sai. Obbligatorio è solo il nominativo.
4. Fai clic su **[[sv_save]]**.

Dal terminal è più rapido: **[[info_add]]** nella colonna informazioni aggiunge la stazione collegata, compreso il percorso. Puoi anche fare clic su un nominativo nella conversazione.

### Quale tipo? {#kind}

| Tipo | Per | Che cosa ne fa hamterm |
|---|---|---|
| [[sv_kind_User]] | radioamatori | connessione normale, [modo hamterm](../terminal/hamterm-mode) possibile |
| [[sv_kind_Mailbox]] | BBS | può [accedere da solo](./login), niente modo hamterm |
| [[sv_kind_Digi]] | digipeater e nodi | può accedere da solo. I nodi sulla strada verso una BBS devono avere questo tipo. |

Le BBS e i digipeater, inoltre, non ricevono risposta ai [comandi remoti](../terminal/texts#remote).

### I campi

| Campo | Significato |
|---|---|
| [[sv_f_loc]] | Con questo hamterm calcola distanza e direzione. Deve essere inserito anche il tuo locatore. |
| [[sv_f_port]] | hamterm propone questa porta quando ti colleghi. |
| [[sv_f_path]] | Percorso attraverso digipeater e nodi. Come si scrive è spiegato in [Connessioni](../terminal/connections#path). |
| [[sv_f_notes]] | spazio per tutto il resto, per esempio gli orari di attività |

I nodi che inserisci nel percorso vengono creati da hamterm, al momento del salvataggio, come contatti di tipo **[[sv_kind_Digi]]**.

## Con o senza SSID? {#ssid}

Un contatto **senza** SSID vale per tutti gli SSID della stazione. `OE0BBB` corrisponde quindi anche quando chiama `OE0BBB-7`. Per i radioamatori di solito va bene così.

Un contatto **con** SSID vale solo per quello preciso e ha la precedenza. Ti serve quando sotto lo stesso nominativo rispondono cose diverse, per esempio:

- `OE0XBB-8`: la BBS
- `OE0XBB-10`: il digipeater

Se sei collegato a un SSID che non ha ancora un contatto proprio, **[[info_add_ssid]]** nella colonna informazioni ne crea uno con gli stessi dati.

## Collegarsi e modificare

- **[[connect]]** in alto a destra apre la finestra di connessione con nominativo, porta e percorso del contatto.
- **Modificare:** cambia i campi e fai clic su **[[sv_save]]**. Se prima passi a un altro contatto, hamterm chiede conferma.
- **[[sv_show_log]]** mostra tutte le connessioni con questa stazione nel [registro](./log).
- **[[sv_delete]]** rimuove il contatto comprese le password salvate. Le voci del registro restano.

## Chiave della stazione remota {#keys}

Sotto il modulo c'è la chiave con cui hamterm riconosce la stazione in modo hamterm. Per le stazioni senza hamterm questa sezione resta vuota.

| Stato | Significato |
|---|---|
| [[pk_status_unconfirmed]] | La chiave è nota, ma non hai ancora confrontato il codice di controllo. |
| [[pk_status_confirmed]] | Hai confrontato il codice di controllo. |
| [[pk_status_disputed]] | La stazione ha usato una chiave diversa da prima. |
| [[pk_status_replaced]] | vecchia chiave non più valida |

Se una chiave è contestata, confronta prima il codice di controllo. Poi decidi:

- **[[pk_replace]]:** la stazione ha una nuova chiave, la vecchia non vale più.
- **[[pk_add_also]]:** valgono entrambe, per esempio perché qualcuno usa due computer con chiavi diverse.
- **[[pk_remove]]:** la chiave non appartiene alla stazione.

Come confrontare il codice di controllo è spiegato in [È la stazione giusta?](../terminal/hamterm-mode#signature)

## Per proseguire

- [Accesso automatico](./login)
- [Registro](./log)
