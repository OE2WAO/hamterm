# Kartenquellen

hamterm holt Karten in kleinen Kacheln von einem Server und speichert sie auf deinem Rechner. Einmal geladene Ausschnitte siehst du deshalb auch ohne Netz.

Öffne **[[nav_settings]] › [[set_aprs]] › [[set_map]]**.

![Kartenquellen in den Einstellungen](/shots/de/map-sources.png)

## Die mitgelieferten Karten

| Karte | Quelle |
|---|---|
| **Standard** | zuerst ein Server im HAMNET, dann OpenStreetMap im Internet |
| **Topo** | Server im HAMNET, mit Höhenlinien |
| **Satellit** | Server im HAMNET, Luftbild |

**Topo** und **Satellit** brauchen also einen Zugang zum HAMNET. Zwischen den Karten wechselst du in APRS unter **[[aprs_view]] › [[aprs_view_maps]]**.

## Quellen anpassen

- hamterm fragt die eingeschalteten Quellen einer Karte der Reihe nach, bis eine antwortet. Mit ↑ und ↓ änderst du die Reihenfolge.
- **[[mps_check]]** testet, ob eine Quelle erreichbar ist.
- Willst du nichts aus dem Internet laden, schalte die Quelle dort aus. Ausgeschaltete Quellen fragt hamterm nie.
- **[[mps_add_source]]** und **[[mps_new_map]]** nehmen eigene Server auf. Die Adresse braucht die Platzhalter `{z}`, `{x}` und `{y}`. Beachte die Nutzungsbedingungen des Anbieters.
- **[[mps_defaults]]** stellt die drei mitgelieferten Karten wieder her. Eigene gehen dabei verloren.

## Betrieb ohne Netz

Sieh dir das Gebiet vorher in allen Zoomstufen an, die du brauchst. Die Kacheln bleiben dann gespeichert. Hast du schon welche von aprsmap, kopiere sie in den Ordner, den **[[mps_open]]** bei **[[mps_storage]]** zeigt.

| Einstellung | Bedeutung |
|---|---|
| [[mps_limit]] | Ab Werk 1 GB. Wird es mehr, löscht hamterm die ältesten Kacheln. |
| [[mps_refresh]] | Ab Werk nie. Stelle einen Zeitraum ein, wenn du aktuelle Karten brauchst. |
| [[mps_clear]] | löscht gespeicherte Kacheln, eine Karte oder alle |

## Höhendaten

Legst du SRTM-Dateien wie `N47E013.hgt` in den Ordner unter **[[mps_srtm]]**, zeigt hamterm die Höhe unter dem Mauszeiger. Auch die Temperaturkarte wird damit genauer. Die Dateien musst du selbst besorgen, hamterm lädt sie nicht herunter.

## Häufige Probleme

- **Die Karte bleibt leer:** Prüfe die Quelle mit **[[mps_check]]**. Ohne HAMNET funktioniert von den mitgelieferten nur **Standard**.
- **„[[aprs_offline]]“ steht unter der Karte:** Keine Quelle antwortet oder alle sind ausgeschaltet. Gespeicherte Ausschnitte siehst du weiterhin.
- **„[[aprs_reload_too_big]]“:** Zoome hinein und versuche es noch einmal.
