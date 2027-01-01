# [[set_ports]]

A **port** is a path on which hamterm sends and receives: a link on HAMNET, a TNC, a radio with a built-in TNC, or a sound card connected to a radio. Without a port, hamterm cannot make a packet connection. You can create several ports and use them at the same time.

You find this page under **[[nav_settings]] › [[set_station]] › [[set_ports]]**.

![Ports in the settings](/shots/en/ports-overview.png)

## Which port do I need?

| What do you have? | [[po_kind]] | Guide |
|---|---|---|
| Access to HAMNET and a remote station with AXUDP | [[po_kind_axudp]] | [AXUDP](./axudp) |
| Direwolf or another program offering KISS over the network | [[po_kind_kiss_tcp]] | [KISS over TCP](./kiss-tcp) |
| Kenwood TH-D72, TM-D710, TH-D74, TH-D75 or TS-2000 | [[po_kind_kiss_serial]] | [Kenwood](./kenwood) |
| Another TNC on USB or Bluetooth | [[po_kind_kiss_serial]] | [Serial KISS](./kiss-serial) |
| Radio with USB audio or a USB sound card, no TNC | [[po_kind_soundcard]] | [Sound card](./soundcard) |
| A working sound card port that should handle a second mode | [[po_kind_soundcard_modem]] | [Modes and additional modems](./modems) |
| ARDOP or VARA on the computer | [[po_kind_ext_modem]] | [External modem](./external-modem) |

Not sure? With a radio and a USB cable, **sound card** is usually right. With a Kenwood that has a built-in TNC, use **serial KISS**.

## Creating a port

1. Open **[[set_ports]]** and go to the section **[[po_add_title]]**.
2. Choose the connection under **[[po_kind]]**.
3. Enter a short name under **[[po_name]]**, for example "HAMNET" or "70 cm". It will appear in the title bar and in the monitor.
4. Fill in the fields for the connection. The guide for them is on the page listed in the table above.
5. Leave everything else at its default and click **[[po_add]]**.
6. Check in the port list that your callsign is ticked under **[[po_calls]]**.

::: warning No callsign, no operation
If the port shows "[[port_no_call]]", you cannot use it for connecting. Tick the box under **[[po_calls]]**. You find the same assignment under **[[set_nav_callsign]]**, see [Set up your callsign](../start/callsign).
:::

## What the port status means

Every port appears in the title bar with a coloured dot, and in the port list with its status.

| Display | Meaning | What to do? |
|---|---|---|
| **[[port_up]]** (green) | The port is open. | Nothing. |
| **[[port_up_quiet]]** (hollow green dot) | AXUDP only: nothing has ever arrived from the other station, or nothing in the last 10 minutes. | Normal for a new port. Otherwise see [troubleshooting](./troubleshooting#nothing-received). |
| **[[port_reconnecting]]** (yellow) | The device or program cannot be reached at the moment. | hamterm keeps trying by itself. |
| **[[port_busy]]** (red) | Another program is using the UDP port. | Close the other program, then **[[port_retry]]**. |
| **[[port_error]]** (red) | The port cannot be opened. | Point at the dot with the mouse to see the reason. |
| **[[port_off]]** (grey) | The port is switched off. | Switch it on if you need it. |

With a sound card, the dot turns red while hamterm is transmitting.

## The port menu

Clicking a port in the title bar opens a menu with its address, callsigns and the most important commands. To see the exact status, point at the port with the mouse.


- **[[port_reconnect]]** opens the port again, for example after you have replugged a cable.
- **[[port_disable]]** and **[[port_enable]]** toggle the port. This is the same switch as **[[po_active]]** in the port list.
- **[[port_settings]]** takes you to this settings page.

![Port menu in the title bar](/shots/en/port-menu.png)

## Changing, switching off and deleting a port

- **[[po_edit]]** loads the port into the form, and the heading changes to **[[po_edit_title]]**. Changes only take effect after **[[po_save]]**.
- **[[po_active]]**: [[po_active_title]] The settings are kept.
- **[[po_delete]]** asks **[[po_delete_confirm]]** and removes the port on the second click.

Changes to the device, PTT, address or modem restart the port and end open connections. Everything else applies [while the port is running](./parameters#live). When you save or delete, hamterm usually warns you first:

> [[po_warn_one]]

With several connections it says "[[po_warn_many]]", with the number in place of {n}. If several modems run on one sound card, the restart affects all of them: "[[po_warn_channel_one]]" or "[[po_warn_channel_many]]". **[[po_warn_confirm]]** carries out the change and ends the connections.

::: warning No warning when switching off
**[[po_active]]**, **[[port_disable]]** and **[[port_reconnect]]** end open connections immediately. Only for a sound card with several modems does hamterm ask here as well.
:::

## Several ports at the same time

You can, for example, run HAMNET, a TNC and a sound card side by side. Two active ports must not share anything, though: not the same local UDP port, serial port, audio device or PTT. If you need two setups for the same device, create two ports and only switch on one at a time.

If two ports hear the same frequency, only one of them answers: the port that carries the connection, or for an incoming call the first one. MONITOR still shows every frame on both ports.

## Next

- [Parameters](./parameters): TX delay, packet length and character set
- [Troubleshooting](./troubleshooting): sorted by symptom, with all error messages
