# Monitor: panoramica

Il **[[nav_monitor]]** mostra ogni pacchetto che hamterm sente o invia, anche quelli di altre stazioni. Così vedi che cosa succede sulla frequenza e perché una connessione non funziona.

![Monitor con pacchetti di più stazioni](/shots/it/monitor.png)

Si trova in due posti: come vista a sé nella barra a sinistra e, in piccolo, sotto il terminal. Lì ne cambi l'altezza trascinando il bordo superiore. La freccia a destra lo apre e lo chiude.

## Leggere una riga

| Parte | Significato |
|---|---|
| ora e porta | quando e attraverso che cosa |
| ▶ o ◀ | inviato da te o ricevuto |
| `OE0BBB>OE0XBB-8` | mittente e destinazione |
| `via OE0XBB-10*` | percorso attraverso un digipeater. L'asterisco significa che ha già ripetuto il pacchetto. |
| sigla | tipo di pacchetto, vedi sotto |
| testo | contenuto |
| a destra | identificativo del protocollo (PID) e lunghezza in byte |

Passa con il mouse sulla sigla: hamterm spiega i numeri che contiene.

### Le sigle più importanti {#frames}

| Sigla | Significato |
|---|---|
| `SABM` | «Vorrei collegarmi.» |
| `UA` | «D'accordo.» Conferma la connessione o la disconnessione. |
| `DM` | «No» o «Non siamo collegati.» |
| `I42` | testo di una connessione: pacchetto numero 4, dall'altra parte è atteso ora il numero 2 |
| `RR3` | «È arrivato tutto fino a prima del numero 3.» |
| `REJ3` | «Ripeti dal numero 3, per favore.» |
| `RNR` | «Ora non posso ricevere, aspetta.» |
| `DISC` | «Mi disconnetto.» |
| `UI` | messaggio senza connessione, per esempio un beacon o APRS |

Un `+` alla fine chiede una risposta, un `-` è la risposta.

## Adattare la visualizzazione

I pulsanti sopra l'elenco mostrano e nascondono le singole parti:

- **[[mon_time]]**, **[[mon_port]]** e **[[mon_details]]** mostrano e nascondono colonne.
- **[[mon_hex]]** mostra anche i primi 64 byte di ogni pacchetto in esadecimale.
- **[[mon_info]]** e **[[mon_ui]]** nascondono solo il testo di questi pacchetti. La riga resta.
- **[[mon_status]]** nasconde del tutto conferme, connessioni e disconnessioni. Comodo se vuoi solo leggere.
- **[[mon_debug]]** mostra che cosa decide hamterm internamente. Aiuta nelle segnalazioni di errori.

Il campo di ricerca mostra solo i pacchetti in cui il nominativo compare come mittente, destinazione o digipeater. Ne basta una parte.

### hamterm o TNC

Il menu a tendina passa da una visualizzazione all'altra. **[[mon_fmt_hamterm]]** ordina tutto in colonne. **[[mon_fmt_tnc]]** ha l'aspetto di un TNC classico:

```
OE0BBB>OE0XBB-8 <I42+>:
Ciao Max
```

### Quante righe?

Il monitor mostra gli ultimi 500 pacchetti. Puoi aumentarli in **[[nav_settings]] › [[set_monitor]]** con **[[mo_lines]]**, fino a 5000. Su un Raspberry Pi sono ragionevoli da 500 a 1000.

## Fermare, copiare, registrare

- **[[mon_pause]]** congela la visualizzazione. Quando riprendi compare tutto quello che è arrivato nel frattempo.
- **[[mon_clear]]** rimuove i pacchetti mostrati.
- **Copiare:** seleziona le righe e premi `Ctrl` + `C`, oppure fai clic con il tasto destro. Il testo viene copiato nel formato scelto.
- **[[mon_capture]]** scrive tutti i pacchetti in un file nella cartella «Documenti», indipendentemente da filtro e pulsanti. Un secondo clic termina la registrazione. Il file si apre per esempio con Wireshark.

::: warning Le registrazioni contengono anche le password
Quello che invii in chiaro finisce nel file, comprese le password e il testo dei messaggi. Consegnalo solo a persone di fiducia.
:::

## Testo compresso

Le stazioni in [modo hamterm](../terminal/hamterm-mode) inviano il testo compresso. Il monitor mostra i caratteri trasmessi e, sotto, il **[[mon_plain]]**. Se cominci ad ascoltare a metà di una connessione, o se la tua porta perde un pacchetto, può volerci un po' prima che diventi leggibile. Se la stazione invia con hamterm 0.10.3 o successivo, di solito lo è al più tardi il primo testo dopo 15 minuti.

## Le tue connessioni

A destra vedi, per ogni tua connessione, quanti pacchetti sono andati avanti e indietro, quanti sono stati ripetuti e quanto impiega una risposta.

## Che cosa mi dice quello che vedo?

| Vedi | Possibile causa |
|---|---|
| assolutamente nulla | Porta non collegata, frequenza sbagliata o volume errato. Vedi [ricerca guasti delle porte](../ports/troubleshooting). |
| solo i tuoi `SABM+`, nessuna risposta | Non ti sentono, oppure nominativo o percorso sono sbagliati. |
| `SABM+`, poi `DM-` | La stazione ti sente ma ora non accetta connessioni. |
| molti pacchetti uguali o `REJ` | collegamento scarso o molto traffico sulla frequenza |
| `RNR` | La stazione remota è occupata. Aspetta. |

## Per proseguire

- [TRACE](./trace): seguire come conversazione una connessione tra altri
- [Inviare un beacon](./beacon)
- [Dal monitor alla mappa APRS](../aprs/map)
