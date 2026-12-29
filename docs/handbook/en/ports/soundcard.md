# Sound card

With the connection type **[[po_kind_soundcard]]**, hamterm is the TNC itself. It generates and decodes the tones, and the radio transmits them. You need neither a TNC nor any other program.

> [[po_sc_hint]]

## How it all fits together

![Computer and radio are linked by receive audio, transmit audio and PTT](/diagrams/soundcard-en.svg)

Three paths have to work: the **audio from the radio** to the computer, the **audio to the radio**, and the **PTT** that switches on the transmitter. Set them up in this order.

## What you need

One of these options:

- **Radio with a built-in USB sound card**, for example the IC-705. One USB cable is enough for audio and PTT.
- **USB radio interface** with sound card and PTT, for example with a CM108 chip or an AIOC cable.
- **Ordinary USB sound card** with cables to the data connector of the radio, plus a PTT circuit on a serial port.

## Step 1: Create the port

![Form for the sound card](/shots/en/form-soundcard.png)

1. Choose **[[po_kind]]**: **[[po_kind_soundcard]]** and enter a name.
2. Under **[[po_sc_input]]**, choose the audio device that **receives** from the radio. For radios with USB it is often called "USB Audio CODEC". If you plug it in only now, it appears by itself after a few seconds; otherwise use **[[po_rescan]]**.
3. Under **[[po_sc_output]]**, choose the audio device that **sends** to the radio, usually with the same name.
4. Leave **[[po_md_mode]]** at **[[po_md_mode_afsk]]** and **[[po_md_baud]]** at 1200. This is the most common setting on VHF/UHF.
5. For now, set **[[po_sc_ptt]]** to **[[po_sc_ptt_none]]**. This lets you adjust reception without transmitting anything.
6. Click **[[po_add]]**.

If the list says "[[po_sc_none_found]]", no audio device is connected or the operating system does not recognise it.

If you plug a USB sound card into another socket or a hub, Windows often gives it a new name. Choose both devices again in that case.

If hamterm reports that the device is busy, another program is using it. Even an open sound settings window is enough.

::: warning Switch off VOX on the radio
If VOX is enabled on the radio, it transmits as soon as there is audio, even without PTT.
:::

## Step 2: Adjust reception

1. Tune the radio to a frequency with packet activity.
2. Open the port with **[[po_edit]]**. The **[[po_sc_level]]** meter moves. (If it is missing: "[[po_sc_level_hint]]")
3. Wait for a signal and adjust the volume. [[po_sc_level_help]]
4. Open the **[[nav_monitor]]**: received packets appear there with their callsigns.

![Level meter in the green range](/shots/en/level.png)

| Reading during reception | Meaning | Remedy |
|---|---|---|
| below −30 dBFS | too quiet | raise the volume on the radio or the recording level in the operating system |
| −20 to −6 dBFS | correct | leave it as it is |
| above −6 dBFS | too loud, the audio is distorted | lower the volume |

The **[[po_sc_dcd]]** dot lights up when hamterm detects a data signal: "[[po_sc_dcd_title]]". While it is lit, hamterm holds back its transmission. While hamterm itself is transmitting, **[[po_sc_tx]]** appears.

::: tip Squelch
An open squelch does not bother hamterm: noise alone does not count as a busy channel. With the squelch open, you also do not lose the start of any packets.
:::

### Switch off audio processing

The operating system must not alter the audio. On Windows:

1. Open the sound settings and the properties of the recording device.
2. Switch off all **audio enhancements**, including noise suppression and automatic gain.
3. Do the same for the playback device.
4. Do not use the radio's audio device as the default device. Otherwise you will transmit Windows sounds.

## Step 3: Set up PTT

Now choose how hamterm switches on the transmitter. There is a [separate guide](./ptt) for this.

## Step 4: Adjust the transmit level

1. Start with a **[[po_sc_tx_level]]** of 30 % and low transmit power.
2. Make a connection and listen with a second receiver.
3. Raise the level until other stations hear you reliably. If the audio sounds distorted or much louder than other stations, go back.

[[po_sc_tx_level_hint]] A level that is **too high** is the most common reason for not being heard: the transmitter limits, and the tones become unreadable.

After **[[po_save]]**, the new value applies from the next transmission. Open connections stay up.

## The fields

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_sc_input]] | Audio device for receiving | empty | a different one for each port |
| [[po_sc_output]] | Audio device for transmitting | empty | a different one for each port |
| [[po_sc_channel]] | Which channel of a stereo input is used: [[po_sc_ch_mono]], [[po_sc_ch_left]] or [[po_sc_ch_right]]. Only change it if the interface delivers the audio on one side. | [[po_sc_ch_mono]] | see meaning |
| [[po_sc_tx_level]] | Volume of the transmit audio | 50 % | 0 to 100 % |
| [[po_sc_ptt]] | see [PTT](./ptt) | [[po_sc_ptt_rts]] | five types |
| [[po_md_mode]], [[po_md_baud]] and others | see [Modes and additional modems](./modems) | AFSK, 1200 | |
| [[po_tnc]] | see [Parameters](./parameters). [[po_sc_tnc_hint]] | | |

## Example: IC-705 over USB

hamterm has been tested with this radio at 1200 baud.

1. Connect the IC-705 by USB and install the Icom USB driver if necessary.
2. Select **FM-D** (FM with data mode) on the radio.
3. In hamterm, choose "USB Audio CODEC" for input and output.
4. Set **[[po_sc_ptt]]** to **[[po_sc_ptt_civ]]**, address `A4`, see [PTT](./ptt#civ).
5. Levels on the radio: in the menu `SET › Connectors`, use "ACC/USB AF Output Level" for receiving and "USB MOD Level" for transmitting.

Speeds above 1200 baud have not worked with the IC-705 so far, probably because of its internal filters.

## Good to know

- **Same sample rate:** input and output must offer the same sample rate. Otherwise the port reports an error naming both. In that case, set both to 48,000 Hz in the operating system.
- **Two identical sound cards** with the same name cannot be told apart by hamterm.
- **Transmit time:** one transmission lasts at most 20 seconds, then hamterm switches off the transmitter.
- **Raspberry Pi and 32-bit PC:** the sound card has not been tested on real hardware there yet.
