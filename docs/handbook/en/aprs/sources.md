# Map sources

hamterm fetches maps from a server in small tiles and stores them on your computer. Areas you have loaded once are therefore also visible without a network.

Open **[[nav_settings]] › [[set_aprs]] › [[set_map]]**.

![Map sources in the settings](/shots/en/map-sources.png)

## The maps supplied

| Map | Source |
|---|---|
| **Standard** | first a server in HAMNET, then OpenStreetMap on the internet |
| **Topo** | server in HAMNET, with contour lines |
| **Satellit** | server in HAMNET, aerial view |

So **Topo** and **Satellit** need access to HAMNET. You switch between the maps in APRS under **[[aprs_view]] › [[aprs_view_maps]]**.

## Adjusting sources

- hamterm asks the enabled sources of a map one after another until one answers. You change the order with ↑ and ↓.
- **[[mps_check]]** tests whether a source can be reached.
- If you do not want to load anything from the internet, switch that source off. hamterm never asks sources that are switched off.
- **[[mps_add_source]]** and **[[mps_new_map]]** add servers of your own. The address needs the placeholders `{z}`, `{x}` and `{y}`. Observe the provider's terms of use.
- **[[mps_defaults]]** restores the three maps supplied. Your own are lost.

## Use without a network

Look at the area beforehand in every zoom level you need. The tiles then stay stored. If you already have some from aprsmap, copy them into the folder that **[[mps_open]]** shows under **[[mps_storage]]**.

| Setting | Meaning |
|---|---|
| [[mps_limit]] | 1 GB by default. If it gets more, hamterm deletes the oldest tiles. |
| [[mps_refresh]] | Never by default. Set a period if you need up-to-date maps. |
| [[mps_clear]] | deletes stored tiles, of one map or of all |

## Elevation data

If you put SRTM files such as `N47E013.hgt` into the folder under **[[mps_srtm]]**, hamterm shows the elevation at the mouse pointer. The temperature map becomes more accurate too. You have to get the files yourself; hamterm does not download them.

## Common problems

- **The map stays empty:** Check the source with **[[mps_check]]**. Without HAMNET, only **Standard** of the maps supplied works.
- **“[[aprs_offline]]” below the map:** No source answers, or all are switched off. You still see stored areas.
- **“[[aprs_reload_too_big]]”:** Zoom in and try again.
