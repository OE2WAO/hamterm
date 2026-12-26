# Dateien übertragen

Dateien und Bilder sendest du direkt über eine bestehende Verbindung, an eine Mailbox oder an eine andere Station. Eine Datei darf höchstens 10 MB groß sein.

::: warning Stand der Erprobung
AutoBIN, DIDADIT und YAPP sind nach den Beschreibungen der Verfahren gebaut und mit nachgebildeten Gegenstellen geprüft. Mit echten Mailboxen, TNT und LinPac sind sie noch nicht durchgehend erprobt. Probiere es zuerst mit einer kleinen Datei.
:::

## Datei senden

![Dialog Datei übertragen](/shots/de/transfer.png)

1. Verbinde dich mit der Gegenstelle.
2. Mach die Gegenstelle empfangsbereit. Was dafür nötig ist, steht unten im Dialog und in der [Tabelle](#methods).
3. Klicke neben dem Eingabefeld auf die Büroklammer.
4. Wähle die **[[xfer_file]]**, das **[[xfer_method]]** und die **[[xfer_compression]]**.
5. Klicke auf **[[xfer_send]]**.

Du kannst eine Datei auch auf das Fenster ziehen oder ein Bild mit `Strg` + `V` einfügen. Der Dialog öffnet sich dann von selbst.

Den Fortschritt siehst du über dem Eingabefeld, dort steht auch **[[xfer_abort]]**.

## Welches Verfahren? {#methods}

| Verfahren | Geeignet für | Vorher an der Gegenstelle | Setzt nach Abbruch fort |
|---|---|---|---|
| **[[xfer_proto_hamterm]]** | andere hamterm-Stationen im [hamterm-Modus](./hamterm-mode) | nichts | ja |
| **[[xfer_proto_autobin]]** | die meisten Mailboxen und Terminals | an der Mailbox den Sendebefehl, zum Beispiel `S OE0AAA Titel` | nein |
| **[[xfer_proto_didadit]]** | OpenBCM | `S …`; zum Lesen einmal `ALTER BINMODE DIDADIT` | ja |
| **[[xfer_proto_yapp]]** | LinPac, TNT, Dateibereich von OpenBCM | zum Beispiel `:yapp` bei LinPac oder `FS YPUT name` bei OpenBCM | ja |

Weißt du nicht, was die Gegenstelle kann, beginne mit **[[xfer_proto_autobin]]**.

Im hamterm-Modus steht nur **[[xfer_proto_hamterm]]** zur Wahl, die anderen sind gesperrt. Sonst ist es umgekehrt, und der Dialog nennt den Grund.

## Kompression

| [[xfer_compression]] | Wann |
|---|---|
| **[[xfer_c_none]]** | bei schon gepackten Dateien wie ZIP, JPG oder PDF |
| **[[xfer_c_zip]]** | bei allem anderen. Der Empfänger bekommt eine ZIP-Datei. |
| **[[xfer_c_huffman]]** | nur zu TNT, LinPac, GP oder hamterm, nicht zu OpenBCM. Bei DIDADIT nicht möglich. |

hamterm kennzeichnet die passende Wahl mit **[[xfer_suggested]]**.

## Bilder {#images}

Bei JPG und PNG kannst du das Bild vor dem Senden verkleinern. Ab Werk sind 640 Pixel und mittlere Qualität gewählt. Der Dialog zeigt gleich, wie groß das Bild wird und wie lange es etwa dauert. **[[xfer_img_asis]]** schickt das Original.

Ein Foto direkt aus dem Handy hat oft mehrere Megabyte, das dauert bei 1200 Baud Stunden. Verkleinert ist es eine Sache von Minuten.

## Dateien empfangen

Kündigt die Gegenstelle eine Datei an, nimmt hamterm sie von selbst an. Sie landet im Ordner `hamterm` in deinem Download-Ordner. Vorhandene Dateien werden nie überschrieben, die neue bekommt eine Nummer. **[[xfer_open_folder]]** zeigt sie dir.

Ändern kannst du das unter **[[nav_settings]] › [[set_terminal]] › [[set_transfer]]**:

- **[[tr_dir]]**: anderer Ordner
- **[[tr_autobin]]**: Ist das ausgeschaltet, erscheint alles nur als Text.

::: warning Vorsicht bei fremden Dateien
Öffne Programme und Dokumente nur, wenn du dem Absender vertraust. hamterm prüft den Inhalt nicht und öffnet nichts von selbst.
:::

### 7plus

Manche Mailboxen verteilen Dateien als 7plus-Text in mehreren Teilen. Lies die Teile einfach nacheinander, zum Beispiel mit `R 123`. hamterm sammelt sie und setzt die Datei zusammen, sobald alle da sind.

## Häufige Probleme

- **Die Übertragung wartet und bricht nach 2 Minuten ab:** Die Gegenstelle war nicht empfangsbereit oder kann das Verfahren nicht. Prüfe den Befehl aus der [Tabelle](#methods).
- **Nach dem Abbrechen von AutoBIN reagiert die Mailbox nicht:** Sie wartet noch auf den Rest der Datei. Trenne die Verbindung und verbinde neu.
- **Nach dem Abbrechen kommt eine Weile kein Text:** Die Gegenstelle sendet noch Daten, hamterm verwirft sie. Schneller geht es, wenn du trennst.
- **[[xfer_res_crc_bad]]:** Lass dir die Datei noch einmal senden.
- **Empfang ist mittendrin abgerissen:** Lass dir dieselbe Datei noch einmal senden. Bei DIDADIT, YAPP und im hamterm-Modus geht es an derselben Stelle weiter. **[[xfer_discard]]** löscht den Rest, wenn du ihn nicht mehr brauchst.
