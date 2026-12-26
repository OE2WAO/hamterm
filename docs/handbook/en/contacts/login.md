# Logging in automatically

Many mailboxes and nodes ask for a password. hamterm can answer for you.

## Setup

1. Open the contact. The type must be **[[sv_kind_Mailbox]]** or **[[sv_kind_Digi]]**.
2. Find your callsign in the **[[lg_title]]** section. If you have several, each has its own login.
3. Choose the method, see below.
4. Enter the password.
5. Leave **[[lg_auto]]** switched on and click **[[sv_save]]**.

![Login in a contact](/shots/en/contacts-login.png)

| Method | When |
|---|---|
| [[lg_m_password]] | The station asks for the password. **It is sent over the air unencrypted, and anyone can read it.** |
| [[lg_m_numbers]] | The station sends numbers. hamterm answers with the characters at these positions in your password, hidden among others. The whole password is never sent. |

If you have the choice, use the number prompt. The operator of the station tells you which method applies and how to get a password.

The **[[lg_user]]** field usually stays empty.

## Viewing and changing passwords

hamterm stores passwords separately from the other contact details, in the protected password store. The eye shows a password. **[[lg_change]]** and **[[lg_remove]]** take effect only when you save.

## SysOp password

If you look after a station yourself, also enter the **[[lg_pw_sysop]]**. hamterm sends it only if you enter `sys` or `priv` and the station then asks for it.

## Mailbox behind a node {#node}

If you reach the mailbox over nodes, hamterm answers only if **every** node on the way is in your contacts as **[[sv_kind_Digi]]**. Otherwise a station along the way could pretend to be your mailbox and ask for the password.

Example: You connect to `OE0XBB-10` and from there on to `OE0XBB-8`. You then need two contacts:

| Contact | Type | Login |
|---|---|---|
| `OE0XBB-10` | [[sv_kind_Digi]] | none |
| `OE0XBB-8` | [[sv_kind_Mailbox]] | with password |

## hamterm does not answer?

- **You have already entered something.** As soon as you send a line yourself, hamterm leaves the login to you. After connecting, wait for the prompt.
- **The prompt came late.** hamterm waits 2 minutes.
- **Wrong callsign:** The login applies only to the callsign of yours under which it is entered.
- **A node is missing** from the contacts or has the wrong type, see above.
- **Too many attempts:** hamterm answers at most three times per connection. After that, log in by hand or connect again.
- **The other station called you.** On incoming connections hamterm never logs in automatically.
