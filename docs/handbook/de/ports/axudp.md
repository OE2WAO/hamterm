# AXUDP (HAMNET)

Mit **[[po_kind_axudp]]** laufen Packet-Radio-Verbindungen über das Netzwerk statt über Funk. hamterm spricht dabei direkt mit einem Knoten, Hub oder Digipeater im HAMNET. Ein zusätzliches Vermittlungsprogramm brauchst du nicht.

## Was du brauchst

- **Zugang zum HAMNET** oder eine andere Netzwerkverbindung zur Gegenstelle.
- Von der Gegenstelle: **Adresse** und **UDP-Port**. Frag dazu den Sysop des Knotens.
- Meist muss der Sysop auch **deine Seite eintragen**: deine IP-Adresse und deinen lokalen UDP-Port.

::: tip AXUDP ist immer zweiseitig
Beide Seiten senden an eine fest eingetragene Adresse. Stimmt der Eintrag nur auf einer Seite, gehen deine Pakete hinaus, aber es kommt nichts zurück.
:::

## Port anlegen

![Formular für AXUDP](/shots/de/form-axudp.png)

1. Wähle **[[po_kind]]**: **[[po_kind_axudp]]** und gib einen Namen ein.
2. Trage bei **[[po_host]]** die Adresse der Gegenstelle ein.
3. Trage bei **[[po_remote_port]]** den Port der Gegenstelle ein.
4. Trage bei **[[po_local_port]]** den Port auf deinem Rechner ein. Ist nichts anderes vereinbart, nimm denselben Wert wie bei der Gegenstelle.
5. Klicke auf **[[po_add]]**.
6. Teile dem Sysop deine IP-Adresse und deinen lokalen UDP-Port mit.

### Beispiel

| | Dein hamterm | Knoten |
|---|---|---|
| Eigene Adresse | 192.0.2.10 | 44.143.40.90 |
| Lokaler UDP-Port | 10094 | 10094 |
| Trägt als Ziel ein | 44.143.40.90, Port 10094 | 192.0.2.10, Port 10094 |

## Die Felder

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_host]] | Name oder IP-Adresse der Gegenstelle, nur IPv4 | leer | ohne Leerzeichen |
| [[po_remote_port]] | UDP-Port, auf dem die Gegenstelle empfängt | leer | 1 bis 65535 |
| [[po_local_port]] | UDP-Port, auf dem hamterm empfängt | leer | 1 bis 65535, je Port ein eigener |
| [[po_keepalive]] | [[po_keepalive_d]] | ein | ein, aus |

Unter Linux sind lokale Ports unter 1024 dem Administrator vorbehalten. Nimm einen höheren.

## Router und Firewall

- **Windows-Firewall:** Erlaube hamterm den Netzwerkzugriff, wenn Windows beim ersten Start fragt. Sonst werden eingehende Pakete verworfen.
- **Router mit NAT:** Bist du nicht direkt im HAMNET, muss der Router Pakete von der Gegenstelle zu deinem Rechner durchlassen. **[[po_keepalive]]** hält diesen Weg offen. Lass die Option eingeschaltet.
- **Erst nach dem eigenen Senden erreichbar:** Kommen Verbindungen nur an, nachdem du selbst gesendet hast, fehlt am Router eine feste Weiterleitung des lokalen UDP-Ports.

## „[[port_up]]“ heißt noch nicht „verbunden“

AXUDP kennt keine Anmeldung. „[[port_up]]“ sagt nur, dass dein lokaler UDP-Port offen ist. Ob die Gegenstelle erreichbar ist, siehst du erst, wenn etwas empfangen wird. Kam noch nie etwas an oder seit 10 Minuten nichts mehr, zeigt hamterm „[[port_up_quiet]]“.

So prüfst du die Strecke:

1. Öffne den **[[nav_monitor]]**.
2. Baue eine Verbindung zum Knoten auf, siehe [Erste Verbindung](../start/first-connection).
3. Siehst du nur deine eigenen Pakete, fehlt der Rückweg. Prüfe den Eintrag beim Sysop, die Firewall und den Router.

## Häufige Probleme

- **Status „[[port_busy]]“:** Ein anderes Programm verwendet den lokalen UDP-Port. Beende es oder vereinbare einen anderen Port.
- **„Prüfsumme falsch“ im Monitor** (Debug-Ansicht): Die Gegenstelle sendet ohne Prüfsumme oder in einem anderen Format. hamterm erwartet AXUDP mit Prüfsumme.

Mehr dazu in der [Fehlersuche](./troubleshooting).
