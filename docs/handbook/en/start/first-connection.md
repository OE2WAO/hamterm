# First connection

Have you entered your [callsign](./callsign) and created a [port](../ports/)? Then you are ready to go. A mailbox or a node near you is the easiest start, because something always answers there.

## Connecting

1. Check in the title bar that your port has a green dot. With AXUDP it is hollow until something has been received for the first time.
2. Open **[[nav_terminal]]** on the left and press `Ctrl` + `N`. The dialog **[[nc_title]]** opens.
3. Enter the callsign with its SSID in **[[nc_target]]**, for example `OE0XBB-8`.
4. Choose the **[[nc_port]]**.
5. Click **[[connect]]**.

![Dialog for a new connection](/shots/en/new-connection.png)

A tab opens. If the other station answers, its greeting appears.

**Via a node or digipeater:** enter the route in **[[nc_via]]**, separating several entries with commas:

| Entry | Meaning |
|---|---|
| `OE0BBB` | Node: hamterm connects there, and from there on to the target |
| `V OE0BBB` | Digipeater: `V` and a space before the callsign |
| `OE0BBB, !BBS` | send the command `BBS` at the last node |

## Writing

- Type in the input field at the bottom and send with `Enter`.
- `Shift` + `Enter` starts a new line without sending.
- On a mailbox or node, the command `H` or `?` usually gives you help.

## Disconnecting

Log off from a mailbox with its own command, often `B` or `Q`. Or press `Ctrl` + `D`.

## If there is no answer

Check these in order:

1. **Callsign and SSID:** many mailboxes use an SSID such as `-8`.
2. **Monitor:** do you see your own packets there? And any replies?
3. **Port:** the [troubleshooting page](../ports/troubleshooting) helps you by symptom.
