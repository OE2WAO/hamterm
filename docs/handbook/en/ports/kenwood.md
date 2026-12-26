# Kenwood TH-D74/D75 and TH-D72/TM-D710

These radios have a built-in TNC. hamterm switches it on when the port opens and off again when it closes. **You do not need to enable KISS or PACKET on the radio.**

## Connecting the radio

1. On Windows, install the Kenwood USB driver.
2. Connect the radio by USB and switch it on. The TH-D74 and TH-D75 can also be paired over Bluetooth.
3. On the radio, set the **data band** to the frequency you want to use for packet radio. The other band stays free for voice.
4. Keep the squelch closed so that the TNC can recognise a free channel.

## TH-D74 and TH-D75

![Form for the TH-D75](/shots/en/form-kenwood.png)

1. Create a port with **[[po_kind]]** **[[po_kind_kiss_serial]]**.
2. Choose the radio under **[[po_device_list]]**. It is usually listed by name.
3. Choose **[[po_init_kenwood_tn]]** as the **[[po_init]]**.
4. Choose the **[[po_data_band]]**: **[[po_data_band_a]]** or **[[po_data_band_b]]**.
5. Choose the **[[po_radio_baud]]**: 1200 or 9600.
6. Click **[[po_add]]**.

> [[po_hint_d75]]

The port is ready after a good 2 seconds. Clicking the port in the title bar then shows what the radio reported: model, firmware, data rate, band, and whether the channel was free at start-up.

## TH-D72 and TM-D710

1. Create a port with **[[po_kind]]** **[[po_kind_kiss_serial]]**.
2. Choose the serial port and leave **[[po_baud]]** at 9600.
3. Choose **[[po_init_kenwood]]** as the **[[po_init]]**.
4. Choose **[[po_data_band]]** and **[[po_radio_baud]]**.
5. Click **[[po_add]]**.

> [[po_hint_d72]]

Start-up takes a good 5 seconds here because the TNC restarts in the process.

## The fields

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_data_band]] | Band on which the TNC sends and receives. [[po_data_band_hint]] | [[po_data_band_a]] | A, B |
| [[po_radio_baud]] | Speed on the air. hamterm also sets it on the radio. | 1200 | 1200, 9600 |
| [[po_baud]] | Speed of the serial port | 9600 | 1200 to 115200 |

The other fields are described under [serial KISS](./kiss-serial#fields).

## Common problems

- **"[[port_dev_tnc_refused]]" in the port menu** (TH-D74/D75): the TNC in the radio has locked up. Switch the radio off and on again.
- **The TH-D75 no longer responds and the display shows "STA":** this has been seen during long transfers at 9600 baud. Only restarting the radio helps. Use 1200 baud for long files.
- **After a crash, the TH-D72 no longer behaves as usual:** it is still in KISS mode. Switch it off and on again.
- **Nothing is transmitted:** is the right data band selected? Is the channel free and the squelch closed?

More causes are listed under [troubleshooting](./troubleshooting).

::: info Test status
The start-up sequences have been tried on a TH-D72 and a TH-D75. There is no experience with the TH-D74, TM-D710 or Bluetooth yet. Reports are welcome, preferably as an [issue on GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
