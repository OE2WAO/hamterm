# Usare la mappa

## Con il mouse

| Azione | Effetto |
|---|---|
| Trascinare | sposta la mappa |
| Rotellina | ingrandisce e riduce |
| Clic su un simbolo | seleziona la stazione. Se nello stesso punto ce n'è più di una, un altro clic seleziona la successiva. |
| Clic su un nominativo | mostra con delle linee chi ha ricevuto la stazione; per palloni e altri oggetti in movimento, chi li segnala |
| Clic su una traccia | ingrandisce su questa traccia |
| Clic su un punto della traccia selezionata | lo evidenzia e mostra a destra il relativo pacchetto |
| Clic su un punto vuoto | annulla la selezione |
| Tasto destro | torna alla vista precedente |
| Trascinare con il tasto destro | ingrandisce su quest'area |

Sotto la mappa ci sono le coordinate, il locatore e la distanza dal luogo selezionato al puntatore del mouse.

## La barra sopra la mappa

- **[[aprs_view]]** apre un menu:
  - **[[aprs_view_maps]]** cambia la mappa, **[[aprs_view_bright]]** regola la luminosità.
  - **[[aprs_reload]]** recupera di nuovo dalla fonte l'area visibile.
  - **[[aprs_tracks]]** e **[[aprs_names]]** mostrano e nascondono tracce e nominativi. Una traccia comincia dalla prima segnalazione che hai ricevuto. Via NET sono solo quelle entro il raggio impostato.
- **[[aprs_me]]** va alla tua posizione.
- Il campo di ricerca trova le stazioni dell'elenco.

## Quanto restano visibili le stazioni?

In **[[aprs_view]] › [[aprs_view_bright]]** imposti:

- **[[aprs_look_full]]**: per quanto una stazione resta del tutto visibile dopo l'ultima ricezione, 6 ore in partenza.
- **[[aprs_look_fade]]**: in questo tempo poi sbiadisce e scompare dalla mappa, 30 minuti in partenza.

Nell'elenco resta più a lungo. Gli altri cursori rendono più chiari o più scuri testo, simboli, tracce e mappa, e **[[aprs_look_reset]]** ripristina tutto.

## Filtro delle tracce

Il pulsante **F** sotto la mappa nasconde i punti poco credibili, per esempio salti di molti chilometri o beacon ripetuti in ritardo. In partenza è attivo. Se manca una parte di una traccia, disattivalo.

## Altitudine e misure nel tempo {#track}

Se selezioni una stazione o un oggetto con valori che cambiano, hamterm mostra in basso a sinistra i grafici delle ultime 24 ore:

- **[[aprs_tr_alt]]**, **[[aprs_tr_speed]]** e **[[aprs_tr_climb]]**, per esempio per palloni, radiosonde e veicoli. Se la stazione non indica la velocità di salita, hamterm la calcola dall'altitudine.
- **[[aprs_tr_temp]]**, **[[aprs_tr_press]]**, **[[aprs_tr_hum]]** e **[[aprs_tr_volt]]**, se sono contenuti nel beacon.
- Canali numerati per i tracker che inviano la telemetria in forma breve. Il beacon non dice che cosa significa un canale, perciò viene mostrato il valore grezzo.

Se passi il mouse su un grafico, tutti mostrano i valori di quel momento e un punto rosso indica il luogo sulla mappa. Con × chiudi i grafici.

![Andamento di una radiosonda](/shots/it/aprs-track.png)

## Meteo

- Se selezioni una stazione meteo, hamterm mostra le ultime 24 ore.
- Il tasto `w` mostra solo le stazioni meteo. Premuto di nuovo colora la mappa in base alla temperatura, una terza volta chiude la vista.

![Mappa delle temperature](/shots/it/aprs-weather.png)

I valori palesemente sbagliati vengono esclusi da hamterm. Accanto al nominativo compaiono su sfondo grigio.

## Emergenza {#emergency}

Quando una stazione segnala un'emergenza, hamterm apre da solo la mappa, mostra la stazione e ci mette sopra un messaggio. Un suono si ripete finché non reagisci.

![Messaggio di emergenza sopra la mappa](/shots/it/aprs-emergency.png)

::: warning hamterm non allerta nessuno
Il messaggio lo vedi solo tu. Se serve aiuto, chiama i servizi di emergenza, in Europa il 112. Con **[[aprs_emg_copy]]** copi la posizione. In gradi decimali puoi incollarla direttamente in un servizio di mappe.
:::

| Pulsante | Effetto |
|---|---|
| **[[aprs_emg_ack]]** | ferma il suono. Una riga sottile e la cornice intorno alla stazione restano finché non scegli **[[close]]** o la stazione non termina l'emergenza. |
| **[[aprs_emg_msg]]** | apre la conversazione con la stazione |
| **[[aprs_emg_sound_off]]** | ferma solo il suono, fino alla prossima nuova emergenza |

Sono un'emergenza lo stato Mic-E «Emergency», il simbolo `\!` o le parole chiave `!EMERGENCY!` e `!EM!` nel commento, nello stato o in un messaggio personale per te. I gruppi si esercitano con `!TESTALARM!`: hamterm mostra allora **[[aprs_emg_test]]** in arancione.

Via radio conta ogni beacon, via NET solo quelli entro il [raggio](./setup#net) impostato. Un messaggio per te conta sempre. Se la stazione cambia testo, hamterm avvisa di nuovo, ma non per lo stesso testo. Se cambiano solo delle cifre, non conta come testo nuovo. Ogni nuova segnalazione è anche nel [registro](../contacts/log). Se vuoi solo la voce e nessun avviso, disattiva **[[aps_emergency]]** in **[[nav_settings]] › [[set_aprs]] › [[set_nav_general]]**. Dai [mittenti ignorati](./setup#ignore) non arrivano né avvisi né voci.

## Scorciatoie da tastiera {#keys}

Funzionano solo nella vista APRS e quando non stai scrivendo in un campo. Maiuscole e minuscole sono diverse. `?` mostra l'elenco nel programma.

| Tasto | Effetto |
|---|---|
| `w` | [[aprs_key_w]] |
| `Esc` | [[aprs_key_esc]] |
| `0` | [[aprs_key_0]] |
| `.` | [[aprs_key_dot]] |
| `<` `>` | [[aprs_key_step]] |
| `b` | [[aprs_key_b]] |
| `Tab` | [[aprs_key_tab]] |
| `c` | [[aprs_key_c]] |
| `+` `-` | [[aprs_key_zoom]] |
| `(` `)` | [[aprs_key_bright]] |
| `7` `8` `9` / `6` | [[aprs_key_maps]] |
| `f` | [[aprs_key_tf]] |
| `l` | [[aprs_key_l]] |
| `T` | [[aprs_key_t]] |
| `~` | [[aprs_key_tilde]] |
| `F` | [[aprs_key_f]] |
| `M` | [[aprs_key_m]] |

## Dal monitor alla mappa

Nel monitor i pacchetti con una posizione hanno un simbolo di mappa. Un clic mostra il punto sulla mappa.

## Unità

Chilometri o miglia, gradi Celsius o Fahrenheit e il formato delle coordinate si impostano in **[[nav_settings]] › [[set_program]] › [[set_language]]**.
