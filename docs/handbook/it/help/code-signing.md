# Firma del codice e privacy

Questa pagina spiega come riconoscere un file di hamterm per Windows autentico e quali connessioni stabilisce hamterm.

## Firma

Il programma di installazione per Windows **non è firmato**. Per questo Windows non mostra alcun autore e all'avvio può avvisarti. Che cosa fare è spiegato in [Installazione](../start/installation#windows).

## Verificare un download {#verify}

Scarica hamterm solo dalla [pagina delle versioni su GitHub](https://github.com/OE2WAO/hamterm/releases). Alla voce «Assets», ogni file ha una somma di controllo che inizia con `sha256:`.

Apri PowerShell nella cartella dei download e scrivi quanto segue, con il nome del tuo file:

```powershell
Get-FileHash .\hamterm_x64-setup.exe
```

Se il valore mostrato coincide con quello su GitHub, il file è intatto. Maiuscole e minuscole non contano.

[OE2WAO](https://github.com/OE2WAO) crea il programma di installazione per Windows dal [codice sorgente pubblico](https://github.com/OE2WAO/hamterm), GitHub crea i pacchetti per Linux. I contributi di altri vengono controllati prima di essere accettati.

## Privacy {#privacy}

hamterm non ha account utente, pubblicità né statistiche d'uso. Non comunica nulla su come lo usi.

I dati lasciano il tuo computer solo attraverso funzioni che configuri, attivi o apri tu:

| Funzione | Va a | Che cosa viene trasmesso |
|---|---|---|
| Porte, connessioni, beacon | la tua radio o la stazione remota che hai inserito | nominativo e contenuto; **le trasmissioni radio possono essere ricevute da chiunque** |
| APRS via internet o HAMNET, disattivato in partenza | i server APRS-IS dell'elenco | nominativo, messaggi e, se il beacon è attivo, la tua posizione; **questi dati sono pubblici** e compaiono anche su siti web |
| Apertura della mappa | i server delle [fonti delle mappe](../aprs/sources) | la porzione di mappa visualizzata |
| Posta | la BBS o il servizio di posta che hai configurato | accesso e la tua posta |
| Controllo degli aggiornamenti, solo con il tuo consenso | GitHub | nessun nominativo né altri dati |
| Apertura di link e di questo aiuto | il sito in questione, nel tuo browser | quello che invia il browser |

Ogni server a cui ti colleghi via internet vede anche il tuo indirizzo IP. Per GitHub vale la sua [informativa sulla privacy](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

Per la sua finestra hamterm usa il componente WebView2 di Microsoft. Se manca, il programma di installazione lo scarica da Microsoft.

Impostazioni, contatti, registro e posta restano sul tuo computer. Le password sono nel portachiavi del sistema operativo.

## Rimuovere hamterm

Come disinstallare hamterm e cancellarne i dati è spiegato in [Installazione](../start/installation#uninstall).

## Segnalare un problema

Se pensi che un file non provenga da questo progetto o si comporti in modo sospetto, [segnalalo in via riservata](https://github.com/OE2WAO/hamterm/security).
