# Parameters

The defaults suit most stations. Only change something here if you have a reason, and always **one value at a time**. That way you can see what helped.

## What should I change?

| Symptom | Value | Direction |
|---|---|---|
| The other station hears you but only understands some packets | [[po_tnc_txdelay]] | higher |
| You often transmit at the same time as others | [[po_tnc_persist]] | lower |
| The last packets arrive garbled at the other station | [[po_tnc_txtail]] | higher |
| Many retries on a poor link | [[po_paclen]] | lower |
| Many retries on a very busy channel | [[po_maxframe]] | lower |
| Accented letters look wrong at the other station | [[po_charset]] | see [character set](#charset) |

## [[po_tnc]] {#tnc}

They determine when and for how long the transmitter is switched on. They exist for KISS and sound card, not for AXUDP.

**With KISS**, **[[po_tnc_device]]** is switched on: [[po_tnc_device_d]] Only switch this off if hamterm should set the values. hamterm cannot read them back from the device. For your own values:

> [[po_tnc_hint]]

**With a sound card**, the values always apply, because hamterm is the TNC itself.

| Field | Meaning | Default | Effect |
|---|---|---|---|
| [[po_tnc_txdelay]] | Wait time from switching on the transmitter to the data | 300 | **higher:** safer if the transmitter or receiver switches slowly<br>**lower:** faster, but the start of packets may be lost |
| [[po_tnc_txtail]] | How long the transmitter stays on after the data | 10, sound card 50 | **higher:** the end of the packet is sent safely<br>**lower:** saves time |
| [[po_tnc_duplex]] | Transmits without waiting for a free channel | off | see warning |

Times range from 0 to 2550 ms. You will find **[[po_tnc_persist]]** and **[[po_tnc_slottime]]** further down under [[po_advanced]], see [Channel access](#access).

::: warning [[po_tnc_duplex]] only with separate frequencies
Only switch this on if you transmit on one frequency and receive on another. Otherwise you will transmit over other stations.
:::

**Finding a good TX delay:** start with 300 ms. If everything works, reduce it in steps of 50 ms until retries appear, then go back two steps.

If a Kenwood radio reports values when the port opens, the form shows them: "[[port_dev_title]]".

## [[po_radio_baud]]

This field exists for KISS. [[po_radio_baud_hint]] It does **not** change the TNC. The exception is the [Kenwood radios](./kenwood), where hamterm also uses it to set the speed on the radio.

## [[po_charset]] {#charset}

[[po_charset_hint]] Reception is not affected.

| Choice | When? |
|---|---|
| [[cs_Utf8]] | Default for new ports. For current programs, also for emojis and other scripts |
| [[cs_Windows1252]] | if accented letters appear as two wrong characters at the other station |
| [[cs_Cp437]] | older mailboxes and DOS programs |

## [[po_advanced]] {#ax25}

Expand the section at the end of the form. These values control how connections transfer data and make up for errors.

![Advanced settings](/shots/en/form-advanced.png)

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_paclen]] | Length of a packet. Short packets get through more easily on poor links, long ones are faster on good links. | 256 | 1 to 256 |
| [[po_maxframe]] | How many packets go out before hamterm waits for an acknowledgement | 4 | 1 to 7 |
| [[po_n2]] | How often hamterm retries without an answer before the connection counts as failed | 10 | from 1 |
| [[po_t1]] | Wait time for an acknowledgement until measurements are available | 3000 | between minimum and maximum |
| [[po_t1min]] | Shortest wait time | 1000 | from 1000 |
| [[po_t1max]] | Longest wait time | 30000 | up to 30000 |
| [[po_t3]] | After this much silence, hamterm asks whether the other station is still there | 180000 | from 10000 |

**[[po_defaults]]** restores the default values.

### Changing values during a connection {#live}

You do not have to disconnect to try out values: [[po_live_hint]]

| What you change | When it applies |
|---|---|
| Values in the table above | at once, also to connections in progress |
| Persistence, slot time, [[po_tnc_txdelay]], [[po_tnc_txtail]], [[po_sc_tx_level]] | from the next transmission |
| Device, PTT, address, modem including FX.25 | the port restarts and open connections end. hamterm warns you first |

There is one exception with KISS: if you switch **[[po_tnc_device]]** back on, the port restarts, because values that were sent cannot be taken back. Depending on the TNC, you then have to restart it yourself so that its own values apply again.

With an external modem this only applies to [[po_paclen]]; the other settings restart the port.

### Channel access: persistence and slot time {#access}

These two values exist for KISS and sound card ports. With KISS they are locked at first: [[po_access_device]]

Further modems of a sound card do not have these fields: [[po_access_base]]

> [[po_access_hint]]

| Field | Meaning | Default | Effect |
|---|---|---|---|
| [[po_tnc_persist]] | How readily hamterm transmits on a free channel | 63 | **higher:** transmits sooner, more collisions<br>**lower:** waits more often, more considerate |
| [[po_tnc_slottime]] | Pause before checking again whether it may transmit | 100 | **higher:** calmer<br>**lower:** reacts faster |

A value of 63 means: on a free channel, each check leads to a transmission with a probability of about 25 %. 255 means: at once.

| Use | Persistence | Slot time |
|---|---|---|
| APRS and access points with several stations | 63 | 100 ms |
| quiet channel, few stations | 128 | 50 to 100 ms |
| only you and one other station | 192 | 20 to 30 ms |

hamterm does not adjust these values by itself. With a high persistence on a shared channel, stations talk over each other more often, and every retry costs more time than you gain.

### hamterm handles most of it itself

- **Wait time T1:** hamterm measures how long replies take and keeps adjusting the wait time. The start value only applies to the first packets. With a sound card, the wait time pauses while the channel is busy; other stations' traffic extends it to about twice its length at most. It never exceeds 30 seconds.
- **Number of packets:** if packets are lost, hamterm sends fewer at once and then works its way back up to **MAXFRAME**.

### Recommendations

| Link | PACLEN | MAXFRAME |
|---|---|---|
| HAMNET (AXUDP) | 256 | 4 to 7 |
| 9600 baud, good link | 256 | 4 to 7 |
| 1200 baud, good link | 256 | 4 |
| 1200 baud, weak or very busy | 64 to 128 | 1 to 2 |
| 300 baud, HF | 32 to 64 | 1 to 2 |

These are guide values to try out.
