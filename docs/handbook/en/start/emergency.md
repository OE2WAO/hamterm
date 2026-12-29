# For emergencies

hamterm is also specifically designed for emergency communication: it is meant to carry information reliably when other means fail, and to be so familiar from everyday use that every step comes naturally in an emergency.

::: danger No substitute for an emergency call
If the telephone works, call the emergency services first, 112 in Europe. hamterm does not alert rescue services, and no message is guaranteed to arrive.
:::

## Prepare

What you set up now will not be missing later:

1. **A radio link without a network:** set up at least one [port](../ports/) that works directly over radio, and try it out. HAMNET only helps as long as its nodes have power.
2. **Other stations:** create [contacts](../contacts/) for the important stations, with port and path.
3. **Maps:** view your area in every zoom level you need. The map is then available [without a network](../aprs/sources) too.
4. **Your position:** enter it under [Setting up APRS](../aprs/setup#station). Without it, distance and direction are missing, and emergency beacons via NET do not raise an alert.
5. **Keys:** compare the [check code](../terminal/hamterm-mode#signature) in person beforehand. If you need [content protection](../terminal/hamterm-mode#emergency), enable it on every computer.
6. **Backup:** keep a [backup](../settings/backup) on a USB stick, together with the installer.
7. **Power:** plan for an outage of the computer and its power supply too, not just the radio.

This handbook is on the internet. Print the pages you would need in an emergency.

## Practise

- Send `!TESTALARM!` in the comment of your beacon or as a message. hamterm shows the others a **[[aprs_emg_test]]** in orange. Announce it beforehand and remove the keyword afterwards.
- Never use the real emergency sign for testing.
- Unplug the network cable once and work over radio only.
- Use hamterm in everyday life as well. What you do often will work under pressure.

## In an emergency

### You receive an emergency

1. hamterm opens the map and shows the [emergency message](../aprs/map#emergency). Choose **[[aprs_emg_ack]]** to stop the sound.
2. Copy the position with **[[aprs_emg_copy]]** and pass it on to the emergency services.
3. Ask with **[[aprs_emg_msg]]**: what happened, how many people, what help is needed?

Time, text and position are also in the [log](../contacts/log).

### You need help yourself

1. Try the emergency call and voice radio first.
2. If you reach nobody that way, choose the [emergency symbol](../aprs/setup#station) `\!` under **[[aps_symbol]]**, or write `!EMERGENCY!` and the most important facts in the comment.
3. Send the beacon at once and keep it running.
4. Once help has arrived, remove symbol and keyword. Other hamterm stations then see that the emergency is over.

### Passing on information

- Keep it short: who, what, where, when, what is needed.
- If it concerns everyone, send a [bulletin](../aprs/messages#bulletin-send). hamterm repeats it automatically, but nobody acknowledges it.
- Mark an assembly point, a hazard or the command post with an [object](../aprs/objects) on everyone's map.
- Watch for the [acknowledgement](../terminal/) and have important things read back.
- If a file transfer breaks off, start it again. With [DIDADIT, YAPP or in hamterm mode](../terminal/files#methods) it continues where it stopped.
