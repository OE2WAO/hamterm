# Mail: overview

Under **[[nav_mail]]** you read and write messages of your mailbox without having to know its commands. hamterm fetches the mails to your computer, so you can read and write without a connection.

![Mail with inbox and an open message](/shots/en/mail.png)

| Area | What it is for |
|---|---|
| **[[mail_box_label]]** at the top left | choose the mailbox if you have several callsigns |
| **[[mail_route_tcp]]** and **[[mail_route_radio]]** | state of the two ways to the mailbox, see [below](#routes) |
| **Folders** | [[mail_inbox]], [[mail_outbox]], [[mail_sent]], [[mail_drafts]] |
| **[[mail_boards]]** | public posts you have subscribed to, see [Boards](./boards) |
| **List** in the middle | messages of the chosen folder, with the filter and the state of the sync above it |
| **Right** | the open message or the form for writing |

If it still says “[[mail_disabled_title]]”, click **[[ml_setup]]** and follow the instructions under [Setting up mail](./setup).

## Sync

During a sync, hamterm sends your mails, fetches new ones and deletes in the mailbox what you have deleted. This happens by itself at the interval you have set. To do it at once, click **[[mail_sync_now]]** above the list. There you also see when the last sync took place and whether an error occurred.

### The ways TCP and radio {#routes}

| Dot on the button | Meaning |
|---|---|
| filled green | The last sync used this way. |
| green ring | switched on, but not used last time |
| blue | A sync is running here right now. |
| orange | The last attempt failed. Point at the button with the mouse to see the reason. |
| no dot | [[mail_route_off]] or [[mail_route_unset]] |

A click opens a menu. With it you switch the way on or off, sync over this way only, or open its settings.

If both ways are switched on, hamterm uses TCP first. Only if the mailbox cannot be reached that way does it continue over radio. A wrong password does not trigger this change.

## Reading

Click a message to open it. Unread ones are bold and have a dot.

- **[[mail_reply]]**, **[[mail_forward]]** and **[[mail_delete]]** are above the text.
- **[[mail_mark_unread]]** and **[[mail_mark_all_read]]** apply only in hamterm, not in the mailbox.
- **[[mail_headers]]** shows the original header of the mail, for example its way through the network.
- `Ctrl` + `F` searches the text of the open mail.
- The field above the list filters by callsign and subject.
- Links and callsigns in the text can be clicked.

## Deleting

| Folder | What is deleted |
|---|---|
| [[mail_inbox]] | [[mail_confirm_inbox]] |
| [[mail_sent]], [[mail_boards]] | only on your computer |
| [[mail_outbox]] | The mail is no longer sent. |

## Good to know

- **In the mailbox, fetched mails count as read.** When you fetch over TCP, the mailbox marks them itself.
- **Mails are not part of the backup.** A backup contains the settings but no messages.
- **Several callsigns** have separate mailboxes, accounts and boards.
- **[[mail_gone]]** means: the message now exists only on your computer.

## Next

- [Setting up mail](./setup): access over HAMNET or radio
- [Writing and attachments](./compose)
- [Boards](./boards): reading and writing public posts
- [Mail over radio](./radio): using little airtime
