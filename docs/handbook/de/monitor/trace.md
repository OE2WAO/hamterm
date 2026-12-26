# TRACE: Verbindungen mitlesen

TRACE zeigt die Verbindung zweier Stationen als Unterhaltung: nur der Text, ohne Bestätigungen und Wiederholungen.

![Mitgelesene Verbindung im TRACE-Tab](/shots/de/trace.png)

## Mitlesen

1. Öffne links den Bereich **[[nav_monitor]]**. Unter dem Terminal gibt es TRACE nicht.
2. Klicke mit der rechten Maustaste auf ein Paket der Verbindung.
3. Wähle **[[trace_menu]]**.

Es öffnet sich ein Tab mit beiden Rufzeichen. Er beginnt mit dem, was der Monitor schon gehört hat, und läuft weiter mit. Du kannst mehrere Verbindungen gleichzeitig mitlesen, jede in ihrem Tab. Pause und Leeren im Monitor wirken sich darauf nicht aus.

Das **×** am Tab beendet das Mitlesen.

Bei UI-Paketen wie Baken und APRS gibt es kein TRACE, denn sie gehören zu keiner Verbindung.

## Darstellung

Der Knopf rechts oben wechselt zwischen Sprechblasen und einfachen Zeilen. Er gilt nur für diesen Tab. Die Station, die die Verbindung aufgebaut hat, steht bei den Sprechblasen rechts.

## Graue Zeilen

| Anzeige | Bedeutung |
|---|---|
| Verbindungsaufbau, trennt die Verbindung | Beginn und Ende der Verbindung |
| [[trace_sys_gap]] | Du hast ein Stück nicht empfangen. Bei einfachen Zeilen steht nur „…“. |
| gepackter hamterm-Text … | Der Text lässt sich noch nicht entpacken, weil der Anfang fehlt. Später wird er lesbar. |
| [[trace_empty]] | Bisher kam noch kein Text. |

Lücken sind auf Funk normal: Die beiden Stationen hören einander vielleicht gut, du aber nur eine davon.

## Mitlesen und weitergeben

Amateurfunk läuft offen, jeder kann mithören. Ob und wie du Gehörtes weitergeben darfst, regeln die Vorschriften deines Landes.
