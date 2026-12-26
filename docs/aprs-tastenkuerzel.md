# APRS-Karte: Tastenkürzel (nach aprsmap)

Vorbild: aprsmap (dxlAPRS, OE5DXL), Liste in `osm-mapper/src/m2/help.txt` (Abschnitt „shortcuts“).
In hamterm zeigt die Taste `\` oder `?` die Liste auf der Karte an. Kürzel wirken nur im Bereich APRS,
nicht in Eingabefeldern und nicht mit Strg/Alt.

**Stand 2026-12-20: Das ist erst eine Auswahl. Die übrigen Kürzel aus aprsmap sehen wir uns später genauer an.**

## Umgesetzt

| Taste | Wirkung |
|---|---|
| `w` | Nur Wetterstationen; nochmals: Temperaturkarte (Karte grau, Farbflächen −30 … +50 °C); nochmals: aus |
| `ESC` | Kürzelliste schließen, gewählten Spurpunkt aufheben, Filter beenden (alle Stationen) |
| `0` | Alle Stationen zeigen |
| `.` | Auf die Spur der gewählten Station zoomen, nur sie zeigen |
| `<` `>` | Gewählte Station: einen Punkt der angezeigten Spur älter / neuer (ohne Auswahl der neueste); Punkt auf der Karte markiert, sein Frame rechts hervorgehoben. Auch Klick auf einen Wegpunkt wählt ihn |
| `b`, Rücktaste, Rechtsklick | Vorherige Ansicht |
| `Tab` | Zwischen zwei Ansichten wechseln (erster Druck merkt die Ansicht) |
| `c` | Karte auf den Mauszeiger zentrieren |
| `+` `-` | Zoomen (hat die Karte den Fokus, zoomt Leaflet selbst) |
| `(` `)` | Kartenhelligkeit −/+ 5 % (gespeichert) |
| `7` `8` `9`, `6` | Karte 1/2/3, nächste Karte |
| `f` | Spurfilter ein/aus (Zacken, verzögerte Baken, Teil vor einer großen Lücke); auch Knopf **F** in der Leiste unten |
| `l` | Beschriftung ein/aus |
| `T` | Alter des letzten Empfangs an der Beschriftung |
| `~` | Spurfarbe der gewählten Station wechseln (bis Programmende) |
| `F` | Suchfeld (Rufzeichen) |
| `M` | Nachricht an die gewählte Station |
| `\` `?` | Kürzelliste |

## Noch offen (aus aprsmap)

`W` Regenkarte, `a` Animation, `d` Kartendownload ein/aus, `e` Wegpunkte einer Station durchgehen (in hamterm: `<` `>`),
`h` Heard (über welches iGate gehört), `i` interner Status, `m` stehende Stationen dimmen,
`o` Objekte/Items ein/aus, `p` Hinweise beim Überfahren, `r` Funkstrecken, `s` nur ausgewählte Symbole,
`u` Monitorfenster, `x`/`y`/`/` Marker 1/2, Linie, Geländeschnitt, Rechteck, `B` Bakeneditor, `C` POI-Kategorien,
`D` Digi-Konfiguration, `H` Höhenfarben, `R` Funkreichweite, `S` Bildschirmfoto, `[` `]` maximales Datenalter,
`=` wie `.` mit Funkstrecken, `1`–`4` gespeicherte Ansichten, Pfeiltasten (in hamterm: Leaflet bei Fokus auf der Karte),
`DEL` Station löschen, `Strg+L` Bildwerte zurücksetzen, `Strg+V` Einfügen.
