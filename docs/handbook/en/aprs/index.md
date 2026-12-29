# APRS: overview

With APRS, stations share their position, weather data and short messages. hamterm shows them on a map, sends your own position if you like, and exchanges messages.

![APRS with map, station list and beacon bar](/shots/en/aprs.png)

| Area | What it is for |
|---|---|
| **Map** | stations with symbol, callsign and track, see [Using the map](./map) |
| **Top right** | details of the selected station |
| **[[aprs_tab_stations]]** | list of all stations heard |
| **[[aprs_tab_messages]]** | your conversations, see [Messages](./messages) |
| **[[aprs_tab_bulletins]]** | announcements and warnings to everyone, see [Bulletins](./messages#bulletins) |
| **Bar at the bottom** | state of your own beacon and of the network connection |

## Two ways: radio and NET

- **Radio:** You hear and transmit yourself, in Europe mostly on 144.800 MHz. For this you need a [port](../ports/) with a radio.
- **NET:** hamterm connects to an APRS server in HAMNET or on the internet and gets the stations around you from there. No radio is needed for this.

You can use both at the same time. How to switch them on is described under [Setting up APRS](./setup).

## The station list

- A click on a column heading sorts by callsign, distance or time.
- **[[aprs_way_all]]**, **[[aprs_way_rf]]** and **[[aprs_way_net]]** filter by way. A station counts as heard over radio for 30 minutes, after that as NET if it also comes from there.
- A double click shows the station on the map.
- Distance and direction appear only once you have entered your own position.

Below the callsign you see how the station reached you:

| Display | Meaning |
|---|---|
| [[aprs_via_direct]] | You hear it yourself. |
| via and a callsign | A digipeater repeated it. |
| [[aprs_via_net]] | It came from the server. |

Stations disappear after 24 hours without a sign of life. You can change this under **[[nav_settings]] › [[set_aprs]] › [[set_nav_general]]** in **[[aps_keep_label]]**.

## Next

- [Setting up APRS](./setup): position, beacon, ports, NET
- [Using the map](./map): tracks, weather, keyboard shortcuts
- [Messages](./messages)
- [Placing objects](./objects): assembly point, hazard, repeater
- [Map sources](./sources): other maps, use without internet
