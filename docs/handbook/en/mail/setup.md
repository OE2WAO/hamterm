# Setting up mail

You need a user account at a mailbox, your **home BBS**. There are two ways to reach it. One is enough, but you can set up both.

| Way | Requirement | Suitable for |
|---|---|---|
| **[[ml_tcp_title]]** | access to HAMNET and a mailbox with POP3, SMTP and NNTP, for example OpenBCM | everything, including large boards and attachments |
| **[[ml_radio_title]]** | a [port](../ports/) that is set up and reaches the mailbox | personal mails and selected posts |

Open **[[nav_settings]] › [[set_mail]] › [[set_nav_mailboxes]]**. If you have several callsigns, choose the right one at the top first.

![Settings for mail](/shots/en/mail-setup.png)

## [[ml_common]] {#common}

You can usually leave everything empty here.

| Field | Meaning |
|---|---|
| [[ml_user]] | Name of your account. Empty means: your callsign without SSID. |
| [[ml_home_bbs]] | Callsign of your home BBS. If empty, hamterm derives it from the host. Enter it if the host is an IP address or you use radio only. |
| [[ml_charset]] | Character set for umlauts and accents. If they are shown wrongly, try another one. |

## Over TCP (HAMNET) {#tcp}

### Step 1: set a password in the mailbox

Access over TCP has a password of its own. Connect to the mailbox in the [terminal](../terminal/connections) and, with OpenBCM, enter:

```
A TTYPW yourpassword
```

With other mailbox software, ask the sysop.

::: warning Use a separate password
The password travels through HAMNET in plain text, and over radio too when you set it. Do not use one that you have anywhere else.
:::

### Step 2: enter the access data

1. Enter the name or address of the mailbox in **[[ml_host]]**.
2. Leave the ports as they are: 8110, 8025 and 8119 suit OpenBCM. Change them only if the sysop gives you others.
3. Enter the password in **[[ml_password]]** and click **[[ml_pw_save]]**.
4. Click **[[ml_check]]**. If it works, you see how many mails are in your mailbox.
5. Switch on **[[ml_tcp_switch]]**.

**[[ml_interval]]** sets how often hamterm checks: 5 to 1440 minutes, 15 by default. With 0 you sync by hand only.

The password is kept in the password store of your system, not in the settings. If you change the user, you have to enter it again.

## Over radio {#radio}

::: info Test status
With OpenBCM, syncing over radio has run with a real mailbox. With BPQMail and FBB it has so far only been checked against simulated mailboxes.
:::

1. Choose the **[[ml_radio_port]]**. It must be assigned to your callsign.
2. Enter the callsign of the mailbox with its SSID in **[[ml_radio_box]]**, for example `OE0XBB-8`.
3. If you cannot reach it directly, enter the way in **[[ml_radio_via]]**. It is written as in the terminal, see [Digipeaters and nodes](../terminal/connections#path).
4. Leave **[[ml_radio_type]]** at **[[ml_type_auto]]**. hamterm recognises OpenBCM, BPQMail and FBB by their greeting.
5. If the mailbox requires a login, choose the method in **[[ml_radio_login]]** and save the password:
   - **[[lg_m_password]]**: The mailbox asks for a password.
   - **[[lg_m_numbers]]**: The mailbox names numbers, and hamterm answers with the matching characters of the password. This way the whole password never goes over the air.
6. Switch on **[[ml_radio_switch]]**.

| Field | Meaning |
|---|---|
| [[ml_radio_interval]] | 0 for by hand only, otherwise at least 10, 30 by default. Think of the other stations on the frequency. |
| [[ml_radio_titles]] | This many new titles are fetched when a board is read for the first time: 10 to 200, 30 by default. |

If BPQMail or FBB asks for your name and location on the first visit, hamterm answers with your details from **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**. If they are missing there, the sync stops with a note.

## Common problems

- **The login over TCP fails:** Did you really set `A TTYPW` in the mailbox? The password for logging in over radio is a different one.
- **The mailbox cannot be reached over TCP:** Is there a connection to HAMNET? Are host and ports correct?
- **The mailbox is locked:** Another mail program is logged in with the same account. Close it.
- **“[[ml_radio_port_none]]”:** Assign a port to your callsign under **[[set_nav_callsign]]**.
- **No connection over radio:** Try it in the terminal with the same callsign and path. If it does not work there either, mail is not the cause.
