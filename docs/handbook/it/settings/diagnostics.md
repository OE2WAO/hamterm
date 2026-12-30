# Diagnostica

Se qualcosa non funziona, prova prima con le sezioni «Problemi frequenti» di questo manuale e con la [ricerca guasti delle porte](../ports/troubleshooting). Se non basta, qui raccogli i dati per una segnalazione.

![Diagnostica](/shots/it/diagnostics.png)

## Segnalare un errore {#report}

1. Apri **[[nav_settings]] › [[set_program]] › [[set_diagnostics]]**.
2. Imposta **[[dg_level]]** su **[[dg_level_debug]]**.
3. Rifai quello che non funziona.
4. Fai clic su **[[dg_package_btn]]** e salva il file.
5. Riporta il livello su **[[dg_level_info]]**.
6. Apri **[[set_about]]** e, accanto a «[[ab_issues]]», fai clic su **[[ab_issues_val]]**. Ti serve un account GitHub.

Descrivi che cosa hai fatto, che cosa ti aspettavi e che cosa è successo invece. Anche la versione è indicata in **[[set_about]]**.

## Che cosa contiene il pacchetto di diagnostica?

Registri, rapporti di arresto anomalo, le tue impostazioni e i dati del sistema operativo. hamterm sostituisce il tuo nome utente sul computer.

Password, contatti, registro delle connessioni, posta e backup non sono compresi.

::: warning Dai un'occhiata prima di pubblicare
Impostazioni e registri contengono per esempio il tuo nominativo, la tua posizione e gli indirizzi delle tue porte. Una segnalazione su GitHub può essere letta da chiunque, compresi i file allegati. Apri il file ZIP e controlla se vuoi mostrare tutto.
:::

## Registrazione

Una registrazione salva tutto il traffico radio. Aiuta quando la connessione con una certa stazione non funziona.

1. Fai clic su **[[dg_capture_start]]**.
2. Ripeti la connessione.
3. Fai clic su **[[dg_capture_stop]]**.

È la stessa registrazione del pulsante **[[mon_capture]]** nel [monitor](../monitor/). Con **[[dg_include_captures]]** entra nel pacchetto di diagnostica.

**Attivalo solo se la registrazione serve.** Contiene anche messaggi di altre stazioni e password trasmesse in chiaro. Non allegarla a una segnalazione pubblica.
