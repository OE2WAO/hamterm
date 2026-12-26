# External modem (ARDOP, VARA)

With **[[po_kind_ext_modem]]**, hamterm controls a modem program that uses the sound card itself. The modem generates the tones, repeats whatever arrives damaged and adapts the speed to the link. You use the terminal, mail over radio and file transfer over it as usual.

::: info From version 0.9.8
Older versions do not have this port type.
:::

::: warning Not yet tried with a real modem
So far, this port type has only been tested with a simulated modem, not with real ARDOP or VARA and not on the air. Watch the first connections closely. Reports are welcome, preferably as an [issue on GitHub](https://github.com/OE2WAO/hamterm/issues).
:::

## Which modem?

| [[po_em_type]] | Use | Operating system | Cost |
|---|---|---|---|
| **ARDOP** | HF | Windows, Linux, Raspberry Pi | free (program [ardopcf](https://github.com/pflarue/ardop)) |
| **VARA HF** | HF | Windows, on Linux with wine | slower without a licence |
| **VARA FM** | VHF/UHF over FM | Windows, on Linux with wine | slower without a licence |

VARA is made by EA5HVK and available on the [developer's website](https://rosmodem.wordpress.com/). Development of ardopcf has been discontinued according to its project page, but the program is still available.

Both sides of a connection need the same modem. ARDOP and VARA understand neither each other nor ordinary packet radio.

## What is different from packet radio

- **One connection per port.** A second connection request is rejected.
- **No digipeaters.** You can only go further via nodes.
- **No beacons and no APRS** on this port.
- **Long transfers:** if no block gets through for two minutes on a very slow link, YAPP and DIDADIT abort.

## Setting up ARDOP

![Form for ARDOP](/shots/en/form-ardop.png)

### Step 1: Prepare ardopcf

1. Download ardopcf from the [download page](https://github.com/pflarue/ardop/releases/latest) and put it in a folder of its own.
2. Connect the radio and switch it on.
3. Start `ardopcf` once in a terminal. On Windows it shows a list of audio devices with numbers.
4. Note the numbers of your radio, first the one for capture, then the one for playback. On Linux you use names such as `plughw:1,0` instead.
5. Stop ardopcf with `Ctrl` + `C`.

### Step 2: Create the port

1. Choose **[[po_kind]]**: **[[po_kind_ext_modem]]** and enter a name.
2. Choose ARDOP under **[[po_em_type]]**. Host `127.0.0.1` and port 8515 are right if the modem runs on the same computer.
3. Set the **[[po_em_bandwidth]]**. 500 Hz is a good start.
4. Set **[[po_sc_ptt]]**, see [below](#ptt).
5. If hamterm should start the modem, enter the path to ardopcf in **[[po_em_program]]** and, for example, `{port} 1 1` in **[[po_em_args]]**. Replace the ones with your numbers from step 1.
6. Click **[[po_add]]** and confirm the question about the modem program.

::: tip Numbers can change
On Windows, the numbers of the audio devices change when you replug USB devices or switch the radio off and on. If the modem suddenly hears nothing, check them first.
:::

## Setting up VARA

![Form for VARA HF](/shots/en/form-vara.png)

### Step 1: Prepare VARA

1. Install VARA HF or VARA FM and start it once by hand.
2. In VARA, choose the audio devices of your radio and adjust the level.
3. Check in VARA which TCP port is set for commands. hamterm expects 8300.

### Step 2: Create the port

1. Choose **[[po_kind]]**: **[[po_kind_ext_modem]]** and enter a name.
2. Choose VARA HF or VARA FM under **[[po_em_type]]**.
3. Enter the value from VARA in **[[po_em_port]]**.
4. For VARA HF, set the **[[po_em_bandwidth]]**. VARA FM does not have this field; you set it in VARA instead.
5. Set **[[po_sc_ptt]]**, see [below](#ptt).
6. Click **[[po_add]]**.

> [[po_hint_ext_modem_vara]]

## PTT: modem or hamterm {#ptt}

> [[po_em_hint]]

| Who switches the transmitter? | Setting in hamterm | Setting in the modem |
|---|---|---|
| The modem | [[po_sc_ptt_none]] | RTS, CAT or whatever your radio needs |
| hamterm | RTS, DTR, CI-V or CM108 | no PTT |

New ports start with **[[po_sc_ptt_none]]**. The modem then has to switch the transmitter. If hamterm should do it, the page [PTT](./ptt) describes the individual types.

If hamterm switches the transmitter, it ends the transmission after 30 seconds at the latest. Switch on the transmit timeout (TOT) on the radio anyway: if the program ends unexpectedly, the transmitter may otherwise stay on.

## Letting hamterm start the modem {#program}

If a **[[po_em_program]]** is entered, hamterm starts it when the port opens and ends it when the port closes. If the modem is already running, hamterm uses it and leaves it running afterwards.

- **[[po_em_cmdline]]** shows what will be executed.
- If a path in the arguments contains spaces, put it in double quotes.
- For a new or changed program, hamterm asks for confirmation in a separate window. Only confirm what you entered yourself. Without confirmation, nothing is saved.
- After restoring a backup, you usually have to enter the program and arguments again. This way, somebody else's backup cannot start an unknown program.

| System | Modem | [[po_em_program]] | [[po_em_args]] |
|---|---|---|---|
| Windows | ARDOP | `C:\ardop\ardopcf.exe` | `{port} 1 1` |
| Linux | ARDOP | `/usr/local/bin/ardopcf` | `{port} plughw:1,0 plughw:1,0` |
| Windows | VARA | path to `VARA.exe` or `VARAFM.exe` | empty |
| Linux | VARA | `wine` | path to the exe file |

## Incoming connections {#incoming}

By default, the port does not accept calls. To change this, switch on **[[po_em_listen]]**. [[po_em_listen_d]] You find it under **[[nav_settings]] › [[set_station]] › [[set_incoming]]**.

You can be called on the SSIDs ticked for this port. Of these, the modem knows at most 11 with ARDOP and 5 with VARA.

## The fields

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_em_type]] | Modem program on both sides | ARDOP | ARDOP, VARA HF, VARA FM |
| [[po_em_host]] | Computer on which the modem runs | 127.0.0.1 (this computer) | name, IPv4 or IPv6 |
| [[po_em_port]] | TCP port for commands. The data port is always the next one: "[[po_em_data_port]]" | ARDOP 8515, VARA 8300 | 1 to 65534 |
| [[po_em_bandwidth]] | Maximum width of the signal. Wider is faster, but needs a better link and more room on the band. | ARDOP 500, VARA HF 2300 | ARDOP 200, 500, 1000, 2000; VARA HF 500, 2300, 2750 |
| [[po_em_attempts]] | ARDOP only: how often the modem calls the other station | 5 | 2 to 15 |
| [[po_em_listen]] | see [above](#incoming) | off | on, off |
| [[po_sc_ptt]] | see [above](#ptt) | [[po_sc_ptt_none]] | five types |
| [[po_em_program]] | [[po_em_program_d]] For VARA: [[po_em_program_d_vara]] | empty | up to 300 characters |
| [[po_em_args]] | [[po_em_args_d]] For VARA: [[po_em_args_d_vara]] | empty | up to 300 characters |

The [TNC parameters](./parameters#tnc) do not exist here because the modem handles them itself. Of the advanced values, only **[[po_paclen]]** remains.

::: warning Bandwidth and band plan
Keep to the bandwidth the band plan allows for your frequency. 2300 or 2750 Hz are not permitted everywhere on HF.
:::

## Modem on another computer

Enter its address in **[[po_em_host]]** and leave **[[po_em_program]]** empty, because hamterm only starts programs on its own computer. Open both ports in the firewall of the other computer, so 8515 and 8516 for ARDOP.

::: danger No access protection
Anyone who can reach the ports of the modem can transmit with your radio. Only use this on your own network and never open the ports to the internet.
:::

## Common problems

- **The modem program was not found:** the path in **[[po_em_program]]** is wrong.
- **The modem program was started but does not answer:** hamterm waits 15 seconds. For ARDOP, check that `{port}` is at the start of the arguments; for VARA, check that the same port is set there.
- **The port does not turn green, with no program entered:** is the modem running? Are the address and port correct?
- **The modem transmits, the radio does not:** PTT is not set on either side, see [PTT](#ptt).
- **Nobody can call you:** is **[[po_em_listen]]** switched on, and does the rule under **[[set_incoming]]** allow calls?
- **Disconnecting takes time:** hamterm waits until the modem has sent everything. If you disconnect a second time, the connection ends immediately.
