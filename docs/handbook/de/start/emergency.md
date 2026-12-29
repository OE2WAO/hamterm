# Für den Notfall

hamterm ist speziell auch für die Notfallkommunikation entwickelt: Es soll Informationen dann verlässlich übertragen, wenn andere Wege ausfallen, und sich im Alltag so bedienen lassen, dass im Ernstfall jeder Handgriff sitzt.

::: danger Kein Ersatz für den Notruf
Funktioniert das Telefon, ruf zuerst den Notruf, in Europa 112. hamterm alarmiert keine Rettungskräfte, und keine Nachricht kommt garantiert an.
:::

## Vorbereiten

Was du jetzt einrichtest, fehlt dir später nicht:

1. **Funkweg ohne Netz:** Richte mindestens einen [Port](../ports/) ein, der direkt über Funk geht, und probiere ihn aus. HAMNET hilft nur, solange die Knoten Strom haben.
2. **Gegenstellen:** Lege die wichtigen Stationen als [Kontakte](../contacts/) an, mit Port und Weg.
3. **Karten:** Sieh dir dein Gebiet in allen nötigen Zoomstufen an. Dann ist die Karte [auch ohne Netz](../aprs/sources) da.
4. **Eigene Position:** Trage sie unter [APRS einrichten](../aprs/setup#station) ein. Ohne sie fehlen Entfernung und Richtung, und über NET kommt keine Warnung vor Notfallbaken.
5. **Schlüssel:** Vergleicht den [Prüfcode](../terminal/hamterm-mode#signature) vorab persönlich. Brauchst du den [Inhaltsschutz](../terminal/hamterm-mode#emergency), schalte ihn auf allen Rechnern frei.
6. **Sicherung:** Lege eine [Sicherung](../settings/backup) auf einen USB-Stick und den Installer dazu.
7. **Strom:** Rechne auch für Rechner und Netzteil mit einem Ausfall, nicht nur für das Funkgerät.

Dieses Handbuch liegt im Internet. Drucke die Seiten aus, die du im Ernstfall brauchst.

## Üben

- Sende `!TESTALARM!` im Kommentar deiner Bake oder als Nachricht. hamterm zeigt bei den anderen einen **[[aprs_emg_test]]** in Orange. Sag vorher Bescheid und nimm die Kennung danach wieder heraus.
- Nimm nie das echte Notfallzeichen zum Testen.
- Zieh einmal das Netzwerkkabel und arbeite nur über Funk.
- Verwende hamterm auch im Alltag. Was du oft machst, gelingt dir unter Druck.

## Im Ernstfall

### Du empfängst einen Notfall

1. hamterm öffnet die Karte und zeigt die [Notfallmeldung](../aprs/map#emergency). Wähle **[[aprs_emg_ack]]**, um den Ton zu beenden.
2. Übernimm die Position mit **[[aprs_emg_copy]]** und gib sie an den Notruf weiter.
3. Frage mit **[[aprs_emg_msg]]** nach: Was ist passiert, wie viele Personen, welche Hilfe?

Zeit, Text und Position stehen auch im [Logbuch](../contacts/log).

### Du brauchst selbst Hilfe

1. Versuche zuerst den Notruf und den Sprechfunk.
2. Erreichst du so niemanden, wähle in **[[aps_symbol]]** das [Notfallsymbol](../aprs/setup#station) `\!` oder schreib `!EMERGENCY!` und das Wichtigste in den Kommentar.
3. Sende die Bake sofort und lass sie weiterlaufen.
4. Ist die Hilfe da, nimm Symbol und Kennung wieder heraus. Andere hamterm-Stationen sehen dann, dass der Notfall beendet ist.

### Informationen weitergeben

- Fasse dich kurz: Wer, was, wo, wann, was wird gebraucht.
- Geht es alle an, sende ein [Bulletin](../aprs/messages#bulletin-send). hamterm wiederholt es von selbst, bestätigt wird es nicht.
- Sammelplatz, Gefahrenstelle oder Einsatzleitung markierst du mit einem [Objekt](../aprs/objects) auf der Karte aller.
- Achte auf die [Bestätigung](../terminal/) und lass dir Wichtiges wiederholen.
- Bricht eine Dateiübertragung ab, starte sie erneut. Mit [DIDADIT, YAPP oder im hamterm-Modus](../terminal/files#methods) geht sie dort weiter, wo sie war.
