# Rufzeichen einrichten

Beim ersten Start öffnet hamterm von selbst die Seite für dein Rufzeichen. Später findest du sie unter **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]**.

![Rufzeichen einrichten](/shots/de/callsign.png)

## Rufzeichen eintragen

1. Trage bei **[[st_call]]** dein Rufzeichen ein, **ohne** SSID, zum Beispiel `OE0AAA`.
2. Trage bei Bedarf **[[st_name]]** und **[[st_loc]]** ein. Mit dem Locator berechnet hamterm Entfernung und Richtung zu anderen Stationen.
3. Klicke auf **[[st_save]]**.

Die übrigen Felder kannst du leer lassen und später ergänzen.

## SSID und Ports

Eine **SSID** ist die Nummer hinter dem Rufzeichen, zum Beispiel `OE0AAA-1`. Damit lassen sich mehrere Stationen oder Verbindungen mit demselben Rufzeichen unterscheiden. Erlaubt sind 0 bis 15.

Unter **[[st_profiles]]** legst du fest:

- **[[st_ssids]]**: welche Nummern hamterm verwenden darf. Hake eine oder mehrere an.
- **[[st_ports]]**: auf welchen Ports dieses Rufzeichen arbeitet. Beim ersten Start ist die Liste noch leer, das ist in Ordnung.

Mit einer Unterkonfiguration kommst du fast immer aus. Weitere sind nützlich, wenn du zum Beispiel im HAMNET eine andere SSID verwenden willst als auf UKW.

## Mehrere Rufzeichen

Mit **[[st_add_call]]** trägst du weitere Rufzeichen ein, etwa ein Klubrufzeichen. Die mit ★ markierte Unterkonfiguration ist beim Verbinden vorausgewählt. Ändern kannst du das mit **[[st_make_default]]**.

Weiter mit [Ports & Anbindung](../ports/): dort richtest du den Weg zu anderen Stationen ein.
