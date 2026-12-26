# Eingehende Verbindungen

Andere Stationen können dich anrufen, solange hamterm läuft und ein Port bereit ist. Für den Anruf öffnet sich ein neuer Tab. War dieselbe Station schon einmal verbunden, geht es in ihrem alten Tab weiter.

## Wer darf dich anrufen?

Öffne **[[nav_settings]] › [[set_station]] › [[set_incoming]]**.

![Regeln für eingehende Verbindungen](/shots/de/incoming.png)

| [[in_accept]] | Wirkung | Anzeige in der Titelleiste |
|---|---|---|
| [[in_all]] (Vorgabe) | [[in_all_sub]] | grün: [[avail_online]] |
| [[in_known]] | [[in_known_sub]] | gelb: [[avail_private]] |
| [[in_none]] | [[in_none_sub]] | rot: [[avail_dnd]] |

Schneller geht es in der Titelleiste: Klicke rechts oben auf **[[avail_online]]** und wähle die Verfügbarkeit.

**[[in_focus]]** wechselt bei einem Anruf gleich zum neuen Tab. Ab Werk ist das aus, damit du beim Schreiben nicht unterbrochen wirst.

## Unter welchem Rufzeichen bist du erreichbar? {#reachable}

hamterm antwortet nur auf Rufzeichen und SSIDs, die du unter **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]** für den jeweiligen Port angehakt hast. Ruft jemand eine andere SSID, bleibt hamterm still. So stört es kein anderes Programm, das unter deinem Rufzeichen läuft.

## Was der Anrufer sieht

1. Eine Kennzeile wie `[hamterm-0.9.8-H]`. Daran erkennen sich hamterm-Stationen. Sie lässt sich nicht abschalten.
2. Deine Begrüßung. Für bekannte und unbekannte Stationen gibt es zwei Texte, siehe [Texte und Fernsteuerbefehle](./texts).

Danach schreibt ihr miteinander wie bei jeder anderen Verbindung.

## Häufige Probleme

- **Niemand kommt durch:** Ist die Verfügbarkeit auf **[[avail_dnd]]** gestellt? Ist die gerufene SSID für diesen Port angehakt?
- **Unbekannte werden abgewiesen:** Bei **[[in_known]]** muss die Station in den Kontakten stehen. Ein Eintrag ohne SSID gilt für alle ihre SSIDs.
- **Über das HAMNET kommt nichts an:** Der Anrufer muss deine Adresse eingetragen haben, siehe [AXUDP](../ports/axudp).
- **Bei ARDOP oder VARA:** Dort musst du Anrufe am Port eigens [einschalten](../ports/external-modem#incoming).

Abgewiesene Anrufe findest du im Logbuch.
