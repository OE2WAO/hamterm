# Using the map

## With the mouse

| Action | Effect |
|---|---|
| Drag | move the map |
| Mouse wheel | zoom |
| Click a symbol | select the station. If several are at the same place, another click selects the next one. |
| Click a callsign | shows with lines who heard the station; for balloons and other moving objects, who reports them |
| Click a track | zooms to this track |
| Click a point of the selected track | marks it and shows its packet on the right |
| Click an empty spot | clears the selection |
| Right-click | back to the previous view |
| Drag with the right button | zoom to this area |

Below the map you see the coordinates, the locator and the distance from the selected place to the mouse pointer.

## The bar above the map

- **[[aprs_view]]** opens a menu:
  - **[[aprs_view_maps]]** changes the map, **[[aprs_view_bright]]** sets the brightness.
  - **[[aprs_reload]]** fetches the visible area from the map source again.
  - **[[aprs_tracks]]** and **[[aprs_names]]** show and hide tracks and callsigns. A track starts with the first report you received. Over NET, these are only reports from within the radius you set.
- **[[aprs_me]]** jumps to your position.
- The search field finds stations in the list.

## How long do stations stay visible?

Under **[[aprs_view]] › [[aprs_view_bright]]** you set:

- **[[aprs_look_full]]**: how long a station stays fully visible after it was last received, 6 hours by default.
- **[[aprs_look_fade]]**: during this time it then fades and disappears from the map, 30 minutes by default.

It stays in the list for longer. The other sliders make text, symbols, tracks and map brighter or darker, and **[[aprs_look_reset]]** resets everything.

## Track filter

The **F** button below the map hides implausible points, such as jumps over many kilometres or beacons repeated late. It is on by default. If part of a track is missing, switch it off.

## Altitude and readings over time {#track}

If you select a station or an object whose values change, hamterm shows charts of the last 24 hours at the bottom left:

- **[[aprs_tr_alt]]**, **[[aprs_tr_speed]]** and **[[aprs_tr_climb]]**, for example for balloons, radiosondes and vehicles. If the station does not report a climb rate, hamterm works it out from the altitude.
- **[[aprs_tr_temp]]**, **[[aprs_tr_press]]**, **[[aprs_tr_hum]]** and **[[aprs_tr_volt]]**, if the beacon contains them.
- Numbered channels for trackers that send their telemetry in short form. The beacon does not say what a channel means, so the raw value is shown.

If you move the mouse over a chart, all of them show the values at that time, and a red dot marks the place on the map. Click × to close the charts.

![History of a radiosonde](/shots/en/aprs-track.png)

## Weather

- If you select a weather station, hamterm shows the last 24 hours.
- The `w` key shows weather stations only. Pressing it again colours the map by temperature, and a third time ends the view.

![Temperature map](/shots/en/aprs-weather.png)

hamterm leaves out obviously wrong readings. Next to the callsign they are shown on a grey background.

## Emergency {#emergency}

When a station reports an emergency, hamterm opens the map by itself, shows the station and puts a message above it. A sound repeats until you react.

![Emergency message above the map](/shots/en/aprs-emergency.png)

::: warning hamterm does not alert anyone
Only you see the message. If help is needed, call the emergency services, 112 in Europe. **[[aprs_emg_copy]]** copies the position for you. In decimal degrees you can paste it straight into a map service.
:::

| Button | Effect |
|---|---|
| **[[aprs_emg_ack]]** | stops the sound. A narrow line and the frame around the station stay until you choose **[[close]]** or the station ends the emergency. |
| **[[aprs_emg_msg]]** | opens the conversation with the station |
| **[[aprs_emg_sound_off]]** | only stops the sound, until the next new emergency |

An emergency is the Mic-E status “Emergency”, the symbol `\!`, or the keywords `!EMERGENCY!` and `!EM!` in the comment, in the status or in a personal message to you. Groups practise with `!TESTALARM!`: hamterm then shows **[[aprs_emg_test]]** in orange.

By radio every beacon counts, via NET only those within the set [radius](./setup#net). A message to you always counts. If the station changes its text, hamterm alerts you again, but not for the same text. Changed digits alone do not count as new text. Every new report is also in the [log](../contacts/log). If you want only the entry and no warning, switch off **[[aps_emergency]]** under **[[nav_settings]] › [[set_aprs]] › [[set_nav_general]]**. [Ignored senders](./setup#ignore) cause neither a warning nor an entry.

## Keyboard shortcuts {#keys}

They work only in the APRS area while you are not typing in a field. Upper and lower case make a difference. `?` shows the list in the program.

| Key | Effect |
|---|---|
| `w` | [[aprs_key_w]] |
| `Esc` | [[aprs_key_esc]] |
| `0` | [[aprs_key_0]] |
| `.` | [[aprs_key_dot]] |
| `<` `>` | [[aprs_key_step]] |
| `b` | [[aprs_key_b]] |
| `Tab` | [[aprs_key_tab]] |
| `c` | [[aprs_key_c]] |
| `+` `-` | [[aprs_key_zoom]] |
| `(` `)` | [[aprs_key_bright]] |
| `7` `8` `9` / `6` | [[aprs_key_maps]] |
| `f` | [[aprs_key_tf]] |
| `l` | [[aprs_key_l]] |
| `T` | [[aprs_key_t]] |
| `~` | [[aprs_key_tilde]] |
| `F` | [[aprs_key_f]] |
| `M` | [[aprs_key_m]] |

## From the monitor to the map

In the monitor, packets with a position carry a map symbol. A click on it shows the point on the map.

## Units

You set kilometres or miles, degrees Celsius or Fahrenheit and the format of the coordinates under **[[nav_settings]] › [[set_program]] › [[set_language]]**.
