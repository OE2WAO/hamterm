# Set up your callsign

On first start, hamterm opens the page for your callsign by itself. Later you find it under **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**.

![Setting up the callsign](/shots/en/callsign.png)

## Enter your callsign

1. Enter your callsign in **[[st_call]]**, **without** an SSID, for example `OE0AAA`.
2. If you like, fill in **[[st_name]]** and **[[st_loc]]**. hamterm uses the locator to calculate distance and bearing to other stations.
3. Click **[[st_save]]**.

You can leave the other fields empty and fill them in later.

## SSID and ports

An **SSID** is the number after the callsign, for example `OE0AAA-1`. It tells apart several stations or connections using the same callsign. Values from 0 to 15 are allowed.

Under **[[st_profiles]]** you define:

- **[[st_ssids]]**: which numbers hamterm may use. Tick one or more.
- **[[st_ports]]**: on which ports this callsign works. On first start the list is still empty, which is fine.

One configuration is almost always enough. More are useful if, for example, you want a different SSID on HAMNET than on VHF.

## Several callsigns

Use **[[st_add_call]]** to enter further callsigns, such as a club callsign. The configuration marked with ★ is preselected when you connect. You can change this with **[[st_make_default]]**.

Continue with [Ports & connection](../ports/), where you set up the way to other stations.
