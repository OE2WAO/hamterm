# Texts and remote commands

hamterm can greet a caller and answer simple commands by itself, even when you are not at the computer.

::: info Sent automatically
These texts go out without any action from you. Observe your country's rules for unattended operation.
:::

## Editing texts

Open **[[nav_settings]] › [[set_terminal]] › [[set_texts]]** and choose the text at the top.

![Greeting with placeholders and preview](/shots/en/texts.png)

| Text | When it is sent |
|---|---|
| [[tx_ctext_known]] | after a call, if the station is in your contacts |
| [[tx_ctext_unknown]] | after a call from anyone else |
| [[tx_info]] | when the other station sends `//INFO` |
| [[tx_news]] | when the other station sends `//NEWS` |
| [[tx_bye]] | before hamterm disconnects on `//QUIT` |
| [[tx_mail_signature]] | below your mails |

- **[[tx_send]]** switches the individual text on and off. By default all are on, in English.
- Changes are saved as soon as you leave the field.
- **[[tx_restore]]** brings back the original text.

Keep the greeting short. At 1200 baud, 200 characters already take about two seconds, and they are sent on every call.

## Placeholders

Placeholders stand between percent signs and are replaced when sending. Clicking a placeholder inserts it, the preview shows the result. Unknown placeholders are highlighted there, they would be sent literally.

| Placeholder | Content |
|---|---|
| `%call%` | [[ph_call]] |
| `%name%` | [[ph_name]] |
| `%qth%` | [[ph_qth]] |
| `%last_conn%` | [[ph_last_conn]] |
| `%mycall%` | [[ph_mycall]] |
| `%myname%` | [[ph_myname]] |
| `%myqth%` | [[ph_myqth]] |
| `%mylocator%` | [[ph_mylocator]] |
| `%myemail%` | [[ph_myemail]] |
| `%mywebsite%` | [[ph_mywebsite]] |
| `%mynote%` | [[ph_mynote]] |
| `%date%`, `%time%` | current date and time |
| `%version%` | [[ph_version]] |
| `%uptime%` | [[ph_uptime]] |

- Your own details come from **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. Whatever is empty there stays empty in the text.
- Write a single percent sign as `%%`.
- The mail signature only knows your own details, date, time, version and uptime.

## Remote commands {#remote}

If a line from the other station starts with `//`, hamterm answers by itself:

| Command | Short form | Answer |
|---|---|---|
| `//HELP` | `//H`, `//?` | list of commands |
| `//INFO` | `//I` | your info text |
| `//NEWS` | | your news text |
| `//NAME Anna` | `//N` | saves the other station's name in your contacts |
| `//RT` | `//RTT` | measures how long a packet takes there and back |
| `//UPTIME` | `//UP` | how long hamterm and the connection have been running |
| `//ACTIVITY` | `//ACT` | when you last typed something |
| `//MHEARD` | `//MH` | the ten stations heard most recently |
| `//CSTAT` | `//CS` | who is connected to your callsign right now, with port, duration and path |
| `//TIME` | `//DATE` | date and time at your end |
| `//VERSION` | `//VER`, `//V` | version of hamterm |
| `//ECHO text` | `//E` | sends the text back unchanged; with `//E //MH` the other station triggers `//MH` at its own end. If you placed the call, other text gets a `>` in front so that a mailbox does not run it as a command. |
| `//RING` | | calls you with a sound and an alert, except with **[[avail_dnd]]** |
| `//QUIT` | `//BYE`, `//Q`, `//B` | sends the farewell and disconnects |

Upper and lower case make no difference. You can send the same commands to other hamterm stations: just type them. Many packet programs know some of them too.

- In the terminal, these answers are marked **[[term_auto_reply]]**, your greeting **[[term_greeting]]**.
- You can switch off the answers with **[[st_remote]]** under **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**.
- hamterm answers 20 commands per minute and connection at most.
- Mailboxes and digis from your contacts get no answer, so that two automatic systems do not keep each other busy. Enter such stations with the correct type for this reason.
