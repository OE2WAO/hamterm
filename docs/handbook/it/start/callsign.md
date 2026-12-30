# Configurare il nominativo

Al primo avvio hamterm apre da solo la pagina del nominativo. In seguito la trovi in **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**.

![Configurazione del nominativo](/shots/it/callsign.png)

## Inserire il nominativo

1. Inserisci il tuo nominativo in **[[st_call]]**, **senza** SSID, per esempio `OE0AAA`.
2. Se vuoi, compila anche **[[st_name]]** e **[[st_loc]]**. Dal locatore hamterm calcola distanza e direzione delle altre stazioni.
3. Fai clic su **[[st_save]]**.

Gli altri campi possono restare vuoti: li compili quando vuoi.

## SSID e porte

L'**SSID** è il numero dopo il nominativo, per esempio `OE0AAA-1`. Serve a distinguere più stazioni o connessioni con lo stesso nominativo. Sono ammessi i valori da 0 a 15.

In **[[st_profiles]]** stabilisci:

- **[[st_ssids]]**: quali numeri può usare hamterm. Spuntane uno o più.
- **[[st_ports]]**: su quali porte funziona questo nominativo. Al primo avvio l'elenco è ancora vuoto, ed è normale.

Quasi sempre basta una sola configurazione. Averne più di una è utile, per esempio, se su HAMNET vuoi un SSID diverso da quello in VHF.

## Più nominativi

Con **[[st_add_call]]** aggiungi altri nominativi, per esempio quello di un radioclub. La configurazione contrassegnata con ★ è quella preselezionata quando ti colleghi. La cambi con **[[st_make_default]]**.

Prosegui con [Porte e connessione](../ports/): lì configuri la via verso le altre stazioni.
