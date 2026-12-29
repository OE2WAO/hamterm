# Terminal: overview

In the **[[nav_terminal]]** you talk to other stations, mailboxes and nodes. Every connection has its own tab.

![Terminal with a connection to a mailbox](/shots/en/terminal.png)

| Area | What it is for |
|---|---|
| **Tabs** at the top | One connection per tab. The dot shows the state, the number shows new output. |
| **Bar** below | Route to the other station, **[[term_disconnect]]**, search, style and info column |
| **History** in the middle | What the other station sends and what you have sent |
| **Input field** at the bottom | This is where you type. It always has the focus, so you can simply start writing. |
| **Info column** on the right | Details about the other station and the quality of the connection. If the station names its software when you connect, it appears at the top as a grey badge. |

## Writing and sending

- `Enter` sends, `Shift` + `Enter` starts a new line.
- `Enter` in the empty field sends a blank line. You need this when a mailbox asks you to press Return to continue.
- `↑` and `↓` bring back earlier input from this tab.
- `Ctrl` + `Z` sends the input with the end mark ^Z. Many mailboxes use it to finish a mail.
- `Ctrl` + `X` sends with the cancel character ^X. If text is selected, the key cuts it as usual.

Insert **emojis** with the 🙂 button. Whether they go out as emojis or in a text form such as `:-)` depends on the connection. The picker shows you which. In the history they appear larger than the text, and larger still when alone on a line.

### Has it arrived?

Next to every line you have sent you see its state:

| Sign | Meaning |
|---|---|
| Clock | [[ack_pending]] |
| yellow clock | The acknowledgement is still missing, hamterm is repeating the line. |
| Tick | [[ack_ok]] |
| – | [[ack_unconfirmed]] |
| ! | [[ack_failed]] |

The tick means that the directly connected station has received the line. If you are connected onwards through a node, it is the node that acknowledges, not the target behind it.

The arrow symbol next to it puts a line back into the input field so you can repeat it.

## Reading

- `Page Up` and `Page Down` scroll through the history.
- **Links and callsigns** can be clicked. A callsign opens a menu, for example with **[[cm_connect]]**, and you can add the station to your contacts.
- A thin line shows how far you had read when new text has arrived in the meantime.
- `Ctrl` + `F` searches the history. `Enter` jumps to the older match, `Shift` + `Enter` to the newer one, `Esc` closes the search.

### Reading messages from a list

When a mailbox (OpenBCM, BPQMail or FBB) shows a message list, click the numbers of the messages you want and then **[[read_start]]** above the input field. hamterm fetches them one after the other. **[[read_stop]]** requests no more of them, the current one still runs to its end.

### Times

At the right edge, small print shows when a line arrived: your own lines in the accent colour, everything else in grey. If several lines arrive in the same second, only the first one shows the time. The clock icon in the bar hides and shows the times in all tabs. The same setting is called **[[ap_term_times]]** and is under **[[nav_settings]] › [[set_program]] › [[set_appearance]]**.

### Two styles

**[[tstyle_messenger]]** sets your own lines clearly apart, **[[tstyle_simple]]** shows the text closely spaced like classic packet programs. The button in the bar changes only the current tab. The default for all tabs is called **[[ap_term_style]]** and is found under **[[nav_settings]] › [[set_program]] › [[set_appearance]]**.

## The info column

The button **[[term_info]]** shows and hides the column. At the top there is a short line with the values of the connection:

| Display | Meaning |
|---|---|
| Clock with a time | How long hamterm waits for an acknowledgement before it asks again. |
| `U2` | Two packets are still unacknowledged. |
| `M4` | Up to four packets go out at once. hamterm lowers this value by itself when packets are lost. |
| `T1` | First retry. If the number rises, the path is poor. |
| `Q3` | Three packets are waiting to be sent. |
| `RNR` | The other station is busy and accepts nothing at the moment. |
| `DCD` | Sound card only: shows whether the channel is currently occupied. |

Below that you find name, location and distance from your contacts, as far as they are known, and the details of the connection.

## History after a restart

hamterm saves open tabs with their history and shows them again, disconnected, the next time it starts. This includes what you have typed. You can switch it off with **[[te_restore]]** under **[[nav_settings]] › [[set_terminal]] › [[set_nav_display]]**. There, **[[te_max_entries]]** also sets how much hamterm keeps: 100 to 20000, 1500 by default.

## Keys {#keys}

| Key | Effect |
|---|---|
| `Ctrl` + `N` or `Esc` | new connection |
| `Ctrl` + `D` | disconnect |
| `Ctrl` + `F` | search the history |
| `F1` to `F12` | tab 1 to 12 |
| `Ctrl` + `Shift` + `←` / `→` | move the tab when it has the focus |
| `Page Up` / `Page Down` | scroll |

## Next

- [Connections](./connections): connecting, using nodes, disconnecting
- [Incoming connections](./incoming): who may call you
- [Texts and remote commands](./texts): greeting and automatic replies
- [Transferring files](./files)
- [hamterm mode](./hamterm-mode): more features between two hamterm stations
