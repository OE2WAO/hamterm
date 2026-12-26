# Transferring files

You send files and pictures directly over an existing connection, to a mailbox or to another station. A file may be 10 MB at most.

::: warning State of testing
AutoBIN, DIDADIT and YAPP were built from the descriptions of these methods and checked against simulated stations. They have not yet been tried throughout with real mailboxes, TNT and LinPac. Try a small file first.
:::

## Sending a file

![Transfer file dialog](/shots/en/transfer.png)

1. Connect to the other station.
2. Get the other station ready to receive. What this takes is shown at the bottom of the dialog and in the [table](#methods).
3. Click the paper clip next to the input field.
4. Choose the **[[xfer_file]]**, the **[[xfer_method]]** and the **[[xfer_compression]]**.
5. Click **[[xfer_send]]**.

You can also drag a file onto the window or paste a picture with `Ctrl` + `V`. The dialog then opens by itself.

You see the progress above the input field, together with **[[xfer_abort]]**.

## Which method? {#methods}

| Method | Suitable for | First, at the other station | Resumes after an interruption |
|---|---|---|---|
| **[[xfer_proto_hamterm]]** | other hamterm stations in [hamterm mode](./hamterm-mode) | nothing | yes |
| **[[xfer_proto_autobin]]** | most mailboxes and terminals | the send command at the mailbox, for example `S OE0AAA Title` | no |
| **[[xfer_proto_didadit]]** | OpenBCM | `S …`; for reading, `ALTER BINMODE DIDADIT` once | yes |
| **[[xfer_proto_yapp]]** | LinPac, TNT, file area of OpenBCM | for example `:yapp` with LinPac or `FS YPUT name` with OpenBCM | yes |

If you do not know what the other station supports, start with **[[xfer_proto_autobin]]**.

In hamterm mode only **[[xfer_proto_hamterm]]** is available and the others are locked. Otherwise it is the other way round, and the dialog gives the reason.

## Compression

| [[xfer_compression]] | When |
|---|---|
| **[[xfer_c_none]]** | for files that are already packed, such as ZIP, JPG or PDF |
| **[[xfer_c_zip]]** | for everything else. The recipient gets a ZIP file. |
| **[[xfer_c_huffman]]** | only to TNT, LinPac, GP or hamterm, not to OpenBCM. Not possible with DIDADIT. |

hamterm marks the suitable choice with **[[xfer_suggested]]**.

## Pictures {#images}

With JPG and PNG you can reduce the picture before sending. By default, 640 pixels and medium quality are selected. The dialog immediately shows how large the picture will be and roughly how long it takes. **[[xfer_img_asis]]** sends the original.

A photo straight from a phone often has several megabytes, which takes hours at 1200 baud. Reduced, it is a matter of minutes.

## Receiving files

When the other station announces a file, hamterm accepts it by itself. It ends up in the folder `hamterm` in your download folder. Existing files are never overwritten, the new one gets a number. **[[xfer_open_folder]]** shows it to you.

You can change this under **[[nav_settings]] › [[set_terminal]] › [[set_transfer]]**:

- **[[tr_dir]]**: a different folder
- **[[tr_autobin]]**: if this is off, everything appears as text only.

::: warning Be careful with files from others
Only open programs and documents if you trust the sender. hamterm does not check the content and opens nothing by itself.
:::

### 7plus

Some mailboxes distribute files as 7plus text in several parts. Simply read the parts one after the other, for example with `R 123`. hamterm collects them and puts the file together as soon as all of them are there.

## Common problems

- **The transfer waits and stops after 2 minutes:** the other station was not ready to receive or does not support the method. Check the command from the [table](#methods).
- **The mailbox does not respond after you cancelled AutoBIN:** it is still waiting for the rest of the file. Disconnect and connect again.
- **No text arrives for a while after cancelling:** the other station is still sending data, which hamterm discards. Disconnecting is quicker.
- **[[xfer_res_crc_bad]]:** ask for the file to be sent again.
- **Reception broke off half-way:** ask for the same file to be sent again. With DIDADIT, YAPP and in hamterm mode it continues at the same point. **[[xfer_discard]]** deletes the remainder if you no longer need it.
