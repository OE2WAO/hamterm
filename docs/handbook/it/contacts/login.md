# Accesso automatico

Molte BBS e molti nodi chiedono una password. hamterm può rispondere al posto tuo.

## Configurazione

1. Apri il contatto. Il tipo deve essere **[[sv_kind_Mailbox]]** o **[[sv_kind_Digi]]**.
2. Cerca il tuo nominativo nella sezione **[[lg_title]]**. Se ne hai più di uno, ognuno ha il proprio accesso.
3. Scegli il metodo, vedi sotto.
4. Inserisci la password.
5. Lascia attivo **[[lg_auto]]** e fai clic su **[[sv_save]]**.

![Accesso in un contatto](/shots/it/contacts-login.png)

| Metodo | Quando |
|---|---|
| [[lg_m_password]] | La stazione chiede la password. **Viene trasmessa in chiaro via radio e chiunque può leggerla.** |
| [[lg_m_numbers]] | La stazione invia dei numeri. hamterm risponde con i caratteri in quelle posizioni della tua password, nascosti tra altri. La password intera non viene mai trasmessa. |

Se puoi scegliere, preferisci la richiesta con i numeri. Quale metodo vale e come ottenere una password te lo dice il gestore della stazione.

Il campo **[[lg_user]]** di solito resta vuoto.

## Vedere e cambiare le password

hamterm conserva le password separate dagli altri dati del contatto, nel portachiavi protetto. L'occhio mostra una password. **[[lg_change]]** e **[[lg_remove]]** hanno effetto solo quando salvi.

## Password SysOp

Se gestisci tu una stazione, inserisci anche la **[[lg_pw_sysop]]**. hamterm la invia solo se scrivi `sys` o `priv` e la stazione poi la chiede.

## BBS dietro un nodo {#node}

Se raggiungi la BBS attraverso dei nodi, hamterm risponde solo se **ogni** nodo del percorso è nei tuoi contatti come **[[sv_kind_Digi]]**. Altrimenti una stazione lungo la strada potrebbe spacciarsi per la tua BBS e chiedere la password.

Esempio: ti colleghi a `OE0XBB-10` e da lì prosegui verso `OE0XBB-8`. Ti servono allora due contatti:

| Contatto | Tipo | Accesso |
|---|---|---|
| `OE0XBB-10` | [[sv_kind_Digi]] | nessuno |
| `OE0XBB-8` | [[sv_kind_Mailbox]] | con password |

## hamterm non risponde?

- **Hai già scritto qualcosa.** Appena invii tu una riga, hamterm ti lascia l'accesso. Dopo esserti collegato aspetta la richiesta.
- **La richiesta è arrivata tardi.** hamterm aspetta 2 minuti.
- **Nominativo sbagliato:** l'accesso vale solo per il tuo nominativo per cui è stato inserito.
- **Un nodo manca** nei contatti o ha il tipo sbagliato, vedi sopra.
- **Troppi tentativi:** hamterm risponde al massimo tre volte per connessione. Poi accedi a mano o ricollegati.
- **È stata la stazione remota a chiamarti.** Nelle connessioni in arrivo hamterm non accede mai da solo.
