# Configurare la posta

Ti serve un account presso una BBS, la tua **home BBS**. Le vie per raggiungerla sono due. Ne basta una, ma puoi configurarle entrambe.

| Via | Requisito | Adatta a |
|---|---|---|
| **[[ml_tcp_title]]** | accesso a HAMNET e una BBS con POP3, SMTP e NNTP, per esempio OpenBCM | tutto, anche rubriche grandi e allegati |
| **[[ml_radio_title]]** | una [porta](../ports/) già configurata che raggiunge la BBS | messaggi personali e messaggi pubblici scelti |

Apri **[[nav_settings]] › [[set_mail]] › [[set_nav_mailboxes]]**. Se hai più nominativi, scegli prima in alto quello giusto.

![Impostazioni della posta](/shots/it/mail-setup.png)

## [[ml_common]] {#common}

Di solito qui puoi lasciare tutto vuoto.

| Campo | Significato |
|---|---|
| [[ml_user]] | Nome del tuo account. Vuoto significa: il tuo nominativo senza SSID. |
| [[ml_home_bbs]] | Nominativo della tua home BBS. Se è vuoto, hamterm lo ricava dal server. Inseriscilo se il server è un indirizzo IP o se usi solo la radio. |
| [[ml_charset]] | Set di caratteri per le lettere accentate. Se appaiono sbagliate, provane un altro. |

## Via TCP (HAMNET) {#tcp}

### Passo 1: impostare una password nella BBS

L'accesso via TCP ha una password propria. Collegati alla BBS nel [terminal](../terminal/connections) e, con OpenBCM, scrivi:

```
A TTYPW tuapassword
```

Con altri programmi BBS chiedi al sysop.

::: warning Usa una password a parte
La password viaggia in chiaro su HAMNET, e anche via radio quando la imposti. Non usarne una che hai anche altrove.
:::

### Passo 2: inserire i dati di accesso

1. Inserisci il nome o l'indirizzo della BBS in **[[ml_host]]**.
2. Lascia le porte come sono: 8110, 8025 e 8119 vanno bene per OpenBCM. Cambiale solo se il sysop te ne indica altre.
3. Inserisci la password in **[[ml_password]]** e fai clic su **[[ml_pw_save]]**.
4. Fai clic su **[[ml_check]]**. Se funziona, vedi quanti messaggi ci sono nella tua casella.
5. Attiva **[[ml_tcp_switch]]**.

**[[ml_interval]]** stabilisce ogni quanto hamterm controlla: da 5 a 1440 minuti, 15 in partenza. Con 0 sincronizzi solo a mano.

La password si trova nel portachiavi del sistema, non nelle impostazioni. Se cambi l'utente, devi inserirla di nuovo.

## Via radio {#radio}

::: info Stato delle prove
Con OpenBCM la sincronizzazione via radio ha funzionato con una BBS vera. Con BPQMail e FBB finora è stata verificata solo con BBS simulate.
:::

1. Scegli la **[[ml_radio_port]]**. Deve essere assegnata al tuo nominativo.
2. Inserisci in **[[ml_radio_box]]** il nominativo della BBS con il suo SSID, per esempio `OE0XBB-8`.
3. Se non la raggiungi direttamente, inserisci il percorso in **[[ml_radio_via]]**. Si scrive come nel terminal, vedi [Digipeater e nodi](../terminal/connections#path).
4. Lascia **[[ml_radio_type]]** su **[[ml_type_auto]]**. hamterm riconosce OpenBCM, BPQMail e FBB dal saluto.
5. Se la BBS richiede l'accesso, scegli il metodo in **[[ml_radio_login]]** e salva la password:
   - **[[lg_m_password]]**: la BBS chiede una password.
   - **[[lg_m_numbers]]**: la BBS indica dei numeri e hamterm risponde con i caratteri corrispondenti della password. Così la password intera non passa mai via radio.
6. Attiva **[[ml_radio_switch]]**.

| Campo | Significato |
|---|---|
| [[ml_radio_interval]] | 0 per sincronizzare solo a mano, altrimenti almeno 10, 30 in partenza. Pensa alle altre stazioni sulla frequenza. |
| [[ml_radio_titles]] | Quanti nuovi titoli vengono recuperati quando una rubrica si legge per la prima volta: da 10 a 200, 30 in partenza. |

Se alla prima visita BPQMail o FBB chiedono nome e località, hamterm risponde con i tuoi dati di **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. Se lì mancano, la sincronizzazione si ferma con un avviso.

## Problemi frequenti

- **L'accesso via TCP non riesce:** hai davvero impostato `A TTYPW` nella BBS? La password per l'accesso via radio è un'altra.
- **La BBS non è raggiungibile via TCP:** c'è collegamento con HAMNET? Server e porte sono giusti?
- **La casella è bloccata:** un altro programma di posta è collegato con lo stesso account. Chiudilo.
- **«[[ml_radio_port_none]]»:** assegna una porta al tuo nominativo in **[[set_nav_callsign]]**.
- **Nessuna connessione via radio:** prova nel terminal con lo stesso nominativo e lo stesso percorso. Se non funziona neanche lì, la causa non è la posta.
