# Connections

How to connect for the first time is explained in [First connection](../start/first-connection). This page covers everything else.

## Making a connection

`Ctrl` + `N`, `Esc` or the **+** next to the tabs opens **[[nc_title]]**.

![Dialog for a new connection](/shots/en/new-connection.png)

| Field | Meaning |
|---|---|
| [[nc_target]] | Callsign of the target, usually with an SSID. From two characters on, hamterm suggests matching contacts, `↓` selects one. |
| [[nc_from]] | Your callsign. This field only exists if you have several sub-configurations. |
| [[nc_via]] | Route via digipeaters and nodes, see [below](#path). Empty means direct. |
| [[nc_port]] | Port used for the connection. hamterm suggests the port from your contacts or the one last used for this station. |

Clicking a callsign in the history opens the same dialog with the callsign filled in.

**Twice to the same station:** if a connection to it already exists, hamterm automatically uses another of your SSIDs for the second one. The dialog shows which. For this, several SSIDs must be ticked in your sub-configuration.

## Digipeaters and nodes {#path}

| | Digipeater | Node |
|---|---|---|
| What it does | repeats your packets unchanged | accepts your connection and makes its own to the next target |
| Notation | `V OE0BBB` | `OE0BBB` |
| Suitable for | short routes with good reception | long routes too, because each section repeats on its own |

Separate several entries with commas or spaces, in order from the first step to the target:

| Entry | Route |
|---|---|
| `V OE0BBB` | via the digipeater OE0BBB directly to the target |
| `OE0BBB` | to the node OE0BBB, from there on to the target |
| `V OE0BBB, OE0XBB` | via the digipeater OE0BBB to the node OE0XBB, from there on to the target |
| `OE0XBB, !BBS` | to the node OE0XBB, then send the command `BBS` there |

- `V` applies only to the entry directly after it. Each step can have eight digipeaters at most.
- A command with `!` always comes last and needs a node before it.
- With ARDOP and VARA there are no digipeaters, only nodes.

While hamterm is setting up the route, the input is locked and the history shows the progress. If a node cannot get any further, hamterm tells you which one. You then stay connected to the last node reached and can try from there by hand. If a node reports nothing at all, hamterm waits 2 minutes.

::: tip Saving the route
Enter the route under **[[sv_f_path]]** in your contacts. hamterm then fills it in by itself when you connect.
:::

You can also work your way through nodes by hand: connect to the node and type `C OE0XBB-8` there. When the node reports the new connection, the tab shows the new target.

## Working with tabs

- `F1` to `F12` or a click changes the tab.
- Drag a tab with the mouse to move it.
- The number on the tab shows new output you have not seen yet. The number at the menu item **[[nav_terminal]]** on the left adds up all tabs.

| Dot on the tab | State |
|---|---|
| green | connected |
| yellow | connecting or disconnecting |
| hollow | disconnected |

## Disconnecting

**[[term_disconnect]]**, the **×** on the tab or `Ctrl` + `D` disconnects. Before that, hamterm sends whatever is still waiting and allows up to 30 seconds for the acknowledgement. If you disconnect a second time, the connection ends at once.

Even so, log off from a mailbox with its own command, for example `B` or `Q`. Some only then remember what you have read.

The tab stays open afterwards so that you can read the history:

- **[[term_reconnect]]** connects by the same route, including nodes you connected to by hand. hamterm then enters the commands at the nodes itself.
- **[[term_reconnect_other]]** opens the dialog with the target, route and port of the last connection.
- Another click on **×** closes the tab.

## Alerts while hamterm is in the background

By default, the taskbar icon flashes when something arrives. You can switch on a notification, a counter in the window title and a sound under **[[nav_settings]] › [[set_program]] › [[set_notify]]**. If notification or sound is switched on, a bell appears above the history. It lets you mute a single tab.

## Common problems

| Message | Meaning and remedy |
|---|---|
| [[sys_disconnected]] ([[reason_Timeout]]) | The other station does not answer. Check callsign, SSID, route and frequency. Look in the monitor to see whether you hear anything at all. |
| [[sys_disconnected]] ([[reason_Refused]]) | The station can be reached but does not accept a connection, for example because it is busy. |
| [[sys_reset]] | The connection was set up again. Check whether your last text has arrived, or send it once more. |
| [[nc_all_off]] | Click the port in the title bar and choose **[[port_enable]]**. |

If the port is the cause, see [troubleshooting for ports](../ports/troubleshooting).
