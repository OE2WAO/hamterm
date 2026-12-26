# Troubleshooting ports

Find the symptom that matches. All error messages of the form are listed in the lower part.

::: tip The monitor shows where it is stuck
Open the **[[nav_monitor]]**. If you see packets from others, reception works. If you only see your own, the return path is missing.
:::

## The port does not turn green {#not-ready}

Point at the port in the title bar with the mouse to see the exact reason.

| Message | Cause | Remedy |
|---|---|---|
| UDP port is in use | Another program is using it, or hamterm is running twice | Close the other program, then **[[port_retry]]** |
| Remote station cannot be resolved (AXUDP) | Wrong name, network or VPN was not up yet at start, or the address is IPv6 | Check the network and address (IPv4 only), then **[[port_retry]]**. hamterm does not try again by itself here. |
| Connection to the TNC failed | Direwolf is not running, wrong address, or firewall | Start Direwolf, check the address and port 8001 |
| Device not found | Cable, driver, or the serial port has a different number | Switch on the device, **[[po_rescan]]**, select it again |
| Device is in use | Another program or a second port | Close it there, then **[[port_reconnect]]** |
| Device cannot be opened (Linux) | Missing permission | [[po_hint_linux]] |
| Audio device not found | Sound card unplugged or renamed | Plug it in, select it again in the form |
| PTT cannot be switched | Wrong serial port, or in use | See [PTT](./ptt) |
| Sample rate is not sufficient for FSK | Sound card is set too slow | Choose 48,000 Hz in the operating system |
| [[port_base_off]] | Additional modem without its base port | Switch on the base port |

If you see "[[port_base_missing]]" or "[[port_base_not_soundcard]]", choose a different **[[po_md_base]]** in the form of the additional modem.

## Nothing is received {#nothing-received}

**AXUDP**
1. Has the sysop entered your IP address and your local UDP port?
2. Does the firewall let hamterm through? Does the router forward the port?
3. Is **[[po_keepalive]]** switched on?

**KISS**
1. Does the TNC or Direwolf itself show reception? If not, the radio or the audio is the problem.
2. Is the TNC in KISS mode? Check the **[[po_init]]**.
3. Are **[[po_baud]]** and **[[po_channel]]** correct?

**Sound card**
1. Does the **[[po_sc_level]]** meter move? If not, the wrong input is selected.
2. Is the level between −20 and −6 dBFS?
3. Does **[[po_sc_dcd]]** light up on a signal? If not, the mode or speed does not match.
4. Are the audio enhancements of the operating system switched off? See [Sound card](./soundcard).

## The transmitter does not switch on {#no-ptt}

1. Is your callsign ticked under **[[po_calls]]**?
2. Is the channel constantly busy? hamterm waits until it is free.
3. Sound card: check [PTT](./ptt), its type and serial port.
4. KISS over TCP: the other program, for example Direwolf, keys the PTT.

## The transmitter switches on, but nobody answers {#no-answer}

1. Are the frequency, callsign and SSID of the remote station correct?
2. Is the **[[po_sc_tx_level]]** too high? This is the most common cause. Lower it and try again.
3. Raise **[[po_tnc_txdelay]]** to 400 or 500 ms.
4. Do both sides use the same mode and speed?
5. Listen with a second receiver to check whether any audio is transmitted at all.

## The connection works but is sluggish {#slow}

1. Lower **[[po_paclen]]** to 128 or 64.
2. Lower **[[po_maxframe]]** to 1 or 2.
3. Check whether **[[po_radio_baud]]** matches the radio link.
4. Raise **[[po_tnc_txdelay]]** in steps of 50 ms.

What the values do is explained under [Parameters](./parameters).

## The transmitter stays on {#stuck-ptt}

1. Switch off the radio immediately.
2. Enable the transmit timeout (TOT) on the radio.
3. Check the PTT type, see [PTT](./ptt).

If hamterm ends unexpectedly, what happens depends on the PTT type:

- **CI-V:** the radio receives no command to stop and may keep transmitting. Pulling the plug does not help here, because the radio is waiting for that command.
- **CM108/CM119:** the transmitter stays on until the USB plug is pulled.

## Messages in the form {#messages}

These messages appear when you save. The port is only saved once everything is correct. In place of the words in curly brackets, hamterm shows the name or value, for example the name of the other port instead of {name}.

### All connection types

| Message | Remedy |
|---|---|
| [[po_err_name]] | Every port needs a name. |
| [[po_err_paclen]] | Default: 256 |
| [[po_err_maxframe]] | Default: 4 |
| [[po_err_n2]] | Default: 10 |
| [[po_err_t1]] | Reset with **[[po_defaults]]**. |
| [[po_err_t3]] | Default: 180000 |
| [[po_err_tnc]] | The defaults are listed under [Parameters](./parameters#tnc). |

### Network (AXUDP, KISS over TCP)

| Message | Remedy |
|---|---|
| [[po_err_host]] | Enter the address of the remote station or of the computer running Direwolf. |
| [[po_err_host_invalid]] | Enter only the address, without `http://` and without a port number. |
| [[po_err_host_ipv4]] | IPv6 addresses only work with KISS over TCP and the external modem. |
| [[po_err_remote]] | The sysop of the remote station tells you the value. |
| [[po_err_local]] | If nothing was agreed, use the same value as for the target. |
| [[po_err_dup_local]] | Choose a different local port or switch off the other port. |
| [[po_err_tcp_port]] | 8001 for Direwolf. |
| [[po_err_channel]] | Usually 0. |
| [[po_err_dup_tcp]] | For a second channel, enter a different channel number. |

### Serial port

| Message | Remedy |
|---|---|
| [[po_err_device]] | Plug in the device and click **[[po_rescan]]**. |
| [[po_err_dup_device]] | Switch off the other port or choose a different device there. |
| [[po_err_baud]] | Usually 9600, for CI-V 115200. |
| [[po_err_init_lines]] | Enter the commands of your TNC, see [serial KISS](./kiss-serial). |

### Sound card and PTT

| Message | Remedy |
|---|---|
| [[po_sc_err_input]] | Choose the radio's audio device. |
| [[po_sc_err_output]] | Choose the radio's audio device. |
| [[po_sc_err_level]] | Start with 30 %. |
| [[po_sc_err_ptt_device]] | To adjust reception first, choose **[[po_sc_ptt_none]]** for now. |
| [[po_sc_err_civ_addr]] | You find the address in the CI-V menu of the radio. |
| [[po_sc_err_dup_input]] | For a second mode, create an [additional modem](./modems#second). |
| [[po_sc_err_dup_output]] | Likewise. |
| [[po_sc_err_dup_ptt]] | Each PTT belongs to exactly one port. |

### Modes and additional modems

| Message | Remedy |
|---|---|
| [[po_md_err_base]] | First create a port with a sound card. |
| [[po_md_err_baud]] | Choose a value from the list. |
| [[po_md_err_fsk_baud]] | Choose 9600 at most. |
| [[po_md_err_tones]] | For 1200 baud: centre 1700, shift 1000. |
| [[po_md_err_dup]] | Choose a different mode or speed. |
| [[po_md_err_base_used]] | First change or delete the additional modem. |

### External modem

| Message | Remedy |
|---|---|
| [[po_em_err_port]] | ARDOP 8515, VARA 8300. |
| [[po_em_err_attempts]] | Default: 5 |
| [[po_em_err_dup]] | Each modem belongs to exactly one port. For a second modem, choose a command port at least 2 higher. |

## None of this helps?

Report the problem on [GitHub](https://github.com/OE2WAO/hamterm/issues), in English or German. Please include the connection type, radio, operating system and the exact text of the message.
