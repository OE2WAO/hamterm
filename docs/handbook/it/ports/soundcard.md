# Scheda audio

Con il tipo di connessione **[[po_kind_soundcard]]** il TNC è hamterm stesso. Genera e decodifica i toni, la radio li trasmette. Non ti servono né un TNC né un altro programma.

> [[po_sc_hint]]

## Come funziona l'insieme

![Computer e radio sono collegati da audio ricevuto, audio trasmesso e PTT](/diagrams/soundcard-it.svg)

Devono funzionare tre vie: l'**audio dalla radio** al computer, l'**audio verso la radio** e il **PTT**, che accende il trasmettitore. Configurale in quest'ordine.

## Che cosa ti serve

Una di queste possibilità:

- **Radio con scheda audio USB integrata**, per esempio l'IC-705. Basta un cavo USB per audio e PTT.
- **Interfaccia radio USB** con scheda audio e PTT, per esempio con chip CM108 o un cavo AIOC.
- **Normale scheda audio USB** con cavi verso la presa dati della radio, più un circuito PTT su una porta seriale.

## Passo 1: creare la porta

![Modulo per la scheda audio](/shots/it/form-soundcard.png)

1. Scegli **[[po_kind]]**: **[[po_kind_soundcard]]** e inserisci un nome.
2. In **[[po_sc_input]]** scegli il dispositivo audio che **riceve** dalla radio. Con le radio USB si chiama spesso «USB Audio CODEC». Se lo colleghi solo adesso, compare da solo dopo qualche secondo; altrimenti usa **[[po_rescan]]**.
3. In **[[po_sc_output]]** scegli il dispositivo audio che **invia** alla radio, di solito con lo stesso nome.
4. Lascia **[[po_md_mode]]** su **[[po_md_mode_afsk]]** e **[[po_md_baud]]** su 1200. È l'impostazione più comune in VHF/UHF.
5. Per ora imposta **[[po_sc_ptt]]** su **[[po_sc_ptt_none]]**. Così regoli la ricezione senza trasmettere nulla.
6. Fai clic su **[[po_add]]**.

Se nell'elenco c'è «[[po_sc_none_found]]», non è collegato alcun dispositivo audio oppure il sistema operativo non lo riconosce.

Se colleghi una scheda audio USB a un'altra presa o a un hub, Windows le dà spesso un nuovo nome. In quel caso scegli di nuovo entrambi i dispositivi.

Se hamterm segnala che il dispositivo è occupato, lo sta usando un altro programma. Basta anche una finestra aperta delle impostazioni audio.

::: warning Disattiva il VOX sulla radio
Se sulla radio è attivo il VOX, trasmette appena c'è audio, anche senza PTT.
:::

## Passo 2: regolare la ricezione

1. Sintonizza la radio su una frequenza con traffico packet.
2. Apri la porta con **[[po_edit]]**. L'indicatore **[[po_sc_level]]** si muove. (Se manca: «[[po_sc_level_hint]]»)
3. Aspetta un segnale e regola il volume. [[po_sc_level_help]]
4. Apri il **[[nav_monitor]]**: lì compaiono i pacchetti ricevuti con i nominativi.

![Indicatore di livello nella zona verde](/shots/it/level.png)

| Valore durante la ricezione | Significato | Rimedio |
|---|---|---|
| sotto −30 dBFS | troppo basso | alza il volume sulla radio o il livello di registrazione nel sistema operativo |
| da −20 a −6 dBFS | giusto | lascia così |
| sopra −6 dBFS | troppo alto, l'audio è distorto | abbassa il volume |

Il punto **[[po_sc_dcd]]** si accende quando hamterm riconosce un segnale dati: «[[po_sc_dcd_title]]». Finché è acceso, hamterm rimanda la trasmissione. Mentre è hamterm a trasmettere compare **[[po_sc_tx]]**.

::: tip Squelch
Uno squelch aperto non disturba hamterm: il solo rumore non conta come canale occupato. Con lo squelch aperto, inoltre, non perdi l'inizio dei pacchetti.
:::

### Disattivare l'elaborazione dell'audio

Il sistema operativo non deve modificare l'audio. In Windows:

1. Apri le impostazioni audio e le proprietà del dispositivo di registrazione.
2. Disattiva tutti i **miglioramenti audio**, compresi la soppressione del rumore e il guadagno automatico.
3. Fai lo stesso per il dispositivo di riproduzione.
4. Non usare il dispositivo audio della radio come dispositivo predefinito. Altrimenti trasmetti i suoni di Windows.

## Passo 3: configurare il PTT

Ora scegli come hamterm accende il trasmettitore. C'è una [guida a parte](./ptt).

## Passo 4: regolare il livello di trasmissione

1. Comincia con un **[[po_sc_tx_level]]** del 30 % e bassa potenza.
2. Stabilisci una connessione e ascolta con un secondo ricevitore.
3. Alza il livello finché le altre stazioni ti ricevono in modo affidabile. Se l'audio è distorto o molto più forte di quello delle altre stazioni, torna indietro.

[[po_sc_tx_level_hint]] Un livello **troppo alto** è il motivo più frequente per cui non ti sentono: il trasmettitore limita e i toni diventano illeggibili.

Dopo **[[po_save]]** il nuovo valore vale dalla trasmissione successiva. Le connessioni aperte restano.

## I campi

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_sc_input]] | Dispositivo audio per ricevere | vuoto | diverso per ogni porta |
| [[po_sc_output]] | Dispositivo audio per trasmettere | vuoto | diverso per ogni porta |
| [[po_sc_channel]] | Quale canale di un ingresso stereo viene usato: [[po_sc_ch_mono]], [[po_sc_ch_left]] o [[po_sc_ch_right]]. Cambialo solo se l'interfaccia fornisce l'audio da un lato solo. | [[po_sc_ch_mono]] | vedi significato |
| [[po_sc_tx_level]] | Volume dell'audio trasmesso | 50 % | da 0 a 100 % |
| [[po_sc_ptt]] | vedi [PTT](./ptt) | [[po_sc_ptt_rts]] | cinque tipi |
| [[po_md_mode]], [[po_md_baud]] e altri | vedi [Modi e modem aggiuntivi](./modems) | AFSK, 1200 | |
| [[po_tnc]] | vedi [Parametri](./parameters). [[po_sc_tnc_hint]] | | |

## Esempio: IC-705 via USB

Con questa radio hamterm è stato provato a 1200 baud.

1. Collega l'IC-705 via USB e, se serve, installa il driver USB di Icom.
2. Sulla radio scegli **FM-D** (FM con modo dati).
3. In hamterm scegli «USB Audio CODEC» per ingresso e uscita.
4. Imposta **[[po_sc_ptt]]** su **[[po_sc_ptt_civ]]**, indirizzo `A4`, vedi [PTT](./ptt#civ).
5. Livelli sulla radio: nel menu `SET › Connectors`, «ACC/USB AF Output Level» per la ricezione e «USB MOD Level» per la trasmissione.

Finora con l'IC-705 le velocità oltre 1200 baud non hanno funzionato, probabilmente per i suoi filtri interni.

## Buono a sapersi

- **Stessa frequenza di campionamento:** ingresso e uscita devono offrire la stessa. Altrimenti la porta segnala un errore che le indica entrambe. In quel caso impostale entrambe su 48.000 Hz nel sistema operativo.
- **Due schede audio uguali** con lo stesso nome non sono distinguibili per hamterm.
- **Tempo di trasmissione:** una trasmissione dura al massimo 20 secondi, poi hamterm spegne il trasmettitore.
- **Raspberry Pi e PC a 32 bit:** lì la scheda audio non è ancora stata provata su hardware reale.
