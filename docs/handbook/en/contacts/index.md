# Contacts

In **[[nav_stations]]** you save the stations you deal with often: other radio amateurs, mailboxes and digipeaters. hamterm then knows their name, the best port and the way there.

![Contacts with an open entry](/shots/en/contacts.png)

The list is on the left, the selected contact on the right. The search field finds callsigns, names and places. The buttons below it show only one type.

## Adding a contact

1. Click **[[sv_new]]**.
2. Enter the callsign and choose the type.
3. Fill in what you know. Only the callsign is required.
4. Click **[[sv_save]]**.

It is quicker from the terminal: **[[info_add]]** in the info column takes over the station you are connected to, including the path. You can also click a callsign in the conversation.

### Which type? {#kind}

| Type | For | What hamterm does with it |
|---|---|---|
| [[sv_kind_User]] | radio amateurs | normal connection, [hamterm mode](../terminal/hamterm-mode) possible |
| [[sv_kind_Mailbox]] | mailboxes | can [log in automatically](./login), no hamterm mode |
| [[sv_kind_Digi]] | digipeaters and nodes | can log in automatically. Nodes on the way to a mailbox must have this type. |

Mailboxes and digis also get no answer to [remote commands](../terminal/texts#remote).

### The fields

| Field | Meaning |
|---|---|
| [[sv_f_loc]] | hamterm uses it to work out distance and direction. Your own locator must be entered as well. |
| [[sv_f_port]] | hamterm suggests this port when connecting. |
| [[sv_f_path]] | Path over digipeaters and nodes. How to write it is explained under [Connections](../terminal/connections#path). |
| [[sv_f_notes]] | room for everything else, for example operating hours |

When you save, hamterm itself adds the nodes you enter in the path as contacts of type **[[sv_kind_Digi]]**.

## With or without an SSID? {#ssid}

A contact **without** an SSID applies to all SSIDs of the station. So `OE0BBB` also matches when `OE0BBB-7` calls. For radio amateurs this is usually right.

A contact **with** an SSID applies only to exactly that one and takes priority. You need this when different things answer under one callsign, for example:

- `OE0XBB-8`: the mailbox
- `OE0XBB-10`: the digipeater

If you are connected to an SSID that does not have its own contact yet, **[[info_add_ssid]]** in the info column creates one with the same details.

## Connecting and editing

- **[[connect]]** at the top right opens the connection dialog with the contact's callsign, port and path.
- **Changing:** Edit the fields and click **[[sv_save]]**. If you switch to another contact first, hamterm asks.
- **[[sv_show_log]]** shows all connections with this station in the [log](./log).
- **[[sv_delete]]** removes the contact including saved passwords. The entries in the log stay.

## The other station's key {#keys}

Below the form you see the key by which hamterm recognises the station in hamterm mode. For stations without hamterm this section stays empty.

| Status | Meaning |
|---|---|
| [[pk_status_unconfirmed]] | The key is known, but you have not compared the check code yet. |
| [[pk_status_confirmed]] | You have compared the check code. |
| [[pk_status_disputed]] | The station has used a different key than before. |
| [[pk_status_replaced]] | old key that is no longer valid |

If a key is disputed, compare the check code first. Then you decide:

- **[[pk_replace]]:** The station has a new key, the old one is no longer valid.
- **[[pk_add_also]]:** Both are valid, for example because someone uses two computers with different keys.
- **[[pk_remove]]:** The key does not belong to the station.

How to compare the check code is explained under [Is it the right station?](../terminal/hamterm-mode#signature)

## Next

- [Logging in automatically](./login)
- [Log](./log)
