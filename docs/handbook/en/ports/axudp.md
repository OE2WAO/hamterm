# AXUDP (HAMNET)

With **[[po_kind_axudp]]**, packet radio connections run over the network instead of over the air. hamterm talks directly to a node, hub or digipeater on HAMNET. You do not need an extra node program in between.

## What you need

- **Access to HAMNET** or another network connection to the remote station.
- From the remote station: its **address** and **UDP port**. Ask the sysop of the node.
- Usually the sysop also has to **enter your side**: your IP address and your local UDP port.

::: tip AXUDP always has two sides
Both sides send to a fixed address. If only one side has the correct entry, your packets go out, but nothing comes back.
:::

## Creating the port

![Form for AXUDP](/shots/en/form-axudp.png)

1. Choose **[[po_kind]]**: **[[po_kind_axudp]]** and enter a name.
2. Enter the address of the remote station in **[[po_host]]**.
3. Enter the port of the remote station in **[[po_remote_port]]**.
4. Enter the port on your computer in **[[po_local_port]]**. If nothing else was agreed, use the same value as the remote station.
5. Click **[[po_add]]**.
6. Tell the sysop your IP address and your local UDP port.

### Example

| | Your hamterm | Node |
|---|---|---|
| Own address | 192.0.2.10 | 44.143.40.90 |
| Local UDP port | 10094 | 10094 |
| Enters as target | 44.143.40.90, port 10094 | 192.0.2.10, port 10094 |

## The fields

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_host]] | Name or IP address of the remote station, IPv4 only | empty | no spaces |
| [[po_remote_port]] | UDP port on which the remote station receives | empty | 1 to 65535 |
| [[po_local_port]] | UDP port on which hamterm receives | empty | 1 to 65535, a different one for each port |
| [[po_keepalive]] | [[po_keepalive_d]] | on | on, off |

On Linux, local ports below 1024 are reserved for the administrator. Use a higher one.

## Router and firewall

- **Windows Firewall:** allow hamterm to access the network when Windows asks on first start. Otherwise incoming packets are discarded.
- **Router with NAT:** if you are not directly on HAMNET, the router must let packets from the remote station through to your computer. **[[po_keepalive]]** keeps this path open. Leave the option on.
- **Only reachable after you have sent something:** if connections only arrive after you have transmitted yourself, the router lacks a fixed forwarding rule for the local UDP port.

## "[[port_up]]" does not mean "connected" yet

AXUDP has no login. "[[port_up]]" only says that your local UDP port is open. You can only tell that the remote station is reachable once something has been received. If nothing has ever arrived, or nothing for 10 minutes, hamterm shows "[[port_up_quiet]]".

To test the link:

1. Open the **[[nav_monitor]]**.
2. Connect to the node, see [First connection](../start/first-connection).
3. If you only see your own packets, the return path is missing. Check the sysop's entry, the firewall and the router.

## Common problems

- **Status "[[port_busy]]":** another program is using the local UDP port. Close it or agree on a different port.
- **A checksum error in the monitor** (debug view): the remote station sends without a checksum or in a different format. hamterm expects AXUDP with a checksum.

See [troubleshooting](./troubleshooting) for more.
