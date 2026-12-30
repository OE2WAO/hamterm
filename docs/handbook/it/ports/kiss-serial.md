# KISS seriale (USB, Bluetooth)

Con **[[po_kind_kiss_serial]]** hamterm parla con un TNC su una porta seriale. Può essere un apparecchio a sé o un TNC dentro la radio, collegato via USB o Bluetooth. Il TNC deve supportare **KISS**, come quasi tutti.

Per le radio Kenwood c'è una [guida a parte](./kenwood).

## Trovare la porta seriale

::: code-group

```text [Windows]
1. Collega e accendi l'apparecchio, installa il driver del produttore.
2. Apri Gestione dispositivi, sezione "Porte (COM e LPT)".
3. La voce che compare quando colleghi l'apparecchio è quella giusta,
   per esempio COM5.
```

```text [Linux, Raspberry Pi]
1. Collega e accendi l'apparecchio.
2. Scrivi in un terminale:  ls /dev/ttyACM* /dev/ttyUSB*
3. La voce che compare quando colleghi l'apparecchio è quella giusta,
   per esempio /dev/ttyACM0.
```

```text [Bluetooth]
1. Associa l'apparecchio al computer.
2. Windows crea una porta COM per il servizio "Porta seriale".
   Se le voci sono due, di solito è quella in uscita.
3. In Linux la porta si chiama per esempio /dev/rfcomm0.
```

:::

::: warning Linux: serve il permesso
[[po_hint_linux]]
:::

## Creare la porta

![Modulo per KISS seriale](/shots/it/form-kiss-serial.png)

1. Scegli **[[po_kind]]**: **[[po_kind_kiss_serial]]** e inserisci un nome.
2. Scegli il tuo apparecchio in **[[po_device_list]]**. Quelli che colleghi compaiono da soli dopo qualche secondo. Se manca, ricollegalo o fai clic su **[[po_rescan]]**.
3. Imposta **[[po_baud]]** sul valore configurato nel TNC.
4. Scegli la **[[po_init]]**, vedi sotto.
5. Imposta **[[po_radio_baud]]** sulla velocità usata via radio.
6. Fai clic su **[[po_add]]**.

Se nell'elenco c'è «[[po_device_none]]», inserisci tu il nome in **[[po_device]]**.

## Quale sequenza di avvio?

Molti TNC partono in un modo comandi e vanno prima portati in modo KISS. Se ne occupa la **[[po_init]]**.

| Scelta | Quando? |
|---|---|
| **[[po_init_none]]** | Il TNC parte sempre in modo KISS. È il caso dei TNC solo KISS come NinoTNC o Mobilinkd. hamterm non invia allora alcun comando. |
| **[[po_init_kenwood_tn]]** | Queste radio, vedi [Kenwood](./kenwood). |
| **[[po_init_kenwood]]** | Queste radio, vedi [Kenwood](./kenwood). |
| **[[po_init_the_firmware]]** | TNC2 con questo firmware, vedi [sotto](#tf). |
| **[[po_init_custom]]** | Qualsiasi altro TNC con un modo comandi. |

### TNC2 con TheFirmware {#tf}

I vecchi TNC2 usano spesso **TheFirmware** di NORD><LINK. Il profilo **[[po_init_the_firmware]]** li porta in modo KISS con il comando `ESC @K` quando si apre la porta. Di AX.25 si occupa poi hamterm, l'hostmode non serve.

1. Imposta **[[po_baud]]** sul valore dei DIP switch del TNC, spesso 9600. Il TNC deve usare 8 bit di dati senza parità.
2. In **[[po_init]]** scegli **[[po_init_the_firmware]]**.
3. Se usi il TNC anche con altri programmi, attiva **[[po_exit_kiss]]**.

Se la porta diventa verde ma non arriva nulla, probabilmente il TNC non è passato al modo KISS. Spegnilo e riaccendilo, poi fai lo stesso con la porta in hamterm. La sua risposta al comando si vede nel **[[nav_monitor]]** con **[[mon_debug]]**. Alcune versioni non contengono KISS: in quel caso serve un'altra EPROM.

::: info
[[po_init_tf_hint]]
:::

### Comandi personalizzati

In **[[po_init_lines]]** inserisci quello che serve al tuo TNC per attivare KISS. [[po_init_lines_hint]] Tra una riga e l'altra hamterm fa una breve pausa. Per molti TNC con comandi TNC2 basta:

```
KISS ON
RESTART
```

Controlla nel manuale del tuo TNC. In alcuni apparecchi il comando ha un altro nome.

**[[po_exit_kiss]]**: [[po_exit_kiss_d]] Attivalo se usi il TNC anche con altri programmi.

## I campi {#fields}

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_device]] | Nome della porta seriale | vuoto | per es. `COM5`, `/dev/ttyACM0` |
| [[po_baud]] | Velocità tra computer e TNC, **non** via radio | 9600 | da 1200 a 115200 |
| [[po_channel]] | Canale radio del TNC, conta solo nei TNC con più canali | 0 | da 0 a 15 |
| [[po_init]] | Come il TNC passa in modo KISS | [[po_init_none]] | vedi sopra |
| [[po_radio_baud]] | [[po_radio_baud_hint]] | 1200 | 1200, 9600 |
| [[po_tnc_device]] | [[po_tnc_device_d]] | attivo | vedi [Parametri](./parameters) |

::: tip Due velocità diverse
**[[po_baud]]** vale per il cavo, **[[po_radio_baud]]** per la radio. Non hanno nulla a che fare l'una con l'altra. Con gli apparecchi USB la prima spesso non ha alcun effetto.
:::

## Se l'apparecchio scompare

Se stacchi il cavo o spegni l'apparecchio, la porta mostra «[[port_reconnecting]]». hamterm prova a riaprirla ogni 5 secondi.

## Problemi frequenti

- **L'apparecchio è in uso:** una porta seriale può essere usata da un solo programma. Chiudi gli altri programmi terminal o di programmazione.
- **La porta è verde ma non si riceve nulla:** di solito il TNC non è in modo KISS. Controlla **[[po_init]]** e **[[po_baud]]**.
- **Altri programmi non capiscono più il TNC:** è ancora in modo KISS. Spegnilo e riaccendilo. Con la sequenza di avvio **[[po_init_custom]]** puoi evitarlo attivando **[[po_exit_kiss]]**.

::: info Stato delle prove
Con TNC diversi dalle [radio Kenwood](./kenwood), KISS seriale è stato provato finora solo con apparecchi simulati, e Bluetooth per niente. I resoconti sono benvenuti, preferibilmente come [segnalazione su GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
