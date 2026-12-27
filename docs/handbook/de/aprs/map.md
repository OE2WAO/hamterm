# Karte bedienen

## Mit der Maus

| Aktion | Wirkung |
|---|---|
| Ziehen | Karte verschieben |
| Mausrad | zoomen |
| Klick auf ein Symbol | Station wählen. Stehen mehrere am selben Ort, wählt ein weiterer Klick die nächste. |
| Klick auf ein Rufzeichen | zeigt mit Linien, wer die Station gehört hat |
| Klick auf eine Spur | zoomt auf diese Spur |
| Klick auf einen Punkt der gewählten Spur | markiert ihn und zeigt rechts das Paket dazu |
| Klick auf eine freie Stelle | hebt die Auswahl auf |
| Rechtsklick | zurück zur vorherigen Ansicht |
| mit der rechten Taste aufziehen | auf diesen Ausschnitt zoomen |

Unter der Karte stehen Koordinaten, Locator und die Entfernung vom gewählten Ort zum Mauszeiger.

## Die Leiste über der Karte

- **[[aprs_view]]** wechselt die Karte und stellt die Helligkeit ein.
- **[[aprs_reload]]** holt den sichtbaren Ausschnitt neu von der Kartenquelle.
- **[[aprs_tracks]]** und **[[aprs_names]]** blenden Spuren und Rufzeichen ein und aus.
- **[[aprs_me]]** springt zu deiner Position.
- Das Suchfeld findet Stationen in der Liste.

## Wie lange bleiben Stationen sichtbar?

Unter **[[aprs_view]] › [[aprs_view_bright]]** stellst du ein:

- **[[aprs_look_full]]**: So lange nach dem letzten Empfang bleibt eine Station voll sichtbar, ab Werk 6 Stunden.
- **[[aprs_look_fade]]**: Danach verblasst sie in dieser Zeit und verschwindet von der Karte, ab Werk 30 Minuten.

In der Liste bleibt sie länger stehen. Die übrigen Regler machen Text, Symbole, Spuren und Karte heller oder dunkler, **[[aprs_look_reset]]** stellt alles zurück.

## Spurfilter

Der Knopf **F** unter der Karte blendet unglaubwürdige Punkte aus, etwa Sprünge über viele Kilometer oder verspätet wiederholte Baken. Ab Werk ist er ein. Fehlt dir ein Stück einer Spur, schalte ihn aus.

## Wetter

- Wählst du eine Wetterstation, zeigt hamterm den Verlauf der letzten 24 Stunden.
- Die Taste `w` zeigt nur Wetterstationen. Ein zweiter Druck färbt die Karte nach der Temperatur, ein dritter beendet die Ansicht.

![Temperaturkarte](/shots/de/aprs-weather.png)

Offensichtlich falsche Messwerte lässt hamterm dabei weg. Neben dem Rufzeichen stehen sie auf grauem Grund.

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
