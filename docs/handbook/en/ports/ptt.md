# PTT: switching on the transmitter

With a [sound card port](./soundcard), hamterm has to tell the radio when to transmit. You set this under **[[po_sc_ptt]]**. For an [external modem](./external-modem#ptt), this page only applies if hamterm should switch the transmitter.

::: danger Switch on the transmit timeout
Enable the transmit timeout (TOT) on the radio, for example one minute. It ends the transmission even if the computer, cable or program fails.
:::

## Which type fits?

| Your equipment | Choice |
|---|---|
| Icom with USB or a CI-V cable | [[po_sc_ptt_civ]] |
| USB interface with CM108/CM119 or an AIOC cable | [[po_sc_ptt_cm108]] |
| Interface with a serial port | [[po_sc_ptt_rts]], otherwise [[po_sc_ptt_dtr]] |
| Interface that switches on audio by itself | [[po_sc_ptt_none]] |

Only use VOX if nothing else works. It switches with a delay and can cut off the start of packets.

![Choosing the PTT](/shots/en/form-ptt.png)

## [[po_sc_ptt_rts]] and [[po_sc_ptt_dtr]] {#serial}

The interface switches the transmitter through a line of the serial port.

1. Choose **[[po_sc_ptt_rts]]**. This is the more common line.
2. Under **[[po_sc_ptt_device]]**, choose the serial port of the interface, for example `COM7` or `/dev/ttyUSB0`.
3. Save and test, see below. If the transmitter does not switch, try **[[po_sc_ptt_dtr]]**.

On Linux, your user needs the `dialout` group, see [serial KISS](./kiss-serial).

## [[po_sc_ptt_civ]] {#civ}

hamterm sends the transmit command to the Icom radio.

1. Choose **[[po_sc_ptt_civ]]**.
2. Under **[[po_sc_ptt_device]]**, choose the CI-V port. The IC-705 shows up with **two** serial ports. If the first does not work, use the other.
3. Enter the address of your radio in **[[po_sc_civ_addr]]**. You find it in the CI-V section of the radio's menu. The factory setting of the IC-705 is `A4`.
4. Set **[[po_sc_civ_baud]]** to match the radio.

| Field | Default | Allowed |
|---|---|---|
| [[po_sc_civ_addr]] | A4 | two characters, 0 to 9 and A to F |
| [[po_sc_civ_baud]] | 115200 | 1200 to 115200 |

## [[po_sc_ptt_cm108]] {#cm108}

The chip in the USB sound card switches the transmitter itself. No serial port is needed.

1. Choose **[[po_sc_ptt_cm108]]**.
2. Choose the sound card under **[[po_sc_ptt_hid]]**. If it is missing, click **[[po_rescan]]**.
3. Leave **[[po_sc_gpio]]** at 3 unless the manual of your interface names a different pin. Values from 1 to 8 are possible.

> [[po_sc_cm108_hint]]

- **"[[po_sc_cm108_none]]":** the sound card has a different chip, or the permission is missing on Linux. Replug the USB connector.
- **"[[po_sc_cm108_missing]]":** the device is plugged into a different USB socket than during setup. Select it again or plug it back in.

::: info Test status
So far, this PTT type has only been tested with a simulated device, not with a real interface.
:::

## [[po_sc_ptt_none]] {#vox}

hamterm switches nothing. The radio or interface has to detect the audio itself and transmit. In this case, raise **[[po_tnc_txdelay]]** to 500 ms or more so that the transmitter is ready before the data starts.

## Testing

1. Connect an antenna, or better a dummy load, and set low power.
2. Save the port and connect to your own callsign with a different SSID.
3. The radio must briefly switch to transmit and **return to receive immediately afterwards**. The port's dot in the title bar turns red during this time.
4. Because nobody answers, hamterm repeats the call at growing intervals. This is correct. Stop the attempt with `Ctrl` + `D`.

If the transmitter stays on, switch off the radio and choose a different line or serial port.

## Common problems

- **The transmitter already switches on when you plug in or start:** the driver or another program switches on the RTS and DTR lines. Leave the radio off until the port is open in hamterm: both lines are off then. Do not create a **[[po_kind_kiss_serial]]** port for the same serial port, because it keeps both lines switched on.
- **The transmitter switches, but there is no audio:** check **[[po_sc_output]]**, and check on the radio whether the audio is taken from the USB or data connector.
- **The serial port is in use:** another program or another port is using it. Each PTT belongs to exactly one port.
