# Objekte setzen {#objects}

Ein Objekt ist eine Markierung, die alle auf ihrer APRS-Karte sehen: ein Sammelplatz, eine Gefahrenstelle, ein Relais. Du setzt sie, hamterm sendet sie und wiederholt sie.

![Objekt setzen: Position in der Karte, Vorschau im Formular](/shots/de/aprs-object.png)

::: danger Kein Ersatz für einen Notruf
Niemand bestätigt ein Objekt. Du weißt also nicht, ob es jemand gesehen hat. Bei Gefahr rufe den Notruf, und sprich Stationen direkt an.
:::

## Ein Objekt setzen

1. Klick unter **[[aprs_tab_stations]]** auf **+ [[aprs_obj_new]]**.
2. Wähl eine Vorlage. Sie trägt Symbol und Namen ein, beides kannst du ändern. **[[aprs_obj_symbol]]** zeigt alle Symbole.
3. Klick in die Karte, dorthin, wo das Objekt stehen soll. Ein gestrichelter Rahmen zeigt die Stelle, ein weiterer Klick verschiebt sie. Du kannst die Position auch eintippen oder mit **[[aprs_obj_own_pos]]** deinen Standort nehmen.
4. Schreib bei Bedarf einen kurzen Text dazu, höchstens 43 Zeichen.
5. Prüf unter **[[aprs_own_preview]]**, was gesendet wird, und klick auf **[[aprs_own_send]]**.

Für eine Übung setz das Häkchen **[[aprs_obj_exercise]]**.

## Der Name

Der Name hat höchstens 9 Zeichen und gilt für alle: Senden zwei Stationen denselben Namen, überschreibt das spätere Objekt das frühere. hamterm sperrt deshalb Namen, die es von anderen Stationen kennt. Was es nicht gehört hat, kann es nicht erkennen. Ein eigener Zusatz wie `PLATZ7` hilft.

## Wie oft und wie lange

| Einstellung | Wofür |
|---|---|
| **[[aprs_own_repeat_once]]** | kurzer Hinweis |
| **[[aprs_obj_repeat_min10]]** | Einsatz und Übung |
| **[[aprs_obj_repeat_min30]]** | Veranstaltung über einen Tag |
| **[[aprs_obj_repeat_always]]** | Dauerhaftes, etwa ein Relais |

**[[aprs_obj_kind_object]]** ist der übliche Fall. **[[aprs_obj_kind_item]]** eignet sich für Dauerhaftes und braucht einen Namen mit mindestens 3 Zeichen. Die Vorlagen stellen beides passend ein.

## Deine Objekte

Über der Stationsliste steht **[[aprs_obj_title]]** mit der nächsten Sendung und der Restzeit. Auf der Karte haben sie einen Rahmen.

- **[[aprs_obj_edit]]:** ändert Text, Symbol oder Position und sendet sofort. Der Name bleibt.
- **[[aprs_own_now]]:** sendet außer der Reihe.
- **[[aprs_own_end]]:** löscht das Objekt auch bei den anderen Stationen. hamterm sendet die Löschung dreimal im Abstand von einer Minute, falls eine Aussendung verloren geht. Lass hamterm so lange laufen.

Läuft die Zeit von selbst ab, sendet hamterm nur nicht mehr. Bei den anderen verschwindet das Objekt dann, wenn ihr Programm es für veraltet hält. Soll es sofort weg, klick auf **[[aprs_obj_delete]]**.

Ist gerade kein Weg bereit, wartet hamterm und zeigt das an. Nach einem Neustart fragt es, bevor es weiter sendet.

Das Setzen und das Löschen stehen im [Logbuch](../contacts/log).

::: warning Notfallsymbol
Mit dem Notfallsymbol oder einer Kennung wie `!EMERGENCY!` im Text schlagen andere Programme Alarm. hamterm weist dich vor dem Senden darauf hin. Verwende das nur im Ernstfall.
:::
