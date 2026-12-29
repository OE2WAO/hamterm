# APRS messages

APRS messages are short, 67 characters at most, and also reach handheld radios.

::: info Everyone can read along
Messages travel openly over radio and usually to the internet as well. Do not write anything confidential.
:::

## Sending a message

1. Open **[[aprs_tab_messages]]** on the right, the speech bubble symbol.
2. Enter the callsign with SSID at the top and confirm with `Enter`.
3. Write the text and send it with `Enter`.

![Conversation over APRS](/shots/en/aprs-messages.png)

Below are your conversations so far with the last message and its state, newest first. The input field also searches them. A click opens a conversation, **[[aprs_conv_all]]** takes you back; the number on it counts unread messages from the others.

It is quicker to select the station on the map and click **[[aprs_detail_msg]]** or press `M`.

With `↑` and `↓` in the input field you bring back your earlier messages to this station.

hamterm rewrites umlauts, so ü becomes ue, because many devices cannot display them.

**To send you need** a callsign and position, and a port with **[[aps_col_tx]]** or NET with a passcode, see [Setting up APRS](./setup).

## Did it arrive?

| Display | Meaning |
|---|---|
| waiting · attempt 2 of 20 | No acknowledgement yet. hamterm repeats at ever longer intervals. |
| ✓ acknowledged | The other station has received it. |
| [[aprs_st_rejected]] | The other station does not accept it. |
| [[aprs_st_gave_up]] | No acknowledgement came after 20 attempts. This takes about half a day. |
| [[aprs_st_sent]] | A query such as `?APRSP` has gone out. It is neither acknowledged nor repeated. |

- **[[aprs_msg_again]]** sends once more right away.
- **[[aprs_msg_pause]]** and **[[aprs_msg_resume]]** interrupt and continue the repeats.
- **[[aprs_msg_discard]]** gives the message up.

hamterm also carries on with open messages after a restart.

## Which way?

| [[aprs_route_label]] | Meaning |
|---|---|
| **[[aprs_route_auto]]** | Over radio if the station was heard over radio in the last 30 minutes, otherwise over NET. |
| **[[aprs_route_rf]]** | over radio only |
| **[[aprs_route_net]]** | over the server only |

Click **[[aprs_route_label]]** at the top of the conversation to see the choice. It applies to the individual conversation and is remembered. Every message you send shows which way it took.

## Queries {#queries}

Other stations can query yours with short messages. hamterm answers by itself as long as **[[aps_queries]]** is switched on in the APRS options and you are allowed to send.

| Query | Answer |
|---|---|
| `?APRSP` or `?APRS?` | your position, as a beacon and as a message to the station asking |
| `?APRSS` | your status: program version and comment, to everyone and as a message to the station asking |
| `?APRST` or `?PING?` | the path on which the query arrived |
| `?APRSD` | stations you heard directly over radio in the last 30 minutes |
| `?APRSH OE0BBB-9` | whether and when you heard this station |
| `?APRSM` | sends messages still open for the asking station once more right away; “No messages” if there are none, or the number of paused or given-up ones (“Messages on hold: 1”) |
| `?APRSO` | the names of your [objects](./objects); without any, “No objects” |
| `?WX?` or `?WX` | “No weather service active”, because hamterm does not send weather data |
| `?IGATE?` or `?IGATE` | “No IGate service active”, because hamterm is not an IGate |
| `?VER`, `?APRSV` or `?ABOUT` | program and version, for example “hamterm 0.10.0” |
| `?APRS?` to everyone | your position, over radio only and after a few seconds |

- The answer takes the same way as the query, radio or NET.
- Answered queries do not appear in the history. If hamterm cannot answer, you see the query as an ordinary message.
- hamterm answers the same query from one station at most every ten seconds, and at most every 30 seconds if it is identical and has no number. Overall there are at most ten answers a minute.
- If you hold the beacon with **[[aprs_bc_pause]]**, hamterm does not give your position on request either.

You can ask in the same way: send the station `?APRST` as a message, for example. hamterm sends known queries exactly once and without a number, as the APRS standard requires. If no answer comes, simply ask again. Some programs do not send a message in reply to `?APRSP`: the position of the station then only appears on the map.

## Receiving

hamterm acknowledges messages to your callsign by itself if it is allowed to transmit. The number at the menu item **[[nav_aprs]]** shows unread ones. The bell at the top right of the map mutes notifications and sound.

Web links in messages and bulletins can be clicked if they start with `http://` or `https://`.

**[[aprs_msg_delete]]** removes the history on your computer. Messages in it that are still open are no longer sent.

## Bulletins {#bulletins}

Bulletins are announcements to everyone. Nobody acknowledges them, the sender repeats them. How to send one yourself is described [below](#bulletin-send).

![Bulletins, warnings first](/shots/en/aprs-bulletins.png)

| Section | Address | Content |
|---|---|---|
| **[[aprs_bln_warning]]** | `BLN1WX`, `BLN1ALERT`, `NWS-WARN` … | groups for weather and hazards |
| **[[aprs_bln_general]]** | `BLN0` to `BLN9` | urgent items, usually valid for a few hours |
| **[[aprs_bln_announce]]** | `BLNA` to `BLNZ` | notes on upcoming events, often valid for days |
| Group | `BLN1EQ` … | all other groups, for example earthquakes |
| **[[aprs_bln_old]]** | | not repeated for a day, announcements for a week |

### How the addresses are built {#bulletin-address}

A bulletin is not sent to a callsign but to an address that starts with `BLN`. hamterm shows only the part that tells them apart: the identifier at the left of the line, and the group in the head of the card or as the section title.

| Address | Structure | Shown in hamterm |
|---|---|---|
| `BLN1` | `BLN` + digit | **[[aprs_bln_general]]**, identifier `1` |
| `BLNA` | `BLN` + letter | **[[aprs_bln_announce]]**, identifier `A` |
| `BLN0FRA` | `BLN` + digit + group | group `FRA`, identifier `0` |
| `BLN1WX` | `BLN` + digit + group | **[[aprs_bln_warning]]**, group `WX`, identifier `1` |
| `NWS-WARN` | US weather service, without `BLN` | **[[aprs_bln_warning]]**, group `NWS`, identifier `WARN` |

The digit comes **before** the group name, which has at most five characters. Not everyone follows this: `BLN-2137` has no digit and appears as group `-2137`, and `BLNFRA0` would be group `FRA0`, not `FRA`. In weather warnings, `WX` is often followed by the area, which is then shown at the left: `BLN1WXHOL` appears as `HOL`.

### How they are sorted

- Each sender has one card, with its lines in the order of their identifiers.
- If a sender transmits a new text for an identifier, it replaces the old one. You can open the earlier ones below it.
- New items are bold and counted at the symbol. If a warning is among them, the number turns red. **[[aprs_bln_read]]** resets it.
- By default you see senders within 200 km and everything that came over radio. **[[aprs_bln_all]]** shows the rest as well.
- Warnings without a known position always appear, so you do not miss any. Other bulletins without a position need **[[aprs_bln_all]]**.

### Sending a bulletin yourself {#bulletin-send}

**[[aprs_own_new]]** opens the form.

![New bulletin with preview](/shots/en/aprs-bulletin-send.png)

1. Choose the type: **[[aprs_own_kind_general]]** for urgent items, **[[aprs_own_kind_announce]]** for upcoming events, **[[aprs_own_kind_group]]** for an agreed group name, for example your local club. hamterm suggests the next free identifier.
2. Write the text. A bulletin holds 67 characters, hamterm splits longer text into several. A line break starts a new one as well.
3. Check address and text under **[[aprs_own_preview]]**. Exactly this is sent, including transcribed umlauts.
4. Choose how often it is repeated and the route: **[[aprs_route_rf]]**, **[[aprs_route_net]]** or **[[aprs_own_way_both]]**.
5. **[[aprs_own_send]]** transmits it at once. Several lines follow each other five seconds apart.

Tick the box for an exercise. `UEBUNG:` (German for exercise) is then placed before every line, because each one can arrive on its own. For readers who do not know German, add “EXERCISE” to the text.

**[[aprs_own_title]]** then shows when the next transmission is due and how long it will continue:

- **[[aprs_own_edit]]** sends a new text with the same identifier. It replaces the old one for everyone else.
- **[[aprs_own_now]]** transmits once more immediately.
- **[[aprs_own_end]]** stops. What others have already received stays with them. If something is over, change the text first.
- If no route is ready, hamterm waits and transmits as soon as it can. **[[aprs_own_failed]]** means nothing went out.

After a restart, hamterm asks before it continues, because the content may be outdated. The number at **[[nav_aprs]]** points this out. The first transmission is recorded in the [log](../contacts/log).

::: warning No substitute for an emergency call
Nobody acknowledges a bulletin, so you do not know whether anyone has read it. In danger, call the emergency services, and contact stations directly.
:::

::: warning No substitute for official warnings
Whether a warning arrives, is correct and still applies depends on the sender and on reception. Bulletins do not raise an alarm.
:::
