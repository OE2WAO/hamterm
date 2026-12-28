# KISS seriell (USB, Bluetooth)

Mit **[[po_kind_kiss_serial]]** spricht hamterm mit einem TNC an einer seriellen Schnittstelle. Das kann ein eigenes Gerät sein oder ein TNC im Funkgerät, angeschlossen über USB oder Bluetooth. Der TNC muss **KISS** beherrschen, das können die meisten.

Für Kenwood-Geräte gibt es eine [eigene Anleitung](./kenwood).

## Schnittstelle finden

::: code-group

```text [Windows]
1. Gerät anstecken und einschalten, Treiber des Herstellers installieren.
2. Geräte-Manager öffnen, Abschnitt „Anschlüsse (COM & LPT)“.
3. Der Eintrag, der beim Anstecken neu erscheint, ist der richtige,
   zum Beispiel COM5.
```

```text [Linux, Raspberry Pi]
1. Gerät anstecken und einschalten.
2. Im Terminal eingeben:  ls /dev/ttyACM* /dev/ttyUSB*
3. Der Eintrag, der beim Anstecken neu erscheint, ist der richtige,
   zum Beispiel /dev/ttyACM0.
```

```text [Bluetooth]
1. Gerät mit dem Rechner koppeln.
2. Windows legt für den Dienst „Serieller Port“ einen COM-Port an.
   Bei zwei Einträgen ist es meist der ausgehende.
3. Unter Linux heißt die Schnittstelle zum Beispiel /dev/rfcomm0.
```

:::

::: warning Linux: Berechtigung nötig
[[po_hint_linux]]
:::

## Port anlegen

![Formular für KISS seriell](/shots/de/form-kiss-serial.png)

1. Wähle **[[po_kind]]**: **[[po_kind_kiss_serial]]** und gib einen Namen ein.
2. Wähle unter **[[po_device_list]]** dein Gerät. Angesteckte Geräte erscheinen nach wenigen Sekunden von selbst. Fehlt deines, stecke es neu an oder klicke auf **[[po_rescan]]**.
3. Stelle **[[po_baud]]** auf den Wert, der am TNC eingestellt ist.
4. Wähle die **[[po_init]]**, siehe unten.
5. Stelle **[[po_radio_baud]]** auf die Geschwindigkeit, mit der gefunkt wird.
6. Klicke auf **[[po_add]]**.

Steht in der Liste „[[po_device_none]]“, trage den Namen selbst bei **[[po_device]]** ein.

## Welche Einschaltfolge?

Viele TNCs starten in einem Befehlsmodus und müssen erst in den KISS-Modus geschaltet werden. Das übernimmt die **[[po_init]]**.

| Auswahl | Wann? |
|---|---|
| **[[po_init_none]]** | Der TNC startet immer im KISS-Modus. Das ist bei reinen KISS-TNCs wie NinoTNC oder Mobilinkd der Fall. hamterm sendet dann keine Befehle. |
| **[[po_init_kenwood_tn]]** | Diese Geräte, siehe [Kenwood](./kenwood). |
| **[[po_init_kenwood]]** | Diese Geräte, siehe [Kenwood](./kenwood). |
| **[[po_init_the_firmware]]** | TNC2 mit dieser Firmware, siehe [unten](#tf). |
| **[[po_init_custom]]** | Jeder andere TNC mit Befehlsmodus. |

### TNC2 mit TheFirmware {#tf}

Ältere TNC2 laufen oft mit **TheFirmware** von NORD><LINK. Das Profil **[[po_init_the_firmware]]** schaltet sie beim Öffnen mit dem Befehl `ESC @K` in den KISS-Modus. Danach macht hamterm AX.25 selbst, du brauchst keinen Hostmode.

1. Stelle **[[po_baud]]** auf den Wert der DIP-Schalter am TNC, oft 9600. Der TNC muss mit 8 Datenbits ohne Parität arbeiten.
2. Wähle bei **[[po_init]]** das Profil **[[po_init_the_firmware]]**.
3. Verwendest du den TNC auch mit anderen Programmen, schalte **[[po_exit_kiss]]** ein.

Wird der Port grün, aber es kommt nichts an, hat der TNC wahrscheinlich nicht umgeschaltet. Schalte ihn aus und wieder ein und danach den Port in hamterm ebenso. Seine Antwort auf den Befehl siehst du im **[[nav_monitor]]** mit **[[mon_debug]]**. Manche Versionen enthalten kein KISS, dann hilft nur ein anderes EPROM.

::: info
[[po_init_tf_hint]]
:::

### Eigene Befehle

Trage bei **[[po_init_lines]]** ein, was dein TNC zum Einschalten von KISS braucht. [[po_init_lines_hint]] Zwischen den Zeilen wartet hamterm kurz. Bei vielen TNCs mit TNC2-Befehlen ist es:

```
KISS ON
RESTART
```

Sieh in der Anleitung deines TNC nach. Bei manchen Geräten heißt der Befehl anders.

**[[po_exit_kiss]]**: [[po_exit_kiss_d]] Schalte das ein, wenn du den TNC auch mit anderen Programmen verwendest.

## Die Felder {#fields}

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_device]] | Name der Schnittstelle | leer | z. B. `COM5`, `/dev/ttyACM0` |
| [[po_baud]] | Geschwindigkeit zwischen Rechner und TNC, **nicht** auf dem Funkweg | 9600 | 1200 bis 115200 |
| [[po_channel]] | Funkkanal des TNC, nur bei TNCs mit mehreren Kanälen von Bedeutung | 0 | 0 bis 15 |
| [[po_init]] | Wie der TNC in den KISS-Modus kommt | [[po_init_none]] | siehe oben |
| [[po_radio_baud]] | [[po_radio_baud_hint]] | 1200 | 1200, 9600 |
| [[po_tnc_device]] | [[po_tnc_device_d]] | ein | siehe [Parameter](./parameters) |

::: tip Zwei verschiedene Geschwindigkeiten
**[[po_baud]]** gilt für das Kabel, **[[po_radio_baud]]** für den Funkweg. Sie haben nichts miteinander zu tun. Bei USB-Geräten ist die erste oft sogar ohne Wirkung.
:::

## Wenn das Gerät verschwindet

Ziehst du das Kabel ab oder schaltest du das Gerät aus, zeigt der Port „[[port_reconnecting]]“. hamterm versucht alle 5 Sekunden, es wieder zu öffnen.

## Häufige Probleme

- **Gerät ist belegt:** Eine serielle Schnittstelle kann nur ein Programm verwenden. Beende andere Terminal- oder Programmiersoftware.
- **Port ist grün, es wird aber nichts empfangen:** Meist ist der TNC nicht im KISS-Modus. Prüfe **[[po_init]]** und **[[po_baud]]**.
- **Andere Programme verstehen den TNC nicht mehr:** Er ist noch im KISS-Modus. Schalte ihn aus und wieder ein. Mit der Einschaltfolge **[[po_init_custom]]** kannst du **[[po_exit_kiss]]** aktivieren, damit das nicht mehr vorkommt.

::: info Stand der Erprobung
Mit anderen TNCs als den [Kenwood-Geräten](./kenwood) wurde serielles KISS bisher nur nachgebildet geprüft, Bluetooth noch gar nicht. Rückmeldungen sind willkommen, am besten als [Issue auf GitHub](https://github.com/OE2WAO/hamterm/issues).
:::
