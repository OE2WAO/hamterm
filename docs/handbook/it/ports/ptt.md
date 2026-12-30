# PTT: accendere il trasmettitore

Con una [porta con scheda audio](./soundcard) hamterm deve dire alla radio quando trasmettere. Lo imposti in **[[po_sc_ptt]]**. Per un [modem esterno](./external-modem#ptt) questa pagina vale solo se a comandare il trasmettitore deve essere hamterm.

::: danger Attiva il limite di tempo di trasmissione
Attiva sulla radio il limite di tempo di trasmissione (TOT), per esempio un minuto. Interrompe la trasmissione anche se si guastano computer, cavo o programma.
:::

## Quale tipo è adatto?

| La tua attrezzatura | Scelta |
|---|---|
| Icom con USB o cavo CI-V | [[po_sc_ptt_civ]] |
| Interfaccia USB con CM108/CM119 o cavo AIOC | [[po_sc_ptt_cm108]] |
| Interfaccia con porta seriale | [[po_sc_ptt_rts]], altrimenti [[po_sc_ptt_dtr]] |
| Interfaccia che commuta da sola in presenza di audio | [[po_sc_ptt_none]] |

Usa il VOX solo se non c'è altro modo. Commuta in ritardo e può tagliare l'inizio dei pacchetti.

![Scelta del PTT](/shots/it/form-ptt.png)

## [[po_sc_ptt_rts]] e [[po_sc_ptt_dtr]] {#serial}

L'interfaccia comanda il trasmettitore attraverso una linea della porta seriale.

1. Scegli **[[po_sc_ptt_rts]]**. È la linea più comune.
2. In **[[po_sc_ptt_device]]** scegli la porta seriale dell'interfaccia, per esempio `COM7` o `/dev/ttyUSB0`.
3. Salva e prova, vedi sotto. Se il trasmettitore non si accende, prova **[[po_sc_ptt_dtr]]**.

In Linux il tuo utente deve appartenere al gruppo `dialout`, vedi [KISS seriale](./kiss-serial).

## [[po_sc_ptt_civ]] {#civ}

hamterm invia alla radio Icom il comando di trasmissione.

1. Scegli **[[po_sc_ptt_civ]]**.
2. In **[[po_sc_ptt_device]]** scegli la porta CI-V. L'IC-705 compare con **due** porte seriali. Se la prima non funziona, prendi l'altra.
3. Inserisci l'indirizzo della tua radio in **[[po_sc_civ_addr]]**. Lo trovi nella sezione CI-V del menu della radio. L'impostazione di fabbrica dell'IC-705 è `A4`.
4. Imposta **[[po_sc_civ_baud]]** come sulla radio.

| Campo | Predefinito | Ammesso |
|---|---|---|
| [[po_sc_civ_addr]] | A4 | due caratteri, da 0 a 9 e da A a F |
| [[po_sc_civ_baud]] | 115200 | da 1200 a 115200 |

## [[po_sc_ptt_cm108]] {#cm108}

Il chip della scheda audio USB comanda da sé il trasmettitore. Non serve una porta seriale.

1. Scegli **[[po_sc_ptt_cm108]]**.
2. Scegli la scheda audio in **[[po_sc_ptt_hid]]**. Se manca, fai clic su **[[po_rescan]]**.
3. Lascia **[[po_sc_gpio]]** su 3, a meno che il manuale della tua interfaccia non indichi un altro pin. Sono possibili i valori da 1 a 8.

> [[po_sc_cm108_hint]]

- **«[[po_sc_cm108_none]]»:** la scheda audio ha un altro chip, oppure in Linux manca il permesso. Stacca e ricollega l'USB.
- **«[[po_sc_cm108_missing]]»:** l'apparecchio è in una presa USB diversa da quella usata durante la configurazione. Selezionalo di nuovo o rimettilo dov'era.

::: info Stato delle prove
Finora questo tipo di PTT è stato provato solo con un apparecchio simulato, non con un'interfaccia vera.
:::

## [[po_sc_ptt_none]] {#vox}

hamterm non comanda nulla. È la radio o l'interfaccia a dover riconoscere l'audio e trasmettere. In questo caso porta **[[po_tnc_txdelay]]** a 500 ms o più, così il trasmettitore è pronto prima dei dati.

## Provare

1. Collega un'antenna, o meglio un carico fittizio, e imposta bassa potenza.
2. Salva la porta e collegati al tuo stesso nominativo con un altro SSID.
3. La radio deve passare brevemente in trasmissione e **tornare subito dopo in ricezione**. In quel momento il punto della porta nella barra del titolo diventa rosso.
4. Poiché nessuno risponde, hamterm ripete la chiamata a intervalli crescenti. È giusto così. Interrompi il tentativo con `Ctrl` + `D`.

Se il trasmettitore resta acceso, spegni la radio e scegli un'altra linea o un'altra porta seriale.

## Problemi frequenti

- **Il trasmettitore si accende già quando colleghi o avvii:** il driver o un altro programma attiva le linee RTS e DTR. Lascia spenta la radio finché la porta non è aperta in hamterm: a quel punto entrambe le linee sono disattivate. Non creare una porta **[[po_kind_kiss_serial]]** per la stessa porta seriale, perché tiene attive entrambe le linee.
- **Il trasmettitore si accende ma non c'è audio:** controlla **[[po_sc_output]]**, e sulla radio se l'audio viene preso dalla presa USB o da quella dati.
- **La porta seriale è in uso:** la sta usando un altro programma o un'altra porta. Ogni PTT appartiene a una sola porta.
