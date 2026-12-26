# Mail over radio

Over radio, every second of airtime counts. hamterm therefore fetches personal mails completely, but at first only the titles from boards. You then fetch what you want to read one by one. You set up the access under [Setting up mail](./setup#radio).

## How a sync works

1. hamterm connects to the mailbox over the path you have set. A “Mail” tab opens for this in the terminal.
2. It sends your mails, deletes what you have deleted and fetches what is new.
3. It logs off and the tab closes.

While the sync is running, typing is locked in this tab. **[[mail_radio_abort]]** ends it, and it continues next time. After an error the tab stays open so that you can read what happened.

## Fetching content

If a message says “[[mail_in_box]]”, you only have its title so far:

| Button | Effect |
|---|---|
| **[[mail_radio_fetch]]** | comes with the next sync, without a connection of its own |
| **[[mail_radio_fetch_now]]** | connects at once and fetches only this message |
| **[[mail_fetch_cancel]]** | do not fetch it after all |

If you want to read several, mark them all for the next sync. That saves setting up a connection for each one.

### Mails with an attachment

hamterm never fetches these over radio by itself. **[[mail_radio_fetch_bin]]** asks first, because the transfer can take many minutes. If it breaks off, your account at the mailbox decides whether it can be resumed: with DIDADIT yes, with AutoBIN no. With OpenBCM you change this in the terminal:

```
ALTER BINMODE DIDADIT
```

## Sending a mail with an attachment {#send-attachment}

1. Write the mail as usual. It then waits in the **[[mail_outbox]]**.
2. Open it there and click **[[mail_radio_send]]**.
3. hamterm tells you the approximate airtime. Click **[[mail_radio_send_now]]** to release it.

hamterm packs several files into one ZIP file, because over radio the mailbox accepts only one per mail.

The times given always apply to 1200 baud. On a faster link it takes correspondingly less.

## Differences between mailboxes

| | OpenBCM | BPQMail and FBB |
|---|---|---|
| Test status | has run with a real mailbox | checked against simulated mailboxes only |
| First sync | unread mails in full, read ones as titles | only the last 100 numbers of the mailbox |
| Language of the mailbox | any | with FBB only German and English |

## Common problems

- **Nothing moves on:** Look at the “Mail” tab in the terminal. It shows what the mailbox is waiting for.
- **The sync does not start by itself:** If TCP is also switched on and reachable, radio stays unused. This is intended.
- **Boards are missing with FBB:** Your account probably has a filter set. `LC *` in the mailbox removes it.
- **A mail cannot be deleted over radio:** hamterm does not know its number in the mailbox. Delete it in the terminal or sync once over TCP.

If it keeps failing, switch on the recording under **[[nav_settings]] › [[set_program]] › [[set_diagnostics]]** and repeat the sync. Pass the recording on only to someone you trust: it can contain passwords and the text of your mails.
