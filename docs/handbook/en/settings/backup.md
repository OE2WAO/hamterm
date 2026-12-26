# Backing up and moving

There are two ways to take your data with you:

| You want to … | Then use |
|---|---|
| protect yourself against data loss or move everything to a new computer | a [backup](#create) |
| move just one callsign, but including its mails | [exporting the callsign](#move) |

::: warning Mails are not in the backup
If you want to keep your mails too, export the callsign as well.
:::

## Creating a backup {#create}

1. Open **[[nav_settings]] › [[set_program]] › [[set_backup]]**.
2. It is best to leave all parts switched on.
3. Choose a password and repeat it.
4. Click **[[bk_create_btn]]** and choose where to save it, preferably not only on the same computer.

![Creating a backup](/shots/en/backup.png)

**Remember the password well.** Without it the backup cannot be opened, not even with the developer's help.

You can switch off **[[bk_protect]]**. The saved passwords are then missing from the backup. Your station key, however, is included without protection: anyone who has the file can pass themselves off as your station in hamterm mode.

## Restoring a backup {#restore}

1. Disconnect all connections.
2. Click **[[bk_pick]]** and choose the file ending in `.htbak`.
3. Enter the password and click **[[bk_inspect]]**.
4. Choose which parts to take over and click **[[bk_restore_btn]]**.

**The chosen parts are replaced, not added to.** If you restore old contacts, for example, those you have added since are gone.

Check the ports afterwards. On another computer, serial ports and sound cards often have different names.

### Changed your mind? {#undo}

Before every restore, hamterm backs up the current state. You find the five most recent ones at the very bottom under **[[bk_safety]]** and can restore them there.

## Moving a callsign {#move}

This moves a single callsign including its station key, logins, contacts, log and mails.

**On the old computer:**

1. Open **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]** and click **[[po_edit]]** next to the callsign.
2. Click **[[cm_export]]**.
3. Choose a password with at least 8 characters and save the file.

**On the new computer:**

1. Disconnect all connections. Then click **[[cm_import]]** on the same page and choose the file. On the first start this works without entering a callsign first.
2. Enter the password and click **[[cm_import_check]]**. hamterm shows what the file contains.
3. Click **[[cm_do_import]]**.
4. Assign ports to the callsign with **[[cm_assign_ports]]**. The ports themselves are not in the file.

::: danger Does the callsign already exist there?
Then the button **[[cm_replace]]** appears instead of [[cm_do_import]]. It deletes the mails, log entries and logins this callsign has on the new computer. The mails are not included in the automatic backup either.
:::
