# Kenwood TH-D74/D75, TH-D72/TM-D710 e TS-2000

Queste radio hanno un TNC integrato. hamterm lo accende quando si apre la porta e lo spegne quando si chiude. **Non devi attivare KISS o PACKET sulla radio.** Fa eccezione il [TS-2000](#ts2000), che richiede prima alcune impostazioni nel menu.

## Collegare la radio

1. In Windows installa il driver USB di Kenwood.
2. Collega la radio via USB e accendila. TH-D74 e TH-D75 si possono anche associare via Bluetooth.
3. Sulla radio imposta la **banda dati** sulla frequenza che vuoi usare per il Packet Radio. L'altra banda resta libera per la fonia.
4. Tieni chiuso lo squelch, così il TNC riconosce quando il canale è libero.

## TH-D74 e TH-D75

![Modulo per il TH-D75](/shots/it/form-kenwood.png)

1. Crea una porta con **[[po_kind]]** **[[po_kind_kiss_serial]]**.
2. Scegli la radio in **[[po_device_list]]**. Di solito compare con il suo nome.
3. Scegli **[[po_init_kenwood_tn]]** come **[[po_init]]**.
4. Scegli la **[[po_data_band]]**: **[[po_data_band_a]]** o **[[po_data_band_b]]**.
5. Scegli la **[[po_radio_baud]]**: 1200 o 9600.
6. Fai clic su **[[po_add]]**.

> [[po_hint_d75]]

La porta è pronta dopo poco più di 2 secondi. Un clic sulla porta nella barra del titolo mostra poi che cosa ha comunicato la radio: modello, firmware, velocità, banda e se all'avvio il canale era libero.

## TH-D72 e TM-D710

1. Crea una porta con **[[po_kind]]** **[[po_kind_kiss_serial]]**.
2. Scegli la porta seriale e lascia **[[po_baud]]** su 9600.
3. Scegli **[[po_init_kenwood]]** come **[[po_init]]**.
4. Scegli **[[po_data_band]]** e **[[po_radio_baud]]**.
5. Fai clic su **[[po_add]]**.

> [[po_hint_d72]]

Qui l'avvio richiede poco più di 5 secondi, perché nel frattempo il TNC si riavvia.

## TS-2000 {#ts2000}

Il TNC integrato lavora a 1200 e 9600 baud. Collega la presa **COM** della radio al computer con un cavo seriale diritto (non null modem), se serve con un adattatore USB-seriale.

**Sulla radio**

| Menu | Impostazione |
|---|---|
| 46 | Banda dati: MAIN o SUB |
| 47 | Velocità via radio: 1200 o 9600 |
| 55 | ON, sul display compare «PKT» |
| 56 | Velocità della presa COM: 9600 |

**In hamterm**

1. Crea una porta con **[[po_kind]]** **[[po_kind_kiss_serial]]**.
2. Scegli la porta seriale e lascia **[[po_baud]]** su 9600.
3. Scegli **[[po_init_custom]]** come **[[po_init]]** e inserisci queste righe. Per 9600 baud via radio scrivi `HB 9600`:

   ```text
   XFLOW OFF
   HB 1200
   KISS ON
   RESTART
   ```

4. Attiva **[[po_exit_kiss]]**.
5. Imposta **[[po_radio_baud]]** sullo stesso valore della riga `HB`.
6. Fai clic su **[[po_add]]**.

Finché il menu 55 è su ON, nessun altro programma può comandare la radio dalla presa COM. Dopo l'uso riportalo su OFF. Il TNC non è adatto al Packet Radio a 300 baud in onde corte: per quello c'è la [scheda audio](./soundcard).

## I campi

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_data_band]] | Banda su cui il TNC trasmette e riceve. [[po_data_band_hint]] | [[po_data_band_a]] | A, B |
| [[po_radio_baud]] | Velocità via radio. hamterm la imposta anche sulla radio. | 1200 | 1200, 9600 |
| [[po_baud]] | Velocità della porta seriale | 9600 | da 1200 a 115200 |

Gli altri campi sono descritti in [KISS seriale](./kiss-serial#fields).

## Problemi frequenti

- **«[[port_dev_tnc_refused]]» nel menu della porta** (TH-D74/D75): il TNC della radio si è bloccato. Spegni e riaccendi la radio.
- **Il TH-D75 non reagisce più e il display mostra «STA»:** è stato osservato durante trasferimenti lunghi a 9600 baud. Aiuta solo riavviare la radio. Per i file lunghi usa 1200 baud.
- **Dopo un arresto anomalo il TH-D72 non si comporta più come al solito:** è ancora in modo KISS. Spegnilo e riaccendilo.
- **TS-2000: la porta è verde ma non arriva nulla:** sul display compare «PKT» e il menu 56 corrisponde a **[[po_baud]]**? Se sì, spegni e riaccendi la radio e poi fai lo stesso con la porta in hamterm.
- **Non trasmette nulla:** è selezionata la banda dati giusta? Il canale è libero e lo squelch chiuso?

Altre cause nella [ricerca guasti](./troubleshooting).

::: info Stato delle prove
Le sequenze di avvio sono state provate su un TH-D72 e un TH-D75, e anche il TS-2000 funziona. Con TH-D74, TM-D710 e Bluetooth non c'è ancora esperienza. I resoconti sono benvenuti, preferibilmente come [segnalazione su GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
