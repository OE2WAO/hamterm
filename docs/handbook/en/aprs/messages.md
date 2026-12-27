# APRS messages

APRS messages are short, 67 characters at most, and also reach handheld radios.

::: info Everyone can read along
Messages travel openly over radio and usually to the internet as well. Do not write anything confidential.
:::

## Sending a message

1. Open **[[aprs_tab_messages]]** on the right and click **[[aprs_conv_new]]**.
2. Enter the callsign with SSID and confirm with `Enter`.
3. Write the text and send it with `Enter`.

![Conversation over APRS](/shots/en/aprs-messages.png)

It is quicker to select the station on the map and click **[[aprs_detail_msg]]** or press `M`.

hamterm rewrites umlauts, so ü becomes ue, because many devices cannot display them.

**To send you need** a callsign and position, and a port with **[[aps_col_tx]]** or NET with a passcode, see [Setting up APRS](./setup).

## Did it arrive?

| Display | Meaning |
|---|---|
| waiting · attempt 2 of 20 | No acknowledgement yet. hamterm repeats at ever longer intervals. |
| ✓ acknowledged | The other station has received it. |
| [[aprs_st_rejected]] | The other station does not accept it. |
| [[aprs_st_gave_up]] | No acknowledgement came after 20 attempts. This takes about half a day. |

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

The choice applies to the individual conversation and is remembered. Every message you send shows which way it took.

## Receiving

hamterm acknowledges messages to your callsign by itself if it is allowed to transmit. The number at the menu item **[[nav_aprs]]** shows unread ones. The bell at the top right of the map mutes notifications and sound.

**[[aprs_conv_bulletins]]** holds announcements to everyone. You can read them but not send your own.

Web links in messages and bulletins can be clicked if they start with `http://` or `https://`.

**[[aprs_msg_delete]]** removes the history on your computer. Messages in it that are still open are no longer sent.
