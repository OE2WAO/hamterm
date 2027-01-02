# Karte bedienen

## Mit der Maus

| Aktion | Wirkung |
|---|---|
| Ziehen | Karte verschieben |
| Mausrad | zoomen |
| Klick auf ein Symbol | Station wählen. Stehen mehrere am selben Ort, wählt ein weiterer Klick die nächste. |
| Klick auf ein Rufzeichen | zeigt mit Linien, wer die Station gehört hat; bei Ballonen und anderen bewegten Objekten, wer sie meldet |
| Klick auf eine Spur | zoomt auf diese Spur |
| Klick auf einen Punkt der gewählten Spur | markiert ihn und zeigt rechts das Paket dazu |
| Klick auf eine freie Stelle | hebt die Auswahl auf |
| Rechtsklick | zurück zur vorherigen Ansicht |
| mit der rechten Taste aufziehen | auf diesen Ausschnitt zoomen |

Unter der Karte stehen Koordinaten, Locator und die Entfernung vom gewählten Ort zum Mauszeiger.

## Die Leiste über der Karte

- **[[aprs_view]]** öffnet ein Menü:
  - **[[aprs_view_maps]]** wechselt die Karte, **[[aprs_view_bright]]** stellt die Helligkeit ein.
  - **[[aprs_reload]]** holt den sichtbaren Ausschnitt neu von der Kartenquelle.
  - **[[aprs_tracks]]** und **[[aprs_names]]** blenden Spuren und Rufzeichen ein und aus. Eine Spur beginnt mit der ersten Meldung, die du empfangen hast. Über NET sind das nur Meldungen aus dem eingestellten Umkreis.
- **[[aprs_me]]** springt zu deiner Position.
- Das Suchfeld findet Stationen in der Liste.

## Wie lange bleiben Stationen sichtbar?

Unter **[[aprs_view]] › [[aprs_view_bright]]** stellst du ein:

- **[[aprs_look_full]]**: So lange nach dem letzten Empfang bleibt eine Station voll sichtbar, ab Werk 6 Stunden.
- **[[aprs_look_fade]]**: Danach verblasst sie in dieser Zeit und verschwindet von der Karte, ab Werk 30 Minuten.

In der Liste bleibt sie länger stehen. Die übrigen Regler machen Text, Symbole, Spuren und Karte heller oder dunkler, **[[aprs_look_reset]]** stellt alles zurück.

## Spurfilter

Der Knopf **F** unter der Karte blendet unglaubwürdige Punkte aus, etwa Sprünge über viele Kilometer oder verspätet wiederholte Baken. Ab Werk ist er ein. Fehlt dir ein Stück einer Spur, schalte ihn aus.

## Höhe und Messwerte im Verlauf {#track}

Wählst du eine Station oder ein Objekt mit wechselnden Werten, zeigt hamterm unten links Diagramme der letzten 24 Stunden:

- **[[aprs_tr_alt]]**, **[[aprs_tr_speed]]** und **[[aprs_tr_climb]]**, zum Beispiel bei Ballonen, Sonden und Fahrzeugen. Meldet die Station keine Steigrate, berechnet hamterm sie aus der Höhe.
- **[[aprs_tr_temp]]**, **[[aprs_tr_press]]**, **[[aprs_tr_hum]]** und **[[aprs_tr_volt]]**, wenn sie in der Bake stehen.
- Nummerierte Kanäle bei Trackern, die ihre Telemetrie in Kurzform mitschicken. Was ein Kanal bedeutet, steht nicht in der Bake. Gezeigt wird deshalb der gesendete Rohwert.

Fährst du mit der Maus über ein Diagramm, zeigen alle die Werte zu diesem Zeitpunkt, und ein roter Punkt markiert die Stelle auf der Karte. Mit × schließt du die Diagramme.

![Verlauf einer Radiosonde](/shots/de/aprs-track.png)

## Wetter

- Wählst du eine Wetterstation, zeigt hamterm den Verlauf der letzten 24 Stunden.
- Die Taste `w` zeigt nur Wetterstationen. Ein zweiter Druck färbt die Karte nach der Temperatur, ein dritter beendet die Ansicht.

![Temperaturkarte](/shots/de/aprs-weather.png)

Offensichtlich falsche Messwerte lässt hamterm dabei weg. Neben dem Rufzeichen stehen sie auf grauem Grund.

## Notfall {#emergency}

Meldet eine Station einen Notfall, öffnet hamterm von selbst die Karte, zeigt die Station und legt eine Meldung darüber. Ein Ton wiederholt sich, bis du reagierst.

![Notfallmeldung über der Karte](/shots/de/aprs-emergency.png)

::: warning hamterm alarmiert niemanden
Die Meldung siehst nur du. Ist Hilfe nötig, ruf den Notruf, in Europa 112. Die Position übernimmst du mit **[[aprs_emg_copy]]**. In Dezimalgrad lässt sie sich direkt in einen Kartendienst einfügen.
:::

| Knopf | Wirkung |
|---|---|
| **[[aprs_emg_ack]]** | beendet den Ton. Es bleiben eine schmale Zeile und der Rahmen um die Station, bis du **[[close]]** wählst oder die Station den Notfall aufhebt. |
| **[[aprs_emg_msg]]** | öffnet das Gespräch mit der Station |
| **[[aprs_emg_sound_off]]** | schaltet nur den Ton ab, bis zum nächsten neuen Notfall |

Als Notfall gelten der Mic-E-Status „Emergency“, das Symbol `\!` und die Kennungen `!EMERGENCY!` und `!EM!` im Kommentar, im Status oder in einer persönlichen Nachricht an dich. Mit `!TESTALARM!` üben Gruppen: hamterm zeigt dann in Orange **[[aprs_emg_test]]**.

Über Funk zählt jede Bake, über NET nur aus dem eingestellten [Umkreis](./setup#net). Eine Nachricht an dich zählt immer. Ändert die Station ihren Text, meldet sich hamterm erneut, bei gleichem Text nicht. Geänderte Ziffern allein zählen dabei nicht als neuer Text. Jede neue Meldung steht auch im [Logbuch](../contacts/log). Willst du nur den Eintrag und keine Warnung, schalte unter **[[nav_settings]] › [[set_aprs]] › [[set_nav_general]]** den Schalter **[[aps_emergency]]** aus. Von [ignorierten Absendern](./setup#ignore) kommt weder Warnung noch Eintrag.

## Tastenkürzel {#keys}

Sie gelten nur im Bereich APRS, solange du nicht in ein Feld tippst. Groß- und Kleinschreibung macht einen Unterschied. `?` zeigt die Liste im Programm.

| Taste | Wirkung |
|---|---|
| `w` | [[aprs_key_w]] |
| `Esc` | [[aprs_key_esc]] |
| `0` | [[aprs_key_0]] |
| `.` | [[aprs_key_dot]] |
| `<` `>` | [[aprs_key_step]] |
| `b` | [[aprs_key_b]] |
| `Tab` | [[aprs_key_tab]] |
| `c` | [[aprs_key_c]] |
| `+` `-` | [[aprs_key_zoom]] |
| `(` `)` | [[aprs_key_bright]] |
| `7` `8` `9` / `6` | [[aprs_key_maps]] |
| `f` | [[aprs_key_tf]] |
| `l` | [[aprs_key_l]] |
| `T` | [[aprs_key_t]] |
| `~` | [[aprs_key_tilde]] |
| `F` | [[aprs_key_f]] |
| `M` | [[aprs_key_m]] |

## Vom Monitor auf die Karte

Pakete mit einer Position tragen im Monitor ein Kartensymbol. Ein Klick darauf zeigt den Punkt auf der Karte.

## Einheiten

Kilometer oder Meilen, Grad Celsius oder Fahrenheit und die Schreibweise der Koordinaten stellst du unter **[[nav_settings]] › [[set_program]] › [[set_language]]** ein.
