# Frequently asked questions

The **?** at the top right of hamterm opens the handbook page for the current view. **[[nc_title]]**, **[[xfer_title]]** and the port form have one too. This needs internet access.

## Before you start

### Do I need a licence?

To transmit by radio you need an amateur radio licence and your own callsign. In many countries anyone may listen; the rules of your country apply. hamterm itself is free of charge, see [License and liability](./license).

### Do I need a TNC?

No. A [sound card](../ports/soundcard) connected to the radio is enough, and many newer radios have one built in. You can still use an existing TNC with KISS.

### Do I need internet access?

Not for radio connections. You need the internet or HAMNET only for certain things: loading maps, APRS over the network, and mailboxes and other stations that can only be reached there.

### Which programs can I connect to?

Any station that speaks Packet Radio using AX.25, whichever program runs there. If the other side also uses hamterm, [hamterm mode](../terminal/hamterm-mode) lets you do more.

## Connecting

### Nobody answers. Why?

Usually for one of these reasons:

1. **SSID:** `OE0XBB` and `OE0XBB-8` are different destinations.
2. **Mode:** Both sides must use the same speed and modulation.
3. **Frequency and volume:** Do you see other stations in the [monitor](../monitor/)? If not, reception is the problem.
4. **Transmitting:** Does the radio really transmit?

[Troubleshooting for ports](../ports/troubleshooting) guides you step by step.

### I am connected and do not know what to enter.

With mailboxes and nodes, `H` or `?` helps. You log off with `B` or `Q`.

### Why does everything take so long?

At 1200 baud, at most 150 characters per second get through, in practice often less than half of that. Acknowledgements and repeats also take time, and everyone on the frequency shares it. Keep it short, and send large files over HAMNET if you can.

### Can anyone read what I send?

Yes. Amateur radio is open, and encryption is normally not allowed. So do not send anything confidential and, if possible, no passwords in plain text, see [Logging in automatically](../contacts/login).

## Using hamterm

### How do I make the text larger?

Under **[[nav_settings]] › [[set_program]] › [[set_appearance]]**, see [Appearance](../settings/appearance).

### Which keyboard shortcuts are there?

- [In the terminal](../terminal/#keys)
- [On the APRS map](../aprs/map#keys)

### Can I use several callsigns?

Yes, each with its own SSIDs, ports and mails. See [Set up your callsign](../start/callsign).

### Can I start hamterm twice?

No, and you do not need to: several connections and ports run side by side in one window.

## Data and updates

### How do I get a new version?

From the [download page](https://github.com/OE2WAO/hamterm/releases). If you like, hamterm tells you when there is a new version, see [Updating](../start/installation#update). Simply install the new one over the old one; your data is kept.

### How do I take everything to a new computer?

With a backup, see [Backing up and moving](../settings/backup). Mails are moved together with the callsign.

### I have forgotten a password.

- **Password of a mailbox:** If hamterm has saved it, the eye in the [contact](../contacts/login) shows it. Otherwise ask the operator of the mailbox.
- **Password of a backup:** It cannot be recovered. Create a new backup while the old computer is still running.

## None of this helps?

If a word is unclear, look it up in the [glossary](./glossary). What hamterm cannot do yet, or what has not been tried with real equipment, is listed in the [known limitations](https://github.com/OE2WAO/hamterm/blob/main/docs/bekannte-einschraenkungen.md) (in German, rather technical).

Found an error? Here is how to [report it](../settings/diagnostics#report).
