# Sending a beacon

A beacon is a short message to everyone, without a connection. You use it to draw attention to your station or to check whether a digipeater hears you.

For your position on the map, use the [APRS beacon](../aprs/setup#beacon) instead. The two are independent of each other.

## Sending once

1. Open the **[[nav_monitor]]** area and click **[[bc_title]]**.
2. Fill in the fields, see the table.
3. Click **[[bc_once]]**.

![Line for sending a beacon](/shots/en/beacon.png)

| Field | Meaning |
|---|---|
| [[bc_port]] | what it is sent over |
| [[bc_from]] | your callsign with SSID |
| [[bc_to]] | destination, usually `BEACON` or `CQ` |
| [[bc_via]] | digipeaters, separated by spaces. Empty means direct. |
| [[bc_text]] | 256 bytes at most. hamterm fills in placeholders such as `%mycall%` and `%mylocator%` when sending. |

“[[bc_sent]]” means that hamterm has passed the beacon on for sending. In the monitor you see it as `UI`. If a digipeater repeats it, it appears there again, with an asterisk after the digipeater's callsign.

## Sending regularly

Set the interval in **[[bc_every]]**, 10 to 1440 minutes, and click **[[bc_repeat]]**. The time of the next one is shown beside it. **[[bc_stop]]** ends it.

After a restart, hamterm does not continue this beacon by itself. What you entered is kept, though.

::: tip Less is more
Every beacon occupies the frequency for everyone. A short text every 30 to 60 minutes is enough, and digipeaters only if they are needed.
:::

## Common problems

- **“[[bc_no_port]]”:** Switch on a port and assign your callsign to it.
- **The port is missing from the list or marked as a modem port:** ARDOP and VARA cannot send single packets. Choose another port.
- **The buttons are grey:** The destination or text is missing, or the text is too long. The length is shown to the right of the field.
