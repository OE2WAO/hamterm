# hamterm mode

When two hamterm stations connect, they switch to a mode of their own automatically. You do not have to set anything.

![Connection in hamterm mode](/shots/en/hamterm-mode.png)

## What it gives you

- **Writing and files at the same time:** you can keep writing while a file is running. Sending and receiving also work simultaneously.
- **Less airtime:** texts are packed before sending.
- **Resuming:** if a file transfer breaks off, it continues at the same point next time.
- **Signature:** you see whether you are really talking to the same station as last time.
- **Accented letters and emojis** always arrive correctly.

::: info Everything stays readable
Packing and signing hide nothing. The method is [openly documented](https://github.com/OE2WAO/hamterm-protokoll), any station can read along, and hamterm's monitor shows the text in plain form.
:::

::: warning State of testing
The mode has been checked over a simulated radio path, including losses. Reports from real paths are welcome, ideally as an [issue on GitHub](https://github.com/OE2WAO/hamterm/issues).
:::

## How to recognise it

- The callsign has a coloured background in the tab and in front of the input field.
- The history shows "[[sys_hmode_on]]".
- In the info column, **[[info_conn_mode]]** shows "[[info_conn_mode_active]]". Below it you also see how much the packing saves.

It works through nodes as well. If you connect onwards from there to another station, it ends and starts again with the new one, provided that station uses hamterm too.

## Is it the right station? {#signature}

Every hamterm station has its own key. The shield above the history shows what hamterm knows about the other station's key:

| Colour | Meaning | What to do? |
|---|---|---|
| green | [[info_sec_sig_confirmed]] | nothing |
| yellow | [[info_sec_sig_unconfirmed]] | normal the first time, check when you get the chance |
| red | [[info_sec_sig_disputed]] | check, see below |

**How to confirm a station:**

1. Click the shield.
2. Read the check code to each other, by phone or in person. Do not use the same connection, because that is exactly what you want to check.
3. If all eight groups match, click **[[kw_match]]**.

**Red** means that the callsign is using a different key than before. The reason is often harmless: a new computer, or a reinstallation without the old key. But someone else may also be using the callsign. Ask, and compare the check code. Then choose:

- **[[kw_add]]**: the station uses both computers.
- **[[kw_replace]]**: the old key is no longer valid.
- **[[kw_later]]**: do not decide yet

::: tip Back up your own key
If you use hamterm on two computers or reinstall it, take your key with you. Under **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]** you find buttons for exporting and importing next to **[[st_key]]**.
:::

## Fetching station data

**[[info_fetch]]** in the info column copies the name, location and other details the other station has entered about itself into your contacts.

In the same way, any hamterm station can fetch your details. Under **[[set_nav_callsign]]**, leave empty whatever nobody should see.

## Switching it off

**[[adv_hamterm]]** under **[[nav_settings]] › [[set_program]] › [[set_advanced]]** switches it off, even during a connection. You only need this if you want to send to a hamterm station with AutoBIN, DIDADIT or YAPP.

hamterm does not start the mode with stations entered as a mailbox in your contacts.

## Content protection for emergencies {#emergency}

For emergencies and disasters, hamterm can encrypt content such as patient data. This is off by default.

::: danger [[emg_legal_title]]
[[emg_legal_text]]
:::

**Enabling:** switch on **[[emg_enable]]** under **[[nav_settings]] › [[set_program]] › [[set_advanced]]** and confirm the notice. This has to be done at both ends. As long as it is switched on, "[[emcom_title]]" is shown at the top.

**Using it:**

1. In hamterm mode, click the padlock above the history.
2. Choose **[[enc_station]]** or a group key.
3. The other station clicks **[[enc_accept]]**. Without an answer the request ends after 60 seconds.

Protected lines are marked, and "protected" is then also shown in front of the input field. Clicking the padlock ends the protection. If it ends without any action from you, hamterm sends nothing until you confirm **[[enc_plain_confirm]]**.

If the other station's key is red, that is, disputed, there is no content protection.

**Group keys** are meant for emergency communication groups: whoever has the key can read the group's connections. Create it on the same page under **[[gk_title]]** and only pass it on in person.

## Common problems

| Message | Meaning |
|---|---|
| [[sys_hm_no_signature]] | The station used to identify itself with a signature, but not this time. Ask if you cannot explain it. |
| [[term_unverified]] | The check value of this line was wrong. Do not rely on its content. |
| [[tab_hm_ended_unverified]] | [[tab_hm_ended_unverified_tip]] |

**The mode does not switch on:** is it enabled at both ends? Has the station been entered as a mailbox in your contacts by mistake?
