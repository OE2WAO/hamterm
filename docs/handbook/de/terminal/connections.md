# Verbindungen

Wie du zum ersten Mal verbindest, steht unter [Erste Verbindung](../start/first-connection). Hier geht es um alles Weitere.

## Verbindung aufbauen

`Strg` + `N`, `Esc` oder das **+** neben den Tabs öffnet **[[nc_title]]**.

![Dialog für eine neue Verbindung](/shots/de/new-connection.png)

| Feld | Bedeutung |
|---|---|
| [[nc_target]] | Rufzeichen des Ziels, meist mit SSID. Ab zwei Zeichen schlägt hamterm passende Kontakte vor, `↓` wählt aus. |
| [[nc_from]] | Dein Rufzeichen. Das Feld gibt es nur, wenn du mehrere Unterkonfigurationen hast. |
| [[nc_via]] | Weg über Digipeater und Knoten, siehe [unten](#path). Leer heißt direkt. |
| [[nc_port]] | Port, über den verbunden wird. hamterm schlägt den Port aus den Kontakten oder den der letzten Verbindung zu dieser Station vor. |

Ein Klick auf ein Rufzeichen im Verlauf öffnet denselben Dialog mit dem Rufzeichen darin.

**Zweimal zur selben Station:** Besteht dorthin schon eine Verbindung, nimmt hamterm für die zweite automatisch eine andere deiner SSIDs. Der Dialog zeigt, welche. Dafür müssen in deiner Unterkonfiguration mehrere SSIDs angehakt sein.

## Digipeater und Knoten {#path}

| | Digipeater | Knoten |
|---|---|---|
| Was er tut | wiederholt deine Pakete unverändert | nimmt deine Verbindung an und baut selbst eine zum nächsten Ziel auf |
| Schreibweise | `V OE0BBB` | `OE0BBB` |
| Geeignet für | kurze Wege mit gutem Empfang | auch lange Wege, denn jede Teilstrecke wiederholt für sich |

Mehrere Einträge trennst du durch Komma oder Leerzeichen, in der Reihenfolge vom ersten Schritt zum Ziel:

| Eingabe | Weg |
|---|---|
| `V OE0BBB` | über den Digipeater OE0BBB direkt zum Ziel |
| `OE0BBB` | zum Knoten OE0BBB, dort weiter zum Ziel |
| `V OE0BBB, OE0XBB` | über den Digipeater OE0BBB zum Knoten OE0XBB, dort weiter zum Ziel |
| `OE0XBB, !BBS` | zum Knoten OE0XBB, dort den Befehl `BBS` senden |

- `V` gilt nur für den Eintrag direkt dahinter. Je Schritt sind höchstens acht Digipeater möglich.
- Ein Befehl mit `!` steht immer am Ende und braucht einen Knoten davor.
- Bei ARDOP und VARA gibt es keine Digipeater, nur Knoten.

Während hamterm den Weg aufbaut, ist die Eingabe gesperrt, und der Fortschritt steht im Verlauf. Kommt ein Knoten nicht weiter, meldet hamterm welcher. Du bleibst dann mit dem letzten erreichten Knoten verbunden und kannst es dort von Hand versuchen. Meldet ein Knoten gar nichts, wartet hamterm 2 Minuten.

::: tip Weg speichern
Trage den Weg in den Kontakten bei **[[sv_f_path]]** ein. Dann füllt ihn hamterm beim Verbinden selbst aus.
:::

Du kannst dich auch von Hand über Knoten hangeln: mit dem Knoten verbinden und dort `C OE0XBB-8` eingeben. Meldet der Knoten die neue Verbindung, zeigt der Tab das neue Ziel.

## Mit Tabs arbeiten

- `F1` bis `F12` oder ein Klick wechselt den Tab.
- Ziehe einen Tab mit der Maus, um ihn zu verschieben.
- Die Zahl am Tab zeigt neue Ausgaben, die du noch nicht gesehen hast. Die Zahl links am Menüpunkt **[[nav_terminal]]** zählt alle Tabs zusammen.

| Punkt am Tab | Zustand |
|---|---|
| grün | verbunden |
| gelb | wird verbunden oder getrennt |
| hohl | getrennt |

## Trennen

**[[term_disconnect]]**, das **×** am Tab oder `Strg` + `D` trennt. hamterm sendet vorher noch, was offen ist, und wartet bis zu 30 Sekunden auf die Bestätigung. Trennst du ein zweites Mal, endet die Verbindung sofort.

Melde dich bei einer Mailbox trotzdem mit ihrem eigenen Befehl ab, zum Beispiel `B` oder `Q`. Manche merkt sich erst dann, was du gelesen hast.

Der Tab bleibt danach offen, damit du den Verlauf lesen kannst:

- **[[term_reconnect]]** verbindet auf demselben Weg, auch über Knoten, die du von Hand verbunden hast. hamterm gibt die Befehle an den Knoten dann selbst ein.
- **[[term_reconnect_other]]** öffnet den Dialog mit Ziel, Weg und Port der letzten Verbindung.
- Ein weiterer Klick auf **×** schließt den Tab.

## Hinweise, wenn hamterm im Hintergrund läuft

Ab Werk blinkt das Symbol in der Taskleiste, wenn etwas ankommt. Benachrichtigung, Zähler im Fenstertitel und Ton schaltest du unter **[[nav_settings]] › [[set_program]] › [[set_notify]]** ein. Sind Benachrichtigung oder Ton eingeschaltet, erscheint über dem Verlauf eine Glocke. Damit stellst du einen einzelnen Tab stumm.

## Häufige Probleme

| Meldung | Bedeutung und Abhilfe |
|---|---|
| [[sys_disconnected]] ([[reason_Timeout]]) | Die Gegenstelle antwortet nicht. Prüfe Rufzeichen, SSID, Weg und Frequenz. Sieh im Monitor nach, ob du überhaupt etwas hörst. |
| [[sys_disconnected]] ([[reason_Refused]]) | Die Station ist erreichbar, nimmt aber keine Verbindung an, zum Beispiel weil sie besetzt ist. |
| [[sys_reset]] | Die Verbindung wurde neu aufgebaut. Prüfe, ob dein letzter Text angekommen ist, oder sende ihn noch einmal. |
| [[nc_all_off]] | Klicke in der Titelleiste auf den Port und wähle **[[port_enable]]**. |

Liegt es am Port, hilft die [Fehlersuche bei den Ports](../ports/troubleshooting).
