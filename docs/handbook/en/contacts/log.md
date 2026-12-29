# Log

The **[[nav_log]]** contains every connection, and every attempt too. hamterm keeps it by itself.

![Log with several connections](/shots/en/log.png)

Active connections are at the top, followed by the most recent ones.

## The columns

| Column | Meaning |
|---|---|
| [[log_th_start]] | time of the connection attempt |
| [[log_th_dur]] | time you were actually connected |
| [[log_th_peer]] | After a `›` come the stations you went on to over a node. |
| [[log_th_dir]] | Outgoing: you called. Incoming: you were called. |
| [[log_th_traffic]] | amount of data received and sent |
| [[log_th_end]] | why the connection ended |

### How did the connection end?

| Display | Meaning |
|---|---|
| [[log_running]] | The connection is still active. |
| [[log_end_Local]] | You disconnected. |
| [[log_end_Remote]] | The other station disconnected. |
| [[log_end_Timeout]] | No more answers came, for example because the station cannot be heard. |
| [[log_end_Refused]] | The station did not accept your call. |
| [[log_end_Rejected]] | hamterm turned a call away. You set who may call you under [Incoming connections](../terminal/incoming). |
| [[log_end_Aborted]] | You cancelled before the connection was made. |
| [[log_end_Shutdown]] | hamterm was closed. |

A line with a red background and **[[log_end_Emergency]]** is not a connection but an [emergency](../aprs/map#emergency) received over APRS. A **[[log_end_TestAlarm]]** is orange. Text and position are shown below the callsign. A click shows the place on the map.

**[[log_end_Bulletin]]** is the first transmission of [your own bulletin](../aprs/messages#bulletin-send), with address and text.

**[[log_end_Object]]** and **[[log_end_ObjectRemoved]]** belong to your [APRS objects](../aprs/objects). A click shows the place on the map.

## Searching and filtering

When you open the log, you see the last 30 days. At the top you change the period, the direction and your own callsign.

Part of the callsign is enough in the search field:

- `OE0XBB` finds all SSIDs, even if you reached the station only over a node.
- `OE0XBB-8` finds only exactly this SSID.

hamterm shows at most 500 entries at once. To find older ones, search for the callsign and choose **[[log_allt]]**.

Clicking a line opens the station's contact. If there is none yet, you can add it right away.

## Not recording connections

Would you rather keep a callsign out of the log, for example for testing? Under **[[nav_settings]] › [[set_station]]**, switch on **[[st_nolog]]** for the callsign. These connections then also do not count for “[[info_last]]” in the info column. What is already in the log stays.

## Backing up

If you wish, the log is part of the backup under **[[nav_settings]] › [[set_backup]]**.
