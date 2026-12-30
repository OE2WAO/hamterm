# Prima connessione

Hai inserito il [nominativo](./callsign) e creato una [porta](../ports/)? Allora puoi cominciare. La cosa più semplice è iniziare con una BBS o un nodo vicino a te, perché lì qualcosa risponde sempre.

## Collegarsi

1. Controlla nella barra del titolo che la tua porta abbia un punto verde. Con AXUDP il punto resta vuoto finché non arriva qualcosa per la prima volta.
2. Apri **[[nav_terminal]]** a sinistra e premi `Ctrl` + `N`. Si apre la finestra **[[nc_title]]**.
3. In **[[nc_target]]** inserisci il nominativo con il suo SSID, per esempio `OE0XBB-8`.
4. Scegli la **[[nc_port]]**.
5. Fai clic su **[[connect]]**.

![Finestra per una nuova connessione](/shots/it/new-connection.png)

Si apre una scheda. Se la stazione remota risponde, compare il suo saluto.

**Attraverso un nodo o un digipeater:** inserisci il percorso in **[[nc_via]]**, separando più voci con la virgola:

| Voce | Significato |
|---|---|
| `OE0BBB` | Nodo: hamterm si collega lì e da lì prosegue verso la destinazione |
| `V OE0BBB` | Digipeater: `V` e uno spazio prima del nominativo |
| `OE0BBB, !BBS` | invia il comando `BBS` all'ultimo nodo |

## Scrivere

- Scrivi nel campo di immissione in basso e invia con `Invio`.
- `Maiusc` + `Invio` inizia una nuova riga senza inviare.
- In una BBS o in un nodo, di solito il comando `H` o `?` ti dà un aiuto.

## Disconnettersi

Esci da una BBS con il suo comando, spesso `B` o `Q`. Oppure premi `Ctrl` + `D`.

## Se nessuno risponde

Controlla nell'ordine:

1. **Nominativo e SSID:** molte BBS usano un SSID come `-8`.
2. **Monitor:** vedi i tuoi pacchetti? E qualche risposta?
3. **Porta:** la [ricerca guasti](../ports/troubleshooting) ti guida in base al sintomo.
