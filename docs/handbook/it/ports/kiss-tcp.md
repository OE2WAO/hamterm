# KISS su TCP (Direwolf)

Con **[[po_kind_kiss_tcp]]** hamterm usa un TNC che un altro programma mette a disposizione attraverso la rete. Di solito è **Direwolf**, un TNC software per schede audio. Può funzionare sullo stesso computer o su un altro, per esempio un Raspberry Pi accanto alla radio.

::: tip Mi serve Direwolf?
Non per forza. hamterm può usare una scheda audio anche [direttamente](./soundcard). Direwolf conviene se è già in funzione, se più programmi condividono la radio o se la radio è collegata a un altro computer.
:::

## Preparare Direwolf

Direwolf legge le impostazioni dal file `direwolf.conf`. Per cominciare basta questo:

```
ADEVICE USB
CHANNEL 0
MYCALL OE0AAA
MODEM 1200
PTT CM108
```

- `ADEVICE` indica la scheda audio. In Windows basta una parte univoca del nome. In Linux usa per esempio `plughw:1,0`.
- `MYCALL` è il tuo nominativo.
- `PTT` dipende dal tuo circuito. Le possibilità sono nel manuale di Direwolf.

Avvia Direwolf prima di hamterm. In partenza offre KISS su TCP sulla porta **8001**.

## Creare la porta

![Modulo per KISS su TCP](/shots/it/form-kiss-tcp.png)

1. Scegli **[[po_kind]]**: **[[po_kind_kiss_tcp]]** e inserisci un nome.
2. In **[[po_tcp_host]]** inserisci `127.0.0.1` se Direwolf funziona sullo stesso computer, altrimenti l'indirizzo dell'altro computer.
3. Lascia **[[po_tcp_port]]** su 8001 e **[[po_channel]]** su 0.
4. Imposta **[[po_radio_baud]]** sulla velocità usata via radio.
5. Fai clic su **[[po_add]]**. La porta diventa verde appena Direwolf risponde.

## I campi

| Campo | Significato | Predefinito | Ammesso |
|---|---|---|---|
| [[po_tcp_host]] | Computer su cui funziona Direwolf | 127.0.0.1 (questo computer) | nome, IPv4 o IPv6 |
| [[po_tcp_port]] | Porta KISS di Direwolf (non la porta AGW 8000) | 8001 | da 1 a 65535 |
| [[po_channel]] | Canale radio in Direwolf, lì si chiama `CHANNEL` | 0 | da 0 a 15 |
| [[po_radio_baud]] | [[po_radio_baud_hint]] Non cambia la velocità in Direwolf. | 1200 | 1200, 9600 |
| [[po_tnc_device]] | [[po_tnc_device_d]] | attivo | vedi [Parametri](./parameters) |

**Più canali:** se il tuo Direwolf ha più canali, crea una porta per ogni canale, con lo stesso indirizzo e il relativo numero di canale.

## Direwolf su un altro computer

1. Inserisci in **[[po_tcp_host]]** l'indirizzo di quel computer, per esempio `192.0.2.20`.
2. Nel suo firewall apri la porta TCP 8001 per la tua rete.

::: danger Nessuna protezione dell'accesso
[[po_hint_remote]] Chiunque raggiunga l'indirizzo può trasmettere con la tua radio. Non aprire mai la porta verso internet.
:::

## Se il collegamento cade

Se chiudi Direwolf o la rete viene a mancare, la porta mostra «[[port_reconnecting]]». hamterm riprova dopo 2 secondi, poi a intervalli crescenti fino a 30 secondi. **[[port_reconnect]]** nel menu della porta prova subito.

## Problemi frequenti

- **La porta non diventa verde:** Direwolf è in funzione? La porta 8001 è giusta?
- **La porta è verde ma non arriva nulla:** la finestra di Direwolf mostra pacchetti ricevuti? Se no, il problema è l'audio, non hamterm. Se sì, controlla il canale.
- **Non trasmette nulla:** qui è Direwolf a comandare il PTT, non hamterm. Controlla lì la riga `PTT`.

::: info Stato delle prove
Finora KISS su TCP è stato provato con TNC simulati. I resoconti dall'uso con Direwolf sono benvenuti, preferibilmente come [segnalazione su GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
