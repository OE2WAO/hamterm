# Boards

Boards are public areas of a mailbox, much like a notice board. The posts are passed on between mailboxes, and everyone can read them.

## Subscribing to a board

1. Click **[[mail_manage_boards]]** at the bottom left.
2. In **[[mg_max_age]]**, set how far back the first fetch goes. The default is 30 days.
3. Find the board and switch it on.

![Manage boards](/shots/en/mail-boards.png)

hamterm fetches the list over TCP. If you have radio only, enter the name in **[[mg_manual]]** exactly as the mailbox shows it and click **[[mg_manual_add]]**.

Subscribe only to what you really read. Over radio, every board costs airtime. If you switch it off again, hamterm fetches nothing new.

## Reading

Click the board on the left. At first you see only the titles; hamterm fetches the text when you open a post.

- **[[mail_load_older]]** fetches more titles from the past.
- A line such as “12 titles not fetched – load” marks a gap. A click closes it.
- **[[mail_board_full]]** in the right-click menu fetches all titles of the board. Over radio, hamterm first shows roughly how long this takes.

Deleting removes a post only on your computer.

## Writing a post

::: warning Public
A post can be read by everyone and is distributed widely. You cannot take it back.
:::

::: info Test status
Sending posts has not yet been confirmed with a real mailbox. After your first post, check in the mailbox that it arrived correctly.
:::

1. Open the board and click **[[mail_new_post]]**. To answer, use **[[mail_reply_board]]** in the open post.
2. Check **[[mail_board]]** and **[[mail_dist]]**.
3. Write subject and text and click **[[mail_send]]**.

The **distribution** decides how far the post travels. Choose it as small as makes sense:

| Distribution | Range |
|---|---|
| `OE` | Austria |
| `DL` | Germany |
| `EU` | Europe |
| `WW` | worldwide |

hamterm suggests the distribution you last used in this board, otherwise `OE`. The sysop of your mailbox knows which others exist in your area.

**[[mail_reply_personal]]** writes only to the author, not to the board.
