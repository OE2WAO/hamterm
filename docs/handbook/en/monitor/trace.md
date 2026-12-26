# TRACE: following connections

TRACE shows the connection between two stations as a conversation: only the text, without acknowledgements and repeats.

![A connection followed in the TRACE tab](/shots/en/trace.png)

## Following a connection

1. Open the **[[nav_monitor]]** area on the left. TRACE is not available below the terminal.
2. Right-click a packet of the connection.
3. Choose **[[trace_menu]]**.

A tab with both callsigns opens. It begins with what the monitor has already heard and then keeps up with the connection. You can follow several connections at once, each in its own tab. Pausing and clearing the monitor does not affect them.

The **×** on the tab stops following.

There is no TRACE for UI packets such as beacons and APRS, because they do not belong to a connection.

## Display

The button at the top right switches between speech bubbles and simple lines. It applies to this tab only. With speech bubbles, the station that set up the connection is on the right.

## Grey lines

| Display | Meaning |
|---|---|
| connecting, disconnecting | start and end of the connection |
| [[trace_sys_gap]] | You did not receive a part. With simple lines you only see “…”. |
| packed hamterm text … | The text cannot be unpacked yet because the beginning is missing. It becomes readable later. |
| [[trace_empty]] | No text has arrived so far. |

Gaps are normal on the air: the two stations may hear each other well, while you hear only one of them.

## Listening and passing on

Amateur radio is open, and anyone can listen. Whether and how you may pass on what you hear is governed by the rules of your country.
