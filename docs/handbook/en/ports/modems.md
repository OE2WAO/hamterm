# Modes and additional modems

This page applies to [sound card ports](./soundcard). Here you set **how** data is transmitted. Both sides of a connection must use the same mode at the same speed.

## Which setting?

| Operation | [[po_md_mode]] | [[po_md_baud]] | Connection to the radio |
|---|---|---|---|
| VHF/UHF, usual packet operation and APRS | [[po_md_mode_afsk]] | 1200 | microphone/speaker, data socket or USB |
| HF | [[po_md_mode_afsk]] | 300 | single sideband with data mode |
| VHF/UHF, fast access points | [[po_md_mode_fsk]] | 9600 | 9600 data connector only |
| Your own links | either | 2400, 4800 or [[po_md_baud_other]] | as agreed |

::: warning 9600 baud needs the right connector
FSK at 9600 baud does not work through microphone and speaker because their filters distort the signal. Use the data socket and set the radio to 9600.
:::

## The fields

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_md_mode]] | Two tones (AFSK) or direct frequency shift keying (FSK) | [[po_md_mode_afsk]] | |
| [[po_md_baud]] | Speed on the air | 1200 | 300, 1200, 2400, 4800, 9600 |
| [[po_md_baud_value]] | appears with "[[po_md_baud_other]]" | | 50 to 19200, for FSK at most 9600 |
| [[po_md_mid]] | AFSK only: midpoint between the two tones | 1700 | tones 100 to 6000 Hz |
| [[po_md_shift]] | AFSK only: distance between the two tones | 1000, at 300 baud 200 | tones 100 to 6000 Hz |
| [[po_md_scrambler]] | FSK only. [[po_md_scrambler_d]] | on | on, off |
| [[po_md_fx25]] | see below | [[po_md_fx25_off]] | off, 16, 32, 64 |

At 300 and 1200 baud, hamterm fills in the usual tones itself. The result is shown below the fields: "[[po_md_tones]]", so 1200 Hz and 2200 Hz at 1200 baud. There is no fixed standard for other speeds, hence the note: [[po_md_hint_tones]]

## [[po_md_fx25]] {#fx25}

FX.25 adds check data to every packet. The receiver can use it to repair individual errors instead of requesting the packet again. This helps on weak or disturbed links.

> [[po_md_fx25_d]]

| Choice | [[po_paclen]]: at most | When? |
|---|---|---|
| [[po_md_fx25_off]] | 256 | good link, or remote station without FX.25 |
| 16 check bytes | 200 | slight interference |
| 32 check bytes | 180 | moderate interference |
| 64 check bytes | 150 | strong interference |

The list also shows the effect: "[[po_md_fx25_on]]". If the packet length is too large, hamterm warns you:

> [[po_md_fx25_paclen]]

You change the packet length under [Parameters](./parameters#ax25).

## Additional modem on the same sound card {#second}

With **[[po_kind_soundcard_modem]]**, hamterm listens and transmits on the same channel in a second mode, for example 1200 baud AFSK and 9600 baud FSK at the same time. Stations using either mode can then reach you without any switching.

![Form for an additional modem](/shots/en/form-modem.png)

1. First set up a sound card port completely. It is the **[[po_md_base]]**.
2. Create a new port, **[[po_kind]]**: **[[po_kind_soundcard_modem]]**.
3. Choose the first port under **[[po_md_base]]**. If it says "[[po_md_base_none]]", step 1 is missing.
4. Set the mode, speed and transmit level and click **[[po_add]]**.

> [[po_md_hint]]

In practice this means:

- Every modem has its own **[[po_sc_tx_level]]** and its own TX delay and TX tail. [[po_md_tnc_hint]]
- If you switch off the base port, the additional modem is off as well. hamterm then shows "[[port_base_off]]".
- If you change the device, PTT or mode of one of the ports, all modems on this sound card restart. Levels and times apply [without a restart](./parameters#live).
- The base port can only be deleted once no additional modem depends on it.

At the same slider position, FSK sounds quieter than AFSK. Set the level separately for each modem.

## What has been tested?

- 1200 baud on the IC-705 over USB
- 1200, 2400, 4800 and 9600 baud on another radio
- FX.25 in exchange with Direwolf using audio files, not on the air yet
