# Serial KISS (USB, Bluetooth)

With **[[po_kind_kiss_serial]]**, hamterm talks to a TNC on a serial port. This can be a separate device or a TNC inside the radio, connected by USB or Bluetooth. The TNC must support **KISS**, which most do.

There is a [separate guide](./kenwood) for Kenwood radios.

## Finding the serial port

::: code-group

```text [Windows]
1. Plug in and switch on the device, install the manufacturer's driver.
2. Open Device Manager, section "Ports (COM & LPT)".
3. The entry that appears when you plug in the device is the right one,
   for example COM5.
```

```text [Linux, Raspberry Pi]
1. Plug in and switch on the device.
2. Enter in a terminal:  ls /dev/ttyACM* /dev/ttyUSB*
3. The entry that appears when you plug in the device is the right one,
   for example /dev/ttyACM0.
```

```text [Bluetooth]
1. Pair the device with the computer.
2. Windows creates a COM port for the "Serial Port" service.
   If there are two entries, it is usually the outgoing one.
3. On Linux the port is called, for example, /dev/rfcomm0.
```

:::

::: warning Linux: permission needed
[[po_hint_linux]]
:::

## Creating the port

![Form for serial KISS](/shots/en/form-kiss-serial.png)

1. Choose **[[po_kind]]**: **[[po_kind_kiss_serial]]** and enter a name.
2. Choose your device under **[[po_device_list]]**. Devices you plug in appear by themselves after a few seconds. If yours is missing, replug it or click **[[po_rescan]]**.
3. Set **[[po_baud]]** to the value configured on the TNC.
4. Choose the **[[po_init]]**, see below.
5. Set **[[po_radio_baud]]** to the speed used on the air.
6. Click **[[po_add]]**.

If the list says "[[po_device_none]]", enter the name yourself in **[[po_device]]**.

## Which start-up sequence?

Many TNCs start in a command mode and must first be switched to KISS mode. The **[[po_init]]** takes care of that.

| Choice | When? |
|---|---|
| **[[po_init_none]]** | The TNC always starts in KISS mode. This is the case with pure KISS TNCs such as the NinoTNC or Mobilinkd. hamterm then sends no commands. |
| **[[po_init_kenwood_tn]]** | These radios, see [Kenwood](./kenwood). |
| **[[po_init_kenwood]]** | These radios, see [Kenwood](./kenwood). |
| **[[po_init_the_firmware]]** | TNC2 with this firmware, see [below](#tf). |
| **[[po_init_custom]]** | Any other TNC with a command mode. |

### TNC2 with TheFirmware {#tf}

Older TNC2 units often run **TheFirmware** by NORD><LINK. The profile **[[po_init_the_firmware]]** switches them to KISS mode with the command `ESC @K` when the port opens. hamterm then handles AX.25 itself, you do not need host mode.

1. Set **[[po_baud]]** to the value of the DIP switches on the TNC, often 9600. The TNC must use 8 data bits without parity.
2. Under **[[po_init]]** choose **[[po_init_the_firmware]]**.
3. If you also use the TNC with other programs, switch on **[[po_exit_kiss]]**.

If the port turns green but nothing arrives, the TNC has probably not switched over. Turn it off and on again, then do the same with the port in hamterm. You can see its reply to the command in the **[[nav_monitor]]** with **[[mon_debug]]**. Some versions do not contain KISS, in which case only a different EPROM helps.

::: info
[[po_init_tf_hint]]
:::

### Custom commands

Enter in **[[po_init_lines]]** whatever your TNC needs to switch on KISS. [[po_init_lines_hint]] hamterm pauses briefly between the lines. For many TNCs with TNC2 commands it is:

```
KISS ON
RESTART
```

Check the manual of your TNC. On some devices the command has a different name.

**[[po_exit_kiss]]**: [[po_exit_kiss_d]] Switch this on if you also use the TNC with other programs.

## The fields {#fields}

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_device]] | Name of the serial port | empty | e.g. `COM5`, `/dev/ttyACM0` |
| [[po_baud]] | Speed between computer and TNC, **not** on the air | 9600 | 1200 to 115200 |
| [[po_channel]] | Radio channel of the TNC, only relevant for TNCs with several channels | 0 | 0 to 15 |
| [[po_init]] | How the TNC gets into KISS mode | [[po_init_none]] | see above |
| [[po_radio_baud]] | [[po_radio_baud_hint]] | 1200 | 1200, 9600 |
| [[po_tnc_device]] | [[po_tnc_device_d]] | on | see [Parameters](./parameters) |

::: tip Two different speeds
**[[po_baud]]** applies to the cable, **[[po_radio_baud]]** to the air. They have nothing to do with each other. With USB devices, the first often has no effect at all.
:::

## If the device disappears

If you unplug the cable or switch off the device, the port shows "[[port_reconnecting]]". hamterm tries to open it again every 5 seconds.

## Common problems

- **Device is in use:** only one program can use a serial port. Close other terminal or programming software.
- **The port is green, but nothing is received:** usually the TNC is not in KISS mode. Check **[[po_init]]** and **[[po_baud]]**.
- **Other programs no longer understand the TNC:** it is still in KISS mode. Switch it off and on again. With the start-up sequence **[[po_init_custom]]** you can enable **[[po_exit_kiss]]** to avoid this.

::: info Test status
With TNCs other than the [Kenwood radios](./kenwood), serial KISS has only been tested with simulated devices so far, and Bluetooth not at all. Reports are welcome, preferably as an [issue on GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
