# Bake senden

Eine Bake ist eine kurze Nachricht an alle, ohne Verbindung. Damit machst du auf deine Station aufmerksam oder prüfst, ob dich ein Digipeater hört.

Für deinen Standort auf der Karte nimm stattdessen die [APRS-Bake](../aprs/setup#beacon). Beide sind unabhängig voneinander.

## Einmal senden

1. Öffne den Bereich **[[nav_monitor]]** und klicke auf **[[bc_title]]**.
2. Fülle die Felder aus, siehe Tabelle.
3. Klicke auf **[[bc_once]]**.

![Zeile zum Senden einer Bake](/shots/de/beacon.png)

| Feld | Bedeutung |
|---|---|
| [[bc_port]] | worüber gesendet wird |
| [[bc_from]] | dein Rufzeichen mit SSID |
| [[bc_to]] | Ziel, üblich sind `BEACON` oder `CQ` |
| [[bc_via]] | Digipeater, durch Leerzeichen getrennt. Leer heißt direkt. |
| [[bc_text]] | höchstens 256 Byte. Platzhalter wie `%mycall%` und `%mylocator%` füllt hamterm beim Senden aus. |

„[[bc_sent]]“ heißt, dass hamterm die Bake zum Senden weitergegeben hat. Im Monitor siehst du sie als `UI`. Wiederholt sie ein Digipeater, erscheint sie dort noch einmal, mit einem Stern hinter seinem Rufzeichen.

## Regelmäßig senden

Stelle bei **[[bc_every]]** den Abstand ein, 10 bis 1440 Minuten, und klicke auf **[[bc_repeat]]**. Die nächste Uhrzeit steht daneben. **[[bc_stop]]** hört auf.

Nach einem Neustart sendet hamterm diese Bake nicht von selbst weiter. Deine Eingaben bleiben aber erhalten.

::: tip Weniger ist mehr
Jede Bake belegt die Frequenz für alle. Ein kurzer Text alle 30 bis 60 Minuten genügt, Digipeater nur, wenn sie nötig sind.
:::

## Häufige Probleme

- **„[[bc_no_port]]“:** Schalte einen Port ein und ordne ihm dein Rufzeichen zu.
- **Der Port fehlt in der Liste oder ist als Modemport markiert:** ARDOP und VARA können keine einzelnen Pakete senden. Wähle einen anderen Port.
- **Die Knöpfe sind grau:** Ziel oder Text fehlt, oder der Text ist zu lang. Die Länge steht rechts neben dem Feld.
