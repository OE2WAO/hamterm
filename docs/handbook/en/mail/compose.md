# Writing and attachments

## Writing a mail

1. Click **[[mail_compose]]**.
2. Enter the recipient, see the table.
3. Enter **[[mail_subject]]** and text. The subject may have 80 characters at most.
4. Click **[[mail_send]]**.

![Writing a new mail](/shots/en/mail-compose.png)

| Recipient | Goes to |
|---|---|
| `OE0BBB` | the station OE0BBB at your home BBS |
| `OE0BBB @ OE0XBB` | OE0BBB, whose mailbox is OE0XBB |

If TCP is switched on, the mail leaves at once. Otherwise it waits in the **[[mail_outbox]]** for the next sync. Until then you can open, change or discard it there. Afterwards you find it under **[[mail_sent]]**.

**How long it takes:** The mail travels from mailbox to mailbox. Depending on the path this takes minutes or days, and there is no read receipt.

### Drafts

**[[mail_draft_save]]** puts the mail into **[[mail_drafts]]**, on your computer only. For attached files, hamterm remembers only where they are. If you move them, you have to attach them again.

### Signature

**[[mail_signature]]** puts your signature below the text, and the preview shows it right away. You change it under [Texts and remote commands](../terminal/texts).

## Attaching files {#attachments}

**[[mail_att_add]]** adds files, 1 MB at most in total. This works only for personal mails, not in boards.

Keep attachments small. The mail may have to cross several slow radio links: 50 KB take about a quarter of an hour at 1200 baud, on every single link. So reduce pictures in size first.

If only radio is switched on, a mail with an attachment does not leave by itself, see [Mail over radio](./radio#send-attachment).

### Receiving attachments

In the list, a paper clip marks mails with an attachment. In the open mail:

- **[[mail_att_save]]** puts the file into the download folder.
- **[[mail_att_save_as]]** asks for the location.
- **[[mail_att_preview]]** shows pictures directly.

Open programs and documents only if you trust the sender. hamterm does not check the content.

## 7plus {#sevenplus}

7plus splits a file into text parts that any mailbox can carry. It is the older method and useful if the recipient's program cannot read attachments.

**Sending:** Click **[[mail_7p_send]]**, choose the file and the recipient, then **[[mail_7p_queue]]**. The dialog shows beforehand how many mails this makes. Each part is a mail of its own. Every mailbox on the way must pass on 8-bit characters unchanged, otherwise the file is unusable.

**Receiving:** Open one of the parts. hamterm shows how many parts are already there. **[[mail_7p_collect]]** saves the file as soon as all of them are present.

## Content protection for emergencies

If it is enabled, **[[mail_enc_toggle]]** appears when you write. Requirements, use and the legal limits are described under [hamterm mode](../terminal/hamterm-mode#emergency). For mail, the following applies as well:

- To a station it works only if you have been connected to it in hamterm mode before. That is when hamterm learns its key.
- To a board it works only with a group key.
- Attachments are not possible.
- The callsigns of sender and recipient stay visible.

## Common problems

| Message | Meaning and remedy |
|---|---|
| [[mail_held_hint]] | The connection broke at the last moment. Look in the mailbox before you click **[[mail_send_anyway]]**, otherwise the mail arrives twice. |
| [[mail_wait_tcp]] | The mail has an attachment and TCP is not available. Open it, then you can release it for radio. |
| [[mail_long_lines]] | Some mailboxes and terminals cut off long lines. Insert line breaks yourself. |
