# KISS over TCP (Direwolf)

With **[[po_kind_kiss_tcp]]**, hamterm uses a TNC that another program provides over the network. The usual choice is **Direwolf**, a software TNC for sound cards. It can run on the same computer or on another one, such as a Raspberry Pi next to the radio.

::: tip Do I need Direwolf?
Not necessarily. hamterm can also use a sound card [directly](./soundcard). Direwolf makes sense if it is already running, if several programs share the radio, or if the radio is connected to another computer.
:::

## Preparing Direwolf

Direwolf reads its settings from the file `direwolf.conf`. This is enough to start with:

```
ADEVICE USB
CHANNEL 0
MYCALL OE0AAA
MODEM 1200
PTT CM108
```

- `ADEVICE` names the sound card. On Windows, a unique part of the name is enough. On Linux, use for example `plughw:1,0`.
- `MYCALL` is your callsign.
- `PTT` depends on your circuit. The Direwolf manual lists the options.

Start Direwolf before hamterm. It offers KISS over TCP on port **8001** by default.

## Creating the port

![Form for KISS over TCP](/shots/en/form-kiss-tcp.png)

1. Choose **[[po_kind]]**: **[[po_kind_kiss_tcp]]** and enter a name.
2. Enter `127.0.0.1` in **[[po_tcp_host]]** if Direwolf runs on the same computer, otherwise the address of the other computer.
3. Leave **[[po_tcp_port]]** at 8001 and **[[po_channel]]** at 0.
4. Set **[[po_radio_baud]]** to the speed used on the air.
5. Click **[[po_add]]**. The port turns green as soon as Direwolf answers.

## The fields

| Field | Meaning | Default | Allowed |
|---|---|---|---|
| [[po_tcp_host]] | Computer on which Direwolf runs | 127.0.0.1 (this computer) | name, IPv4 or IPv6 |
| [[po_tcp_port]] | KISS port of Direwolf (not the AGW port 8000) | 8001 | 1 to 65535 |
| [[po_channel]] | Radio channel in Direwolf, called `CHANNEL` there | 0 | 0 to 15 |
| [[po_radio_baud]] | [[po_radio_baud_hint]] It does not change the speed in Direwolf. | 1200 | 1200, 9600 |
| [[po_tnc_device]] | [[po_tnc_device_d]] | on | see [Parameters](./parameters) |

**Several channels:** if your Direwolf has several channels, create one port per channel, with the same address and the respective channel number.

## Direwolf on another computer

1. Enter the address of that computer in **[[po_tcp_host]]**, for example `192.0.2.20`.
2. Open TCP port 8001 in its firewall for your own network.

::: danger No access protection
[[po_hint_remote]] Anyone who can reach the address can transmit with your radio. Never open the port to the internet.
:::

## If the connection drops

If you close Direwolf or the network fails, the port shows "[[port_reconnecting]]". hamterm tries again after 2 seconds, then at growing intervals of up to 30 seconds. **[[port_reconnect]]** in the port menu tries immediately.

## Common problems

- **The port does not turn green:** is Direwolf running? Is port 8001 correct?
- **The port is green, but nothing arrives:** does the Direwolf window show received packets? If not, the audio is the problem, not hamterm. If it does, check the channel.
- **Nothing is transmitted:** here Direwolf keys the PTT, not hamterm. Check the `PTT` line there.

::: info Test status
So far, KISS over TCP has been tested with simulated TNCs. Reports on using it with Direwolf are welcome, preferably as an [issue on GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
