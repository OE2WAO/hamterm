# Placing objects {#objects}

An object is a marker everyone sees on their APRS map: an assembly point, a hazard, a repeater. You place it, hamterm sends and repeats it.

![Placing an object: position on the map, preview in the form](/shots/en/aprs-object.png)

::: danger Not a replacement for an emergency call
Nobody acknowledges an object, so you do not know whether anyone has seen it. In danger, call the emergency services, and contact stations directly.
:::

## Placing an object

1. Under **[[aprs_tab_stations]]**, click **+ [[aprs_obj_new]]**.
2. Choose a template. It fills in symbol and name, and you can change both. **[[aprs_obj_symbol]]** shows all symbols.
3. Click the map where the object should be. A dashed frame marks the spot, another click moves it. You can also type the position or take your location with **[[aprs_obj_own_pos]]**.
4. Add a short text if you like, at most 43 characters.
5. Check under **[[aprs_own_preview]]** what will be sent, then click **[[aprs_own_send]]**.

For an exercise, tick **[[aprs_obj_exercise]]**.

## The name

The name has at most 9 characters and is shared by everyone: if two stations send the same name, the later object overwrites the earlier one. That is why hamterm blocks names it knows from other stations. It cannot detect what it has not heard. An addition of your own such as `PLACE7` helps.

## How often and how long

| Setting | Use |
|---|---|
| **[[aprs_own_repeat_once]]** | short notice |
| **[[aprs_obj_repeat_min10]]** | incident and exercise |
| **[[aprs_obj_repeat_min30]]** | event lasting a day |
| **[[aprs_obj_repeat_always]]** | something permanent, such as a repeater |

**[[aprs_obj_kind_object]]** is the usual case. **[[aprs_obj_kind_item]]** suits permanent things and needs a name of at least 3 characters. The templates set both for you.

## Your objects

**[[aprs_obj_title]]** above the station list shows the next transmission and the remaining time. On the map they have a frame.

- **[[aprs_obj_edit]]:** changes text, symbol or position and sends at once. The name stays.
- **[[aprs_own_now]]:** sends out of turn.
- **[[aprs_own_end]]:** also deletes the object at the other stations. hamterm sends the deletion three times, one minute apart, in case a transmission is lost. Keep hamterm running until then.

When the time runs out by itself, hamterm just stops sending. For the others, the object disappears once their program considers it outdated. To remove it at once, click **[[aprs_obj_delete]]**.

If no path is ready, hamterm waits and shows this. After a restart it asks before sending again.

Placing and deleting are recorded in the [log](../contacts/log).

::: warning Emergency symbol
With the emergency symbol or a tag such as `!EMERGENCY!` in the text, other programs raise an alarm. hamterm points this out before sending. Use it only in a real emergency.
:::
