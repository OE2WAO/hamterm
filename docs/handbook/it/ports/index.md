# [[set_ports]]

Una **porta** è una via su cui hamterm invia e riceve: un collegamento su HAMNET, un TNC, una radio con TNC integrato oppure una scheda audio collegata a una radio. Senza una porta hamterm non può stabilire connessioni packet. Puoi creare più porte e usarle contemporaneamente.

Questa pagina si trova in **[[nav_settings]] › [[set_station]] › [[set_ports]]**.

![Porte nelle impostazioni](/shots/it/ports-overview.png)

## Quale porta mi serve?

| Che cosa hai? | [[po_kind]] | Guida |
|---|---|---|
| Accesso a HAMNET e una stazione remota con AXUDP | [[po_kind_axudp]] | [AXUDP](./axudp) |
| Direwolf o un altro programma che offre KISS attraverso la rete | [[po_kind_kiss_tcp]] | [KISS su TCP](./kiss-tcp) |
| Kenwood TH-D72, TM-D710, TH-D74, TH-D75 o TS-2000 | [[po_kind_kiss_serial]] | [Kenwood](./kenwood) |
| Un altro TNC via USB o Bluetooth | [[po_kind_kiss_serial]] | [KISS seriale](./kiss-serial) |
| Radio con audio USB o scheda audio USB, senza TNC | [[po_kind_soundcard]] | [Scheda audio](./soundcard) |
| Una porta con scheda audio già funzionante che deve gestire un secondo modo | [[po_kind_soundcard_modem]] | [Modi e modem aggiuntivi](./modems) |
| ARDOP o VARA sul computer | [[po_kind_ext_modem]] | [Modem esterno](./external-modem) |

Non sei sicuro? Con una radio e un cavo USB di solito va bene la **scheda audio**. Con un Kenwood con TNC integrato usa **KISS seriale**.

## Creare una porta

1. Apri **[[set_ports]]** e vai alla sezione **[[po_add_title]]**.
2. Scegli il collegamento in **[[po_kind]]**.
3. Inserisci un nome breve in **[[po_name]]**, per esempio «HAMNET» o «70 cm». Comparirà nella barra del titolo e nel monitor.
4. Compila i campi del collegamento. La guida si trova nella pagina indicata nella tabella qui sopra.
5. Lascia tutto il resto ai valori predefiniti e fai clic su **[[po_add]]**.
6. Controlla nell'elenco delle porte che in **[[po_calls]]** sia spuntato il tuo nominativo.

::: warning Senza nominativo non si trasmette
Se la porta mostra «[[port_no_call]]», non puoi usarla per collegarti. Metti la spunta in **[[po_calls]]**. La stessa assegnazione si trova in **[[set_nav_callsign]]**, vedi [Configurare il nominativo](../start/callsign).
:::

## Che cosa significa lo stato di una porta

Ogni porta compare nella barra del titolo con un punto colorato e nell'elenco delle porte con il suo stato.

| Indicazione | Significato | Che cosa fare? |
|---|---|---|
| **[[port_up]]** (verde) | La porta è aperta. | Niente. |
| **[[port_up_quiet]]** (punto verde vuoto) | Solo AXUDP: dalla stazione remota non è mai arrivato nulla, oppure nulla negli ultimi 10 minuti. | Normale con una porta nuova. Altrimenti vedi [ricerca guasti](./troubleshooting#nothing-received). |
| **[[port_reconnecting]]** (giallo) | Al momento l'apparecchio o il programma non è raggiungibile. | hamterm continua a provare da solo. |
| **[[port_busy]]** (rosso) | Un altro programma sta usando la porta UDP. | Chiudi l'altro programma, poi **[[port_retry]]**. |
| **[[port_error]]** (rosso) | La porta non si può aprire. | Passa sul punto con il mouse per vedere il motivo. |
| **[[port_off]]** (grigio) | La porta è spenta. | Accendila se ti serve. |

Con una scheda audio il punto diventa rosso mentre hamterm trasmette.

## Il menu della porta

Un clic su una porta nella barra del titolo apre un menu con l'indirizzo, i nominativi e i comandi più importanti. Per lo stato preciso passa sulla porta con il mouse.

- **[[port_reconnect]]** riapre la porta, per esempio dopo aver ricollegato un cavo.
- **[[port_disable]]** e **[[port_enable]]** spengono e accendono la porta. È lo stesso interruttore di **[[po_active]]** nell'elenco delle porte.
- **[[port_settings]]** ti porta a questa pagina delle impostazioni.

![Menu della porta nella barra del titolo](/shots/it/port-menu.png)

## Modificare, spegnere ed eliminare una porta

- **[[po_edit]]** carica la porta nel modulo, e il titolo diventa **[[po_edit_title]]**. Le modifiche valgono solo dopo **[[po_save]]**.
- **[[po_active]]**: [[po_active_title]] Le impostazioni restano.
- **[[po_delete]]** chiede **[[po_delete_confirm]]** e rimuove la porta al secondo clic.

Le modifiche ad apparecchio, PTT, indirizzo o modem riavviano la porta e chiudono le connessioni aperte. Tutto il resto vale [mentre la porta è in funzione](./parameters#live). Quando salvi o elimini, di solito hamterm ti avvisa prima:

> [[po_warn_one]]

Con più connessioni il testo è «[[po_warn_many]]», con il numero al posto di {n}. Se su una scheda audio funzionano più modem, il riavvio li riguarda tutti: «[[po_warn_channel_one]]» oppure «[[po_warn_channel_many]]». **[[po_warn_confirm]]** esegue la modifica e chiude le connessioni.

::: warning Nessun avviso quando spegni
**[[po_active]]**, **[[port_disable]]** e **[[port_reconnect]]** chiudono subito le connessioni aperte. Solo con una scheda audio con più modem hamterm chiede conferma anche qui.
:::

## Più porte contemporaneamente

Puoi usare insieme, per esempio, HAMNET, un TNC e una scheda audio. Due porte attive non devono però avere nulla in comune: né la porta UDP locale, né la porta seriale, il dispositivo audio o il PTT. Se per lo stesso apparecchio ti servono due configurazioni, crea due porte e accendine sempre una sola.

Se due porte ascoltano la stessa frequenza, risponde solo una: quella su cui passa la connessione, oppure la prima in caso di chiamata in arrivo. In MONITOR ogni frame compare comunque su entrambe le porte.

## Per proseguire

- [Parametri](./parameters): TX delay, lunghezza dei pacchetti e set di caratteri
- [Ricerca guasti](./troubleshooting): ordinata per sintomo, con tutti i messaggi di errore
