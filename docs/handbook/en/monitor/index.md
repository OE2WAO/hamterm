# Monitor: overview

The **[[nav_monitor]]** shows every packet that hamterm hears or sends, including those of other stations. It tells you what is happening on the frequency and why a connection does not work.

![Monitor with packets from several stations](/shots/en/monitor.png)

You find it in two places: as an area of its own in the bar on the left, and in a smaller form below the terminal. There you drag the upper edge to change the height. The arrow on the right folds it in and out.

## Reading a line

| Part | Meaning |
|---|---|
| time and port | when and over what |
| ▶ or ◀ | sent by you, or received |
| `OE0BBB>OE0XBB-8` | sender and destination |
| `via OE0XBB-10*` | path over a digipeater. The asterisk means that it has already repeated the packet. |
| abbreviation | type of packet, see below |
| text | content |
| right | protocol identifier (PID) and length in bytes |

Point at the abbreviation with the mouse and hamterm explains the numbers in it.

### The most important abbreviations {#frames}

| Abbreviation | Meaning |
|---|---|
| `SABM` | “I would like to connect.” |
| `UA` | “Agreed.” Confirms connecting or disconnecting. |
| `DM` | “No” or “We are not connected.” |
| `I42` | text of a connection: packet number 4, with number 2 expected next from the other side |
| `RR3` | “Everything before number 3 has arrived.” |
| `REJ3` | “Please repeat from number 3.” |
| `RNR` | “Not ready to receive right now, please wait.” |
| `DISC` | “I am disconnecting.” |
| `UI` | message without a connection, for example a beacon or APRS |

A `+` at the end asks for an answer, a `-` is the answer to it.

## Adjusting the display

The buttons above the list switch individual parts on and off:

- **[[mon_time]]**, **[[mon_port]]** and **[[mon_details]]** show and hide columns.
- **[[mon_hex]]** also shows the first 64 bytes of every packet in hexadecimal.
- **[[mon_info]]** and **[[mon_ui]]** hide only the text of these packets. The line stays.
- **[[mon_status]]** hides acknowledgements, connecting and disconnecting completely. Handy if you only want to read along.
- **[[mon_debug]]** shows what hamterm decides internally. This helps with error reports.

The search field shows only packets in which the callsign appears as sender, destination or digipeater. Part of it is enough.

### hamterm or TNC

The selection list switches between two displays. **[[mon_fmt_hamterm]]** arranges everything in columns. **[[mon_fmt_tnc]]** looks like a classic TNC:

```
OE0BBB>OE0XBB-8 <I42+>:
Hello Max
```

### How many lines?

The monitor shows the last 500 packets. You set more under **[[nav_settings]] › [[set_monitor]]** in **[[mo_lines]]**, up to 5000. On a Raspberry Pi, 500 to 1000 make sense.

## Pausing, copying, recording

- **[[mon_pause]]** freezes the display. When you resume, everything that has arrived in the meantime appears.
- **[[mon_clear]]** removes the packets shown.
- **Copying:** Select lines and press `Ctrl` + `C`, or right-click. The text is copied in the chosen display format.
- **[[mon_capture]]** writes all packets to a file in the “Documents” folder, regardless of filter and buttons. A second click ends the recording. You can open the file with Wireshark, for example.

::: warning Recordings also contain passwords
Whatever you send in plain text is in the file, including passwords and the text of mails. Pass it on only to someone you trust.
:::

## Packed text

Stations in [hamterm mode](../terminal/hamterm-mode) send their text packed. The monitor shows the characters transmitted and, below them, the **[[mon_plain]]**. If you start listening in the middle of a connection, or your port misses a packet, it may take a while until it becomes readable. If the station sends with hamterm 0.10.3 or newer, it is usually the first text after 15 minutes at most.

## Your connections

On the right you see, for each of your connections, how many packets went back and forth, how many had to be repeated and how long an answer takes.

## What does the picture tell me?

| You see | Possible cause |
|---|---|
| nothing at all | Port not connected, wrong frequency or volume. See [Troubleshooting for ports](../ports/troubleshooting). |
| only your own `SABM+`, no answer | You are not being heard, or the callsign or path is wrong. |
| `SABM+`, then `DM-` | The station hears you but does not accept a connection right now. |
| many identical packets or `REJ` | poor link or a lot of traffic on the frequency |
| `RNR` | The other station is busy. Wait. |

## Next

- [TRACE](./trace): follow a connection between others as a conversation
- [Sending a beacon](./beacon)
- [From the monitor to the APRS map](../aprs/map)
