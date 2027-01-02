# Setting up APRS

Open **[[nav_settings]] › [[set_aprs]]**. Callsign, position and beacon are under **[[set_nav_general]]**, ports and NET under **[[set_aprs_conn]]**.

![Settings for APRS](/shots/en/aprs-setup.png)

::: warning The beacon transmits by itself
As soon as APRS is switched on and callsign, position and a port for sending are entered, hamterm regularly sends your position. This also happens after every program start. If you only want to receive, leave the boxes under **[[aps_col_tx]]** unticked.

With NET, your position can also be seen worldwide on the internet and is stored there.
:::

## Receiving only

1. Switch on **[[aps_switch]]**.
2. Under **[[set_aprs_conn]] › [[aps_ports]]**, tick **[[aps_col_rx]]** for your port.
3. Set the radio to the APRS frequency, in Europe mostly 144.800 MHz FM.

Stations appear on the map one after another. Without a radio, use [NET](#net) instead.

## Your own station {#station}

| Field | Meaning |
|---|---|
| [[aps_call]], [[aps_ssid]] | You transmit under this callsign. In APRS the SSID hints at the kind of station, see below. |
| [[aps_position]] | your position in decimal degrees, degrees and minutes, or as a locator. **[[aps_pick]]** takes over a click on the map. |
| [[aps_comment]] | short text, 43 characters at most, without umlauts or accents. Placeholders such as `%myname%` are possible. |
| [[aps_symbol]] | picture on the map. **[[aps_sym_all]]** shows the full choice. The code `\!` is the [emergency symbol](./map#emergency) and raises an alarm at other stations. hamterm warns you about it. |
| [[aps_passcode]] | only for [NET](#net) |

Common SSIDs are: none for the station at home, `-7` for the handheld, `-9` for the car. Two devices must not use the same one, otherwise your track jumps back and forth.

With a locator you give your position only roughly. That is handy if your exact address is nobody's business.

## Beacon {#beacon}

1. Choose the **[[aps_interval]]**. For a fixed station, 30 minutes or more are enough.
2. Choose the **[[aps_path]]**, see the table.
3. Under **[[set_aprs_conn]] › [[aps_ports]]**, tick **[[aps_col_tx]]** for your port.
4. Check the **[[aps_preview]]**: this is exactly what is sent.

| [[aps_path]] | When |
|---|---|
| [[aps_path_none]] | Default. Enough if a digipeater or gateway hears you directly and does not have to pass you on. |
| `WIDE2-1` | One digipeater repeats you. |
| `WIDE1-1,WIDE2-1` | Two digipeaters, for weak stations on the move. |

Every hop occupies the channel once more for everyone. That is why hamterm allows two at most.

The first beacon comes 10 to 60 seconds after the start. The bar below the map shows when the next one follows:

- **[[aprs_bc_now]]** sends at once, at most every 30 seconds.
- **[[aprs_bc_pause]]** holds the beacon until you resume it or restart hamterm.

If a digipeater has repeated your beacon, your own station shows this: good proof that you are being heard.

## NET {#net}

![NET and ports for APRS](/shots/en/aprs-connectivity.png)

1. Enter your position so that hamterm knows your surroundings.
2. Under **[[set_aprs_conn]]**, switch on **[[aps_net_switch]]**. APRS itself must be switched on too.
3. That is enough for listening. If you also want to send, enter the **[[aps_passcode]]** under **[[set_nav_general]]**.

The **passcode** is a number that belongs to your callsign without SSID. hamterm checks it but does not generate it. As a radio amateur you get it from APRS operators or from the operator of your server.

| Setting | Meaning |
|---|---|
| [[aps_net_servers]] | hamterm uses the topmost one it can reach. One server in HAMNET and one on the internet are preset. |
| [[aps_net_radius]] | stations within this distance of your position, 150 km by default. |
| [[aps_net_filter]] | for advanced users: further filters in the notation of the APRS servers. |
| [[aps_net_beacon]] | If this is on, every beacon also goes to the server. If it is off, hamterm still sends one when logging in. |

If it says “receive only (passcode)” below the switch, the passcode is missing or the server did not accept it.

## Ignoring senders {#ignore}

If a station bothers you, enter its callsign under **[[nav_settings]] › [[set_aprs]] › [[set_aprs_filter]]**. hamterm then shows nothing more from it: no station, no objects, messages, bulletins or emergency reports. It also does not answer its queries or acknowledge its messages.

![List of ignored senders](/shots/en/aprs-filter.png)

| Entry | Applies to |
|---|---|
| `OE0AAA` | the callsign with every SSID |
| `OE0AAA-7` | only this SSID |
| `OE0AAA-0` | only the callsign without SSID |

The entry takes effect at once. If you remove it, earlier messages and the stations heard before are back. Whatever the station sent in the meantime is missing.

The sender is ignored, not the path: you still see packets from other stations that pass through this callsign. The monitor also keeps showing everything received by radio.

::: warning Real emergency calls stay silent too
If an ignored station reports an emergency, hamterm does not warn you, and nothing appears in the log. Ignore only what really bothers you, and look through the list now and then.
:::

## Common problems

| Display | Remedy |
|---|---|
| [[aprs_bc_off]] | Switch on **[[aps_switch]]**. |
| Beacon waiting for … | The bar names what is missing: callsign, position or a port for sending. |
| [[aprs_bc_what_port_not_assigned]] | Assign the port to your callsign under **[[set_station]] › [[set_nav_callsign]]**. |
| [[aps_net_miss_position_or_filter]] missing | Enter your position, otherwise the server does not know which stations to send. |

- **No stations over radio:** Do you see packets in the monitor? If not, the cause is the radio or the [port](../ports/troubleshooting).
- **Ports with ARDOP, VARA or additional modems** cannot be used for APRS.
- **A Kenwood with built-in APRS** must run in KISS mode, see [Kenwood](../ports/kenwood).
