# Fonti delle mappe

hamterm recupera le mappe da un server a piccoli riquadri e le conserva sul tuo computer. Le zone caricate una volta sono quindi visibili anche senza rete.

Apri **[[nav_settings]] › [[set_aprs]] › [[set_map]]**.

![Fonti delle mappe nelle impostazioni](/shots/it/map-sources.png)

## Le mappe incluse

| Mappa | Fonte |
|---|---|
| **Standard** | prima un server su HAMNET, poi OpenStreetMap su internet |
| **Topo** | server su HAMNET, con curve di livello |
| **Satellit** | server su HAMNET, vista aerea |

**Topo** e **Satellit** richiedono quindi l'accesso a HAMNET. Le mappe si cambiano in APRS con **[[aprs_view]] › [[aprs_view_maps]]**.

## Adattare le fonti

- hamterm interroga una dopo l'altra le fonti attive di una mappa, finché una risponde. L'ordine si cambia con ↑ e ↓.
- **[[mps_check]]** verifica se una fonte è raggiungibile.
- Se non vuoi caricare nulla da internet, disattiva quella fonte. hamterm non interroga mai le fonti disattivate.
- **[[mps_add_source]]** e **[[mps_new_map]]** aggiungono server tuoi. L'indirizzo ha bisogno dei segnaposto `{z}`, `{x}` e `{y}`. Rispetta le condizioni d'uso del fornitore.
- **[[mps_defaults]]** ripristina le tre mappe incluse. Le tue vanno perse.

## Usarle senza rete

Guarda prima la zona a tutti i livelli di zoom che ti servono. I riquadri restano poi salvati. Se ne hai già di aprsmap, copiali nella cartella che **[[mps_open]]** mostra in **[[mps_storage]]**.

| Impostazione | Significato |
|---|---|
| [[mps_limit]] | 1 GB in partenza. Se diventano di più, hamterm elimina i riquadri più vecchi. |
| [[mps_refresh]] | Mai, in partenza. Imposta un periodo se ti servono mappe aggiornate. |
| [[mps_clear]] | elimina i riquadri salvati, di una mappa o di tutte |

## Dati di altitudine

Se metti nella cartella in **[[mps_srtm]]** file SRTM come `N47E013.hgt`, hamterm mostra l'altitudine sotto il puntatore del mouse. Anche la mappa delle temperature diventa più precisa. I file devi procurarteli tu, hamterm non li scarica.

## Problemi frequenti

- **La mappa resta vuota:** controlla la fonte con **[[mps_check]]**. Senza HAMNET, delle mappe incluse funziona solo **Standard**.
- **«[[aprs_offline]]» sotto la mappa:** nessuna fonte risponde, oppure sono tutte disattivate. Le zone salvate le vedi comunque.
- **«[[aprs_reload_too_big]]»:** ingrandisci e riprova.
