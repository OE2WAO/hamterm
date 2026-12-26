# Incoming connections

Other stations can call you as long as hamterm is running and a port is ready. A new tab opens for the call. If the same station was connected before, it continues in its old tab.

## Who may call you?

Open **[[nav_settings]] › [[set_station]] › [[set_incoming]]**.

![Rules for incoming connections](/shots/en/incoming.png)

| [[in_accept]] | Effect | Display in the title bar |
|---|---|---|
| [[in_all]] (default) | [[in_all_sub]] | green: [[avail_online]] |
| [[in_known]] | [[in_known_sub]] | yellow: [[avail_private]] |
| [[in_none]] | [[in_none_sub]] | red: [[avail_dnd]] |

The title bar is quicker: click **[[avail_online]]** at the top right and choose your availability.

**[[in_focus]]** switches to the new tab as soon as a call arrives. This is off by default so that you are not interrupted while writing.

## Under which callsign can you be reached? {#reachable}

hamterm only answers to callsigns and SSIDs you have ticked for the port in question under **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. If someone calls a different SSID, hamterm stays silent. That way it does not disturb any other program running under your callsign.

## What the caller sees

1. An identification line such as `[hamterm-0.9.8-H]`. This is how hamterm stations recognise each other. It cannot be switched off.
2. Your greeting. There are two texts, one for known and one for unknown stations, see [Texts and remote commands](./texts).

After that you write to each other as on any other connection.

## Common problems

- **Nobody gets through:** is your availability set to **[[avail_dnd]]**? Is the SSID being called ticked for this port?
- **Unknown stations are rejected:** with **[[in_known]]** the station must be in your contacts. An entry without an SSID applies to all of its SSIDs.
- **Nothing arrives over HAMNET:** the caller must have entered your address, see [AXUDP](../ports/axudp).
- **With ARDOP or VARA:** you have to [enable](../ports/external-modem#incoming) calls separately at the port.

You find rejected calls in the logbook.
