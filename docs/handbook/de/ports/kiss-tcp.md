# KISS über TCP (Direwolf)

Mit **[[po_kind_kiss_tcp]]** benutzt hamterm einen TNC, den ein anderes Programm über das Netzwerk bereitstellt. Üblich ist **Direwolf**, ein TNC als Programm für Soundkarten. Es kann auf demselben Rechner laufen oder auf einem anderen, etwa einem Raspberry Pi beim Funkgerät.

::: tip Brauche ich Direwolf?
Nicht unbedingt. hamterm kann eine Soundkarte auch [direkt](./soundcard) verwenden. Direwolf ist sinnvoll, wenn es schon läuft, wenn mehrere Programme das Funkgerät gemeinsam verwenden oder wenn das Funkgerät an einem anderen Rechner hängt.
:::

## Direwolf vorbereiten

Direwolf liest seine Einstellungen aus der Datei `direwolf.conf`. Für den Anfang genügt:

```
ADEVICE USB
CHANNEL 0
MYCALL OE0AAA
MODEM 1200
PTT CM108
```

- `ADEVICE` nennt die Soundkarte. Unter Windows genügt ein eindeutiger Teil des Namens, unter Linux zum Beispiel `plughw:1,0`.
- `MYCALL` ist dein Rufzeichen.
- `PTT` hängt von deiner Schaltung ab. Welche Möglichkeiten es gibt, steht in der Anleitung von Direwolf.

Starte Direwolf vor hamterm. Es stellt KISS über TCP von sich aus auf Port **8001** bereit.

## Port anlegen

![Formular für KISS über TCP](/shots/de/form-kiss-tcp.png)

1. Wähle **[[po_kind]]**: **[[po_kind_kiss_tcp]]** und gib einen Namen ein.
2. Trage bei **[[po_tcp_host]]** `127.0.0.1` ein, wenn Direwolf auf demselben Rechner läuft, sonst die Adresse des anderen Rechners.
3. Lass **[[po_tcp_port]]** auf 8001 und **[[po_channel]]** auf 0.
4. Stelle **[[po_radio_baud]]** auf die Geschwindigkeit, mit der gefunkt wird.
5. Klicke auf **[[po_add]]**. Der Port wird grün, sobald Direwolf antwortet.

## Die Felder

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_tcp_host]] | Rechner, auf dem Direwolf läuft | 127.0.0.1 (dieser Rechner) | Name, IPv4 oder IPv6 |
| [[po_tcp_port]] | KISS-Port von Direwolf (nicht der AGW-Port 8000) | 8001 | 1 bis 65535 |
| [[po_channel]] | Funkkanal in Direwolf, dort `CHANNEL` | 0 | 0 bis 15 |
| [[po_radio_baud]] | [[po_radio_baud_hint]] Die Geschwindigkeit in Direwolf ändert das nicht. | 1200 | 1200, 9600 |
| [[po_tnc_device]] | [[po_tnc_device_d]] | ein | siehe [Parameter](./parameters) |

**Mehrere Kanäle:** Hat dein Direwolf mehrere Kanäle, lege je Kanal einen eigenen Port an, mit derselben Adresse und der jeweiligen Kanalnummer.

## Direwolf auf einem anderen Rechner

1. Trage die Adresse des Rechners bei **[[po_tcp_host]]** ein, zum Beispiel `192.0.2.20`.
2. Gib dort in der Firewall den TCP-Port 8001 für dein eigenes Netz frei.

::: danger Kein Zugangsschutz
[[po_hint_remote]] Wer die Adresse erreicht, kann über dein Funkgerät senden. Gib den Port deshalb nie ins Internet frei.
:::

## Wenn die Verbindung abreißt

Beendest du Direwolf oder fällt das Netzwerk aus, zeigt der Port „[[port_reconnecting]]“. hamterm versucht es nach 2 Sekunden wieder, danach in wachsenden Abständen bis höchstens 30 Sekunden. Mit **[[port_reconnect]]** im Port-Menü geht es sofort.

## Häufige Probleme

- **Port wird nicht grün:** Läuft Direwolf? Stimmt der Port 8001?
- **Port ist grün, es kommt aber nichts an:** Zeigt das Fenster von Direwolf empfangene Pakete? Wenn nicht, liegt es am Ton, nicht an hamterm. Wenn doch, prüfe den Kanal.
- **Es wird nicht gesendet:** Die PTT schaltet hier Direwolf, nicht hamterm. Prüfe dort die Zeile `PTT`.

::: info Stand der Erprobung
KISS über TCP ist bisher mit nachgebildeten TNCs geprüft. Erfahrungen mit Direwolf sind willkommen, am besten als [Meldung auf GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
