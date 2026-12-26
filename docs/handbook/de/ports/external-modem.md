# Externes Modem (ARDOP, VARA)

Mit **[[po_kind_ext_modem]]** steuert hamterm ein Modemprogramm, das die Soundkarte selbst bedient. Das Modem erzeugt die Töne, wiederholt Fehlerhaftes und passt die Geschwindigkeit der Strecke an. Terminal, Mail über Funk und Dateiübertragung verwendest du darüber wie gewohnt.

::: info Ab Version 0.9.8
In älteren Versionen fehlt diese Port-Art.
:::

::: warning Noch nicht mit echtem Modem erprobt
Diese Port-Art wurde bisher nur mit einem nachgebildeten Modem geprüft, nicht mit echtem ARDOP oder VARA und nicht am Funkgerät. Beobachte die ersten Verbindungen genau. Rückmeldungen sind willkommen, am besten als [Issue auf GitHub](https://github.com/OE2WAO/hamterm/issues).
:::

## Welches Modem?

| [[po_em_type]] | Einsatz | Betriebssystem | Kosten |
|---|---|---|---|
| **ARDOP** | Kurzwelle | Windows, Linux, Raspberry Pi | frei (Programm [ardopcf](https://github.com/pflarue/ardop)) |
| **VARA HF** | Kurzwelle | Windows, unter Linux mit wine | ohne Lizenz langsamer |
| **VARA FM** | UKW über FM | Windows, unter Linux mit wine | ohne Lizenz langsamer |

VARA stammt von EA5HVK, du bekommst es auf der [Seite des Entwicklers](https://rosmodem.wordpress.com/). Die Weiterentwicklung von ardopcf ist laut Projektseite eingestellt, das Programm gibt es aber weiterhin.

Beide Seiten einer Verbindung brauchen dasselbe Modem. ARDOP und VARA verstehen weder einander noch gewöhnliches Packet Radio.

## Was anders ist als bei Packet Radio

- **Eine Verbindung je Port.** Ein zweiter Verbindungswunsch wird abgelehnt.
- **Keine Digipeater.** Weiter geht es nur über Knoten.
- **Keine Baken und kein APRS** auf diesem Port.
- **Lange Übertragungen:** Kommt auf einer sehr langsamen Strecke zwei Minuten lang kein Block durch, brechen YAPP und DIDADIT ab.

## ARDOP einrichten

![Formular für ARDOP](/shots/de/form-ardop.png)

### Schritt 1: ardopcf vorbereiten

1. Lade ardopcf von der [Download-Seite](https://github.com/pflarue/ardop/releases/latest) und lege es in einen eigenen Ordner.
2. Schließe das Funkgerät an und schalte es ein.
3. Starte `ardopcf` einmal in einem Terminal. Unter Windows zeigt es eine Liste der Tongeräte mit Nummern.
4. Merke dir die Nummern deines Funkgeräts, zuerst die der Aufnahme, dann die der Wiedergabe. Unter Linux verwendest du stattdessen Namen wie `plughw:1,0`.
5. Beende ardopcf mit `Strg` + `C`.

### Schritt 2: Port anlegen

1. Wähle **[[po_kind]]**: **[[po_kind_ext_modem]]** und gib einen Namen ein.
2. Wähle bei **[[po_em_type]]** ARDOP. Host `127.0.0.1` und Port 8515 passen, wenn das Modem auf demselben Rechner läuft.
3. Stelle die **[[po_em_bandwidth]]** ein. 500 Hz ist ein guter Anfang.
4. Stelle **[[po_sc_ptt]]** ein, siehe [unten](#ptt).
5. Soll hamterm das Modem starten, trage bei **[[po_em_program]]** den Pfad zu ardopcf ein und bei **[[po_em_args]]** zum Beispiel `{port} 1 1`. Die Einsen ersetzt du durch deine Nummern aus Schritt 1.
6. Klicke auf **[[po_add]]** und bestätige die Rückfrage zum Modemprogramm.

::: tip Nummern können sich ändern
Unter Windows ändern sich die Nummern der Tongeräte, wenn du USB-Geräte umsteckst oder das Funkgerät aus- und einschaltest. Hört das Modem plötzlich nichts mehr, prüfe zuerst sie.
:::

## VARA einrichten

![Formular für VARA HF](/shots/de/form-vara.png)

### Schritt 1: VARA vorbereiten

1. Installiere VARA HF oder VARA FM und starte es einmal von Hand.
2. Wähle in VARA die Tongeräte deines Funkgeräts und stelle den Pegel ein.
3. Sieh in VARA nach, welcher TCP-Port für Befehle eingestellt ist. hamterm erwartet 8300.

### Schritt 2: Port anlegen

1. Wähle **[[po_kind]]**: **[[po_kind_ext_modem]]** und gib einen Namen ein.
2. Wähle bei **[[po_em_type]]** VARA HF oder VARA FM.
3. Übernimm bei **[[po_em_port]]** den Wert aus VARA.
4. Stelle bei VARA HF die **[[po_em_bandwidth]]** ein. Bei VARA FM gibt es dieses Feld nicht, dort stellst du sie in VARA ein.
5. Stelle **[[po_sc_ptt]]** ein, siehe [unten](#ptt).
6. Klicke auf **[[po_add]]**.

> [[po_hint_ext_modem_vara]]

## PTT: Modem oder hamterm {#ptt}

> [[po_em_hint]]

| Wer schaltet den Sender? | Einstellung in hamterm | Einstellung im Modem |
|---|---|---|
| Das Modem | [[po_sc_ptt_none]] | RTS, CAT oder was dein Funkgerät braucht |
| hamterm | RTS, DTR, CI-V oder CM108 | keine PTT |

Neue Ports beginnen mit **[[po_sc_ptt_none]]**. Dann muss das Modem den Sender schalten. Soll es hamterm tun, beschreibt die Seite [PTT](./ptt) die einzelnen Arten.

Schaltet hamterm den Sender, beendet es das Senden spätestens nach 30 Sekunden. Schalte trotzdem den Sendezeitbegrenzer (TOT) am Funkgerät ein: Endet das Programm unerwartet, kann der Sender sonst anbleiben.

## Das Modem von hamterm starten lassen {#program}

Ist ein **[[po_em_program]]** eingetragen, startet hamterm es beim Öffnen des Ports und beendet es beim Schließen. Läuft das Modem schon, verwendet hamterm das laufende und lässt es danach weiterlaufen.

- Unter **[[po_em_cmdline]]** siehst du, was ausgeführt wird.
- Enthält ein Pfad bei den Argumenten Leerzeichen, setze ihn in doppelte Anführungszeichen.
- Bei einem neuen oder geänderten Programm fragt hamterm in einem eigenen Fenster „Modemprogramm starten?“. Bestätige nur, was du selbst eingetragen hast. Ohne Bestätigung wird nichts gespeichert.
- Nach dem Einspielen einer Sicherung musst du Programm und Argumente meist neu eintragen. So startet eine fremde Sicherung kein unbekanntes Programm.

| System | Modem | [[po_em_program]] | [[po_em_args]] |
|---|---|---|---|
| Windows | ARDOP | `C:\ardop\ardopcf.exe` | `{port} 1 1` |
| Linux | ARDOP | `/usr/local/bin/ardopcf` | `{port} plughw:1,0 plughw:1,0` |
| Windows | VARA | Pfad zu `VARA.exe` oder `VARAFM.exe` | leer |
| Linux | VARA | `wine` | Pfad zur exe-Datei |

## Eingehende Verbindungen {#incoming}

Ab Werk nimmt der Port keine Anrufe an. Schalte dazu **[[po_em_listen]]** ein. [[po_em_listen_d]] Du findest sie unter **[[nav_settings]] › [[set_station]] › [[set_incoming]]**.

Angerufen werden kannst du unter den SSIDs, die für diesen Port angehakt sind. Das Modem kennt davon höchstens 11 bei ARDOP und 5 bei VARA.

## Die Felder

| Feld | Bedeutung | Vorgabe | Erlaubt |
|---|---|---|---|
| [[po_em_type]] | Modemprogramm auf beiden Seiten | ARDOP | ARDOP, VARA HF, VARA FM |
| [[po_em_host]] | Rechner, auf dem das Modem läuft | 127.0.0.1 (dieser Rechner) | Name, IPv4 oder IPv6 |
| [[po_em_port]] | TCP-Port für Befehle. Der Datenport ist immer der nächste: „[[po_em_data_port]]“ | ARDOP 8515, VARA 8300 | 1 bis 65534 |
| [[po_em_bandwidth]] | Größte Breite des Signals. Breiter ist schneller, braucht aber eine bessere Strecke und mehr Platz auf dem Band. | ARDOP 500, VARA HF 2300 | ARDOP 200, 500, 1000, 2000; VARA HF 500, 2300, 2750 |
| [[po_em_attempts]] | Nur ARDOP: wie oft das Modem die Gegenstelle ruft | 5 | 2 bis 15 |
| [[po_em_listen]] | siehe [oben](#incoming) | aus | ein, aus |
| [[po_sc_ptt]] | siehe [oben](#ptt) | [[po_sc_ptt_none]] | fünf Arten |
| [[po_em_program]] | [[po_em_program_d]] Für VARA: [[po_em_program_d_vara]] | leer | bis 300 Zeichen |
| [[po_em_args]] | [[po_em_args_d]] Für VARA: [[po_em_args_d_vara]] | leer | bis 300 Zeichen |

Die [TNC-Parameter](./parameters#tnc) gibt es hier nicht, denn das Modem regelt sie selbst. Von den erweiterten Werten bleibt nur **[[po_paclen]]**.

::: warning Bandbreite und Bandplan
Halte dich an die Bandbreite, die im Bandplan für deine Frequenz vorgesehen ist. 2300 oder 2750 Hz sind auf Kurzwelle nicht überall zulässig.
:::

## Modem auf einem anderen Rechner

Trage bei **[[po_em_host]]** dessen Adresse ein und lass **[[po_em_program]]** leer, denn hamterm startet Programme nur auf dem eigenen Rechner. Gib in der Firewall des anderen Rechners beide Ports frei, bei ARDOP also 8515 und 8516.

::: danger Kein Zugangsschutz
Wer die Ports des Modems erreicht, kann über dein Funkgerät senden. Verwende das nur im eigenen Netz und gib die Ports nie ins Internet frei.
:::

## Häufige Probleme

- **„Modemprogramm … nicht gefunden“:** Der Pfad bei **[[po_em_program]]** stimmt nicht.
- **„Modemprogramm gestartet, antwortet aber nicht auf Port …“:** hamterm wartet 15 Sekunden. Prüfe, ob bei ARDOP `{port}` am Anfang der Argumente steht und ob in VARA derselbe Port eingestellt ist.
- **Der Port wird nicht grün, ohne eingetragenes Programm:** Läuft das Modem? Stimmen Adresse und Port?
- **Das Modem sendet, das Funkgerät nicht:** Die PTT ist auf keiner Seite eingestellt, siehe [PTT](#ptt).
- **Niemand kann dich anrufen:** Ist **[[po_em_listen]]** eingeschaltet, und lässt die Regel unter **[[set_incoming]]** Anrufe zu?
- **Trennen dauert:** hamterm wartet, bis das Modem alles gesendet hat. Trennst du ein zweites Mal, endet die Verbindung sofort.
