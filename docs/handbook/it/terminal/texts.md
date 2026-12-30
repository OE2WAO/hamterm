# Testi e comandi remoti

hamterm può salutare chi chiama e rispondere da solo a comandi semplici, anche quando non sei al computer.

::: info Invio automatico
Questi testi partono senza il tuo intervento. Rispetta le norme del tuo Paese sul funzionamento non presidiato.
:::

## Modificare i testi

Apri **[[nav_settings]] › [[set_terminal]] › [[set_texts]]** e scegli il testo in alto.

![Saluto con segnaposto e anteprima](/shots/it/texts.png)

| Testo | Quando viene inviato |
|---|---|
| [[tx_ctext_known]] | dopo una chiamata, se la stazione è nei tuoi contatti |
| [[tx_ctext_unknown]] | dopo una chiamata di chiunque altro |
| [[tx_info]] | quando la stazione remota invia `//INFO` |
| [[tx_news]] | quando la stazione remota invia `//NEWS` |
| [[tx_bye]] | prima che hamterm chiuda la connessione con `//QUIT` |
| [[tx_mail_signature]] | in fondo ai tuoi messaggi di posta |

- **[[tx_send]]** attiva e disattiva il singolo testo. In partenza sono tutti attivi, in inglese.
- Le modifiche vengono salvate appena lasci il campo.
- **[[tx_restore]]** ripristina il testo originale.

Tieni breve il saluto. A 1200 baud, 200 caratteri richiedono già circa due secondi, e questo a ogni chiamata.

## Segnaposto

I segnaposto stanno tra segni di percentuale e vengono sostituiti al momento dell'invio. Un clic su un segnaposto lo inserisce, l'anteprima mostra il risultato. Quelli sconosciuti vi sono evidenziati: verrebbero inviati così come sono.

| Segnaposto | Contenuto |
|---|---|
| `%call%` | [[ph_call]] |
| `%name%` | [[ph_name]] |
| `%qth%` | [[ph_qth]] |
| `%last_conn%` | [[ph_last_conn]] |
| `%mycall%` | [[ph_mycall]] |
| `%myname%` | [[ph_myname]] |
| `%myqth%` | [[ph_myqth]] |
| `%mylocator%` | [[ph_mylocator]] |
| `%myemail%` | [[ph_myemail]] |
| `%mywebsite%` | [[ph_mywebsite]] |
| `%mynote%` | [[ph_mynote]] |
| `%date%`, `%time%` | data e ora attuali |
| `%version%` | [[ph_version]] |
| `%uptime%` | [[ph_uptime]] |

- I tuoi dati vengono da **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. Quello che lì è vuoto resta vuoto anche nel testo.
- Un singolo segno di percentuale si scrive `%%`.
- La firma della posta conosce solo i tuoi dati, data, ora, versione e tempo di funzionamento.

## Comandi remoti {#remote}

Se una riga della stazione remota comincia con `//`, hamterm risponde da solo:

| Comando | Forma breve | Risposta |
|---|---|---|
| `//HELP` | `//H`, `//?` | elenco dei comandi |
| `//INFO` | `//I` | il tuo testo informativo |
| `//NEWS` | | il tuo testo delle novità |
| `//NAME Anna` | `//N` | salva il nome della stazione remota nei tuoi contatti |
| `//RT` | `//RTT` | misura quanto impiega un pacchetto tra andata e ritorno |
| `//UPTIME` | `//UP` | da quanto tempo sono attivi hamterm e la connessione |
| `//ACTIVITY` | `//ACT` | quando hai scritto qualcosa l'ultima volta |
| `//MHEARD` | `//MH` | le ultime dieci stazioni ascoltate |
| `//CSTAT` | `//CS` | chi è collegato in questo momento al tuo nominativo, con porta, durata e percorso |
| `//TIME` | `//DATE` | data e ora da te |
| `//VERSION` | `//VER`, `//V` | versione di hamterm |
| `//ECHO testo` | `//E` | rimanda il testo senza modificarlo; con `//E //MH` la stazione remota fa partire `//MH` da sé. Se hai chiamato tu, agli altri testi viene anteposto un `>`, così una BBS non li esegue come comando. |
| `//RING` | | ti chiama con un suono e un avviso, tranne che con **[[avail_dnd]]** |
| `//QUIT` | `//BYE`, `//Q`, `//B` | invia il saluto finale e chiude la connessione |

Maiuscole e minuscole non contano. Puoi inviare gli stessi comandi ad altre stazioni hamterm: basta scriverli. Alcuni sono conosciuti anche da molti programmi packet.

- Nel terminal queste risposte sono contrassegnate con **[[term_auto_reply]]**, il tuo saluto con **[[term_greeting]]**.
- Puoi disattivare le risposte con **[[st_remote]]** in **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**.
- hamterm risponde al massimo a 20 comandi al minuto per connessione.
- Le BBS e i digipeater dei tuoi contatti non ricevono risposta, così due sistemi automatici non si tengono occupati a vicenda. Per questo inserisci tali stazioni con il tipo corretto.
