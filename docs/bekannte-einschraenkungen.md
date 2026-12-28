# Bekannte Einschränkungen

## „Zugestellt“ ist bei Rücksetzung durch ein veraltetes Datagramm nicht sicher

**Was passieren kann:** Über AXUDP (Internet) oder bei Mehrwegeempfang (direkt und über einen Digipeater gehört) kann ein alter Verbindungswunsch (SABM) verspätet oder doppelt bei der Gegenstelle ankommen, während schon Daten laufen. Die Gegenstelle setzt die Verbindung dann zurück und meldet das („Verbindung zurückgesetzt“). Geht genau ihre Antwort darauf (UA) verloren, merkt hamterm davon nichts. In diesem Fall kann hamterm Daten als **zugestellt** anzeigen, die nie angekommen sind, oder Text kommt bei der Gegenstelle doppelt bzw. lückenhaft an.

**Warum:** AX.25 bestätigt den Verbindungsaufbau nur in zwei Schritten (SABM, UA) und zählt Pakete nur von 0 bis 7. Ein veralteter SABM ist deshalb nicht von einem echten Neuaufbau zu unterscheiden, und nach dem Zurücksetzen können neue Bestätigungen wie alte aussehen. Kein AX.25-Programm kann das ohne Protokollerweiterung zuverlässig erkennen.

**Wie selten:** Es braucht beides gleichzeitig: ein verspätetes oder doppeltes SABM mitten in der Übertragung *und* den Verlust genau der Antwort darauf. Auf einer reinen Funkstrecke ohne Internetkopplung und ohne Doppelempfang über Digipeater ist das sehr unwahrscheinlich. (Das ist eine Einschätzung aus der Simulation, nicht mit echter Funkhardware geprüft.)

**Was hamterm tut:**
- Erkennt hamterm selbst ein Zurücksetzen (die Gegenstelle setzt zurück und ihre Antwort kommt an, oder die Gegenstelle setzt hamterm zurück), meldet es **„Verbindung zurückgesetzt“** und sendet unbestätigte Daten erneut. (Stand: Der Protokollkern liefert diese Meldung; die Anzeige in der Oberfläche gibt es noch nicht.)
- Im beschriebenen Sonderfall meldet nur die **Gegenstelle** das Zurücksetzen.

## Unnötige Meldung „Verbindung zurückgesetzt“

Kommt ein doppelter Verbindungswunsch (SABM) bei der Gegenstelle an, nachdem hamterm schon Daten von ihr bestätigt hat (z. B. den Begrüßungstext einer BBS), kann hamterm das nicht von einem echten Zurücksetzen unterscheiden. Es baut die Verbindung dann vorsichtshalber neu auf und meldet „Verbindung zurückgesetzt“. Text kann dabei doppelt erscheinen. Das ist Absicht: Würde hamterm die Antwort ignorieren, könnten im echten Fall Daten **still** fehlen.

Auch bei so einem Neuaufbau kann eine verspätete oder doppelte Antwort (UA) der Gegenstelle irrtümlich als Bestätigung des neuen Aufbaus gelten. Danach ist „zugestellt“ ebenfalls nicht sicher; das Zurücksetzen wurde in diesem Fall aber gemeldet.

**Faustregel:** Nach einer Meldung „Verbindung zurückgesetzt“ sind die Zustell-Häkchen für Daten rund um diesen Zeitpunkt nicht verlässlich. Wichtiges im Zweifel erneut senden oder bei der Gegenstelle nachprüfen.

**Empfehlung:** Bei wichtigen Übertragungen über AXUDP (z. B. Mails an eine BBS) die Bestätigung auf Anwendungsebene prüfen, etwa die Antwort der BBS nach dem Senden.

## Framesammler: sehr alte Kopien

hamterm hält intakte Frames hinter einer Lücke zurück und gibt sie erst lückenlos in Reihenfolge aus (Framesammler). AX.25 zählt Pakete nur von 0 bis 7; eine Wiederholung oder verspätete Kopie (Digi-Echo, doppeltes AXUDP-Datagramm) eines schon angenommenen Frames trägt dieselbe Nummer wie ein neuer. hamterm erkennt sie daran, dass sie dem zuletzt mit dieser Nummer angenommenen Frame gleicht, und verwirft sie.

**Was bleibt:** Eine Kopie, die um mehr als 8 Frames verspätet ankommt, gleicht nicht mehr dem letzten Frame ihrer Nummer und könnte als neuer Frame gelten. Dieselbe Schwäche hat AX.25 ohne Sammler schon bei genau 8 Frames Verspätung. Auf Funk und AXUDP kommen Kopien praktisch nur innerhalb desselben Schubs an. (Einschätzung aus der Simulation mit Verlust, Duplikaten und Umordnung, nicht mit echter Funkhardware geprüft.)

**Bestätigung nach dem Sammeln:** Ein Sender, der nach Verlust mit kleinerem Fenster wiederholt (z. B. hamterm bis 0.6.5), setzt dabei seinen Sendezähler zurück und hält gesammelte, schon früher gesendete Frames für ungesendet. Bestätigt hamterm sie sofort, ist die Bestätigung für ihn ungültig (hamterm bis 0.6.5 ignoriert sie, ein TNC kann mit FRMR oder Neuaufbau reagieren). hamterm bestätigt deshalb nur bis zum Frame, den die Gegenstelle nachweislich seit ihrer Wiederholung gesendet hat, und rückt mit ihren Wiederholungen nach; gesammelte Frames sparen dann keine Sendezeit, erscheinen aber sofort. Nur beim Probeversuch (genau der per REJ angeforderte Frame mit P=1, hamterm ab 0.6.6) wird sofort alles bestätigt. Geprüft in der Simulation (`no_stall_after_retransmit_with_smaller_window`), nicht mit echter Funkhardware.

**Nebenwirkung:** Ein neuer Frame, der zufällig genau den Inhalt des vorigen Frames mit derselben Nummer hat, wird nicht zurückgehalten, sondern wie ohne Sammler wiederholt angefordert.

## Dateiübertragung (AutoBIN, //COMP)

- **OpenBCM kann //COMP nicht.** Die Huffman-Kompression „//COMP“ ist im OpenBCM-Quelltext nur vorbereitet und abgeschaltet. Zur Box daher „Keine“ oder „ZIP“ wählen; //COMP nur zu TNT, LinPac, GP oder hamterm.
- **Abbruch:** hamterm sendet nach „Abbrechen“ in beiden Richtungen `#ABORT#` und beachtet es auch, wie Paxon. Andere Programme kennen es mitten in den Daten eventuell nicht (OpenBCM laut Quelltext nicht): Beim Senden wartet die Gegenstelle dann weiter auf die angekündigten Bytes; die Verbindung trennen. Beim Empfang schickt sie die Datei zu Ende, hamterm verschluckt den Rest. Dieses Schlucken endet mit dem letzten angekündigten Byte, mit `#ABORT#` der Gegenstelle (hamterm schließt damit ab) oder nach 6 s ohne Frame von ihr; Text, den sie bis dahin sendet, fehlt im Terminal. Über ein externes Modem (ARDOP, VARA) gibt es keine Framegrenzen: Dort und beim automatischen Mailabruf gilt ein empfangenes `#ABORT#` mitten in den Daten als Dateiinhalt; bricht der Sender ab, endet der Empfang erst nach 120 s ohne Daten, und auch das Schlucken nach eigenem Abbruch endet erst nach 120 s Ruhe. Bei //COMP sendet hamterm nach einem Abbruch kein `//COMP 0` (es käme bei der Gegenstelle als Daten an); hamterm schaltet nur bei sich aus und entpackt Empfangenes weiter, bis die Verbindung endet.
- **Empfang:** Dateien über 10 MB: Senden ist gesperrt, angekündigte Dateien lehnt hamterm mit `#NO#` ab. Ein Zeilenende CR LF der Kopfzeile, das auf zwei Pakete verteilt ankommt, würde als Datenbyte gezählt (CRC-Fehler); OpenBCM sendet nur CR.
- **Programmende während einer Übertragung:** Die Übertragung endet als fehlgeschlagen, `*.part` und Temp-ZIP werden gelöscht. Nur bei einem Absturz kann eine `*.part`-Datei liegen bleiben.
- **Lange Dateinamen beim Senden:** Die Kopfzeile ist auf 78 Bytes begrenzt (OpenBCM); längere Namen werden gekürzt, die Endung bleibt.
- **//COMP nach einem Abbruch:** Wird ein Senden mit //COMP abgebrochen, schaltet hamterm nur bei sich aus und entpackt Empfangenes weiter, bis die Gegenstelle selbst `//COMP 0` sendet oder die Verbindung endet (die Gegenstelle packt ja weiter). Schaltet die Gegenstelle stillschweigend aus, kann etwa jedes 50.–100. ungepackte Paket versehentlich als gepackt gelten und verfälscht erscheinen. Abhilfe: nach einem Abbruch trennen (wird ohnehin empfohlen).


## DIDADIT, YAPP, 7plus

- **YAPP bei OpenBCM nur im Fileserver** (`FS`, `YGET`/`YPUT`), nicht für Mails. `BINMODE YAPP` wirkt beim Mail-Lesen nicht: Die Box nimmt AutoBIN.
- **DIDADIT ohne Kompression und ohne `PART_MD5`.** OpenBCM-DIDADIT kennt keine Fristen; hamterm bricht nach 120 s ohne Antwort ab.
- **YAPP-Auto-Start** nur, wenn ein Paket mit `05 01` (SI) endet und davor höchstens Zeilenenden enthält (OpenBCM-Fileserver schickt bei `YGET` ein LF im selben Paket mit). SI nach anderem Text im selben Paket bleibt Text.
- **Fortsetzen beim YAPP-Upload zur Box** geht nur für Sysop; beim Empfang geht es für alle.
- **Nach einem abgebrochenen Empfang** verwirft hamterm eingehende Daten bis 5 s Ruhe. Startet die Gegenstelle in dieser Zeit neu, geht der Start verloren; erneut versuchen. Bei sehr frühem Abbruch eines YAPP-Sendens (bevor die Gegenstelle auf SI geantwortet hat) können 1-2 Steuerzeichen der Antwort im Terminal erscheinen.
- **Abbruch eines DIDADIT-Sendens vor `#OK#`:** hamterm verwirft danach bis 2 s Ruhe höchstens 256 Bytes (einen angefangenen Block bis zu seinem Ende), damit ein schon gesendeter START-Block nicht im Terminal erscheint. Text der Gegenstelle in dieser Zeit fehlt im Terminal.
- **Abbruch eines DIDADIT-Empfangs aus OpenBCM:** Die Box liest den ABORT erst nach dem letzten Block, sendet also die ganze Datei weiter und meldet danach „Expected FINACK/REQ/ECHO-REQUEST, got type 0x000B“ samt Prompt. hamterm verschluckt alles bis zu diesem ERR-Block; ohne ihn endet das Schlucken nach 6 s, in denen von der Gegenstelle kein Frame (auch keine Abfrage) kam. Bei großen Dateien bleibt das Terminal so lange still. Schneller geht es nur durch Trennen der Verbindung.
- **`#DIDADIT#` ohne INFO-Block** (z. B. zitiert): Folgt gewöhnlicher Text, erscheint er nach 10 s im Terminal; folgt nichts, wartet hamterm 60 s. So lange ist das Senden gesperrt.
- **7plus:** keine `.err`/`.cor`-Dateien, nur Version 2.x, höchstens 255 Teile (etwa 8 MB). Zeichen ab 0x80 müssen die Box (und jede Box auf dem Weg) unverändert passieren, sonst ist der Teil unbrauchbar. 7plus-Zeilen werden im Terminal ausgeblendet; ein kurzer Prompt ohne Leerzeichen/Zeilenende (z. B. `=>`) in einem unterbrochenen Teil erscheint erst mit dem nächsten Zeichen.
- **Ältere Mails** (vor dieser Version abgerufen) haben keine Rohbytes; 7plus-Zusammensetzen ist dort nur mit Latin-1/CP437-Konto-Zeichensatz zuverlässig.
- **Nicht gegen echte Systeme geprüft:** OpenBCM, TNT, LinPac.

## 1200 Baud: unnötige Wiederholungen mit den Vorgabe-Zeitgebern (behoben)

**Behoben in 5b:** T1 kommt aus einem Laufzeit-Modell (Grundzeit + Zeit je Byte auf der Strecke ± Schwankung). Solange nur gleich lange Pakete gemessen wurden, rechnet es mit 1200 Baud (8,3 ms je Byte), auf schnelleren Strecken (AXUDP) höchstens mit der gemessenen mittleren Zeit je Byte, damit T1 dort nahe der Messung liegt; nach einer Wiederholung bleibt der verdoppelte T1 in Kraft, bis wieder eine gültige Messung kommt (Karn-Regel mit Backoff). Gemessen wird je Schub das letzte Paket mit allen Byte davor, weil auf Simplex-Funk die Bestätigung erst nach dem ganzen Schub kommt. Geprüft in der Nachbildung (8-KB-Datei, 1200 Baud, ohne Verlust, Vorgabewerte T1 Start 3 s, Mindestwert 1 s): getrennte Kanäle je Richtung ohne unnötige Wiederholung (vorher 32), Übertragung 63 s statt 126 s; gemeinsamer Kanal (Simplex) ebenfalls ohne Wiederholung, 67 s. Dazu ein Test im AX.25-Kern mit einer Gegenstelle, die erst nach dem ganzen Fenster bestätigt: gelernte Zeit je Byte 8,3 ms, T1 für ein volles Fenster 9,4 s. Nicht mit echter Funkhardware geprüft.

## Phase 5b: nur nachgebildet geprüft

- **Keine echte Funkstrecke.** Alle Zahlen zu T1, Fenster, Chat-Laufzeit, Packen, Fortsetzen und Bildern stammen aus der Nachbildung (UDP auf 127.0.0.1 mit Sendedauer je Paket nach `Länge × 8 / Baudrate`, festem Verlust-Zufall). Die Nachbildung kennt keine Kollisionen, keinen Sendevorlauf (TXDELAY), kein Umschalten zwischen Senden und Empfangen, kein Rauschen außer ganzen verlorenen Paketen und keine Digipeater-Laufzeiten; echte Strecken schwanken stärker.
- **Bildkarte in der WebView:** Dass die Karte ein teilweise empfangenes progressives JPEG in Windows WebView2 und Linux WebKitGTK sauber (ohne Flackern oder Verzerren) schärfer zeigt, wurde in der echten Anzeige nicht gesehen; geprüft sind nur die Daten (Vorschau-URL, abgeschlossenes JPEG) und die Oberflächentests.
- **Datei auf das Fenster ziehen:** nur mit nachgebildeten Ereignissen getestet, nicht mit echtem Ziehen aus Explorer oder Dateimanager.
- **Tests nur unter Windows gelaufen.** Nur unter Unix laufende Tests (Rechte, Eigentümer des Bild-Zwischenordners, Verknüpfungen) und die Pakete für armhf/arm64 wurden hier nicht ausgeführt; das prüft die CI bzw. der Nutzer.
- **Fortsetzen** gilt nur zwischen hamterm-Stationen ab Modus-Version 2 und nur für dieselbe Datei und dieselbe Art des Stroms; ändert sich die Datei oder ihre Packart, beginnt die Übertragung neu. Teildateien bleiben im Download-Ordner liegen, bis die Übertragung gelingt, „Teildatei verwerfen“ gewählt wird oder sie älter als 7 Tage sind: dann löscht hamterm sie beim nächsten hamterm-Dateiangebot (Version 2), das ankommt.
- **Gepackter Chat** hilft bei kurzen deutschen und englischen Funktexten (Nachbildung: 40 Zeichen → 26 Byte statt 40 Byte roh bzw. 44 Byte mit //COMP). Nicht packbarer Text (Base64, Emoji-Folgen) geht roh; der Gewinn hängt vom Text ab.

## Phase 5c: nur nachgebildet geprüft

- **Keine echte Funkstrecke.** Die Zahlen zu Handshake (A→B 167 Byte, B→A 180 Byte, je 2 Pakete), Prüfzeichen und verschlüsseltem Chat/Datei stammen aus der Nachbildung (UDP auf 127.0.0.1, Sendedauer nach `Länge × 8 / Baudrate`, fester Verlust-Zufall). Kollisionen, Sendevorlauf und Rauschen kennt sie nicht.
- **Passwortspeicher unter Linux:** Ob beim ersten Start (Stationsschlüssel anlegen) eine Abfrage des Schlüsselbunds erscheint und wie sie aussieht, ist nicht geprüft. Ist der Passwortspeicher gesperrt oder nicht vorhanden, läuft der Modus höchstens in Version 2 (ohne Signatur) und Verschlüsselung ist nicht verfügbar.
- **Argon2 (64 MiB) beim Export/Import des Stationsschlüssels:** Die Dauer auf dem Raspberry Pi ist nicht gemessen; auf dem Pi mit wenig Arbeitsspeicher kann der Import spürbar warten.
- **Nur unter Unix laufende Tests** (Dateirechte u. Ä.) und die Pakete für armhf/arm64 wurden hier nicht ausgeführt; das prüft die CI bzw. der Nutzer.
- **Verschlüsselte Mail** ist nur gegen die nachgebaute Box geprüft, nicht gegen eine echte OpenBCM-Box: Ob Zeilenumbruch, Zeilenlängen und Betreff-Umschreibung der echten Box den Umschlag unversehrt lassen, ist offen. Mails an Rubriken verlassen sich auf dieselbe Box.
- **Verschlüsselte empfangene Mails** sind nur über den äußeren Betreff („Secure Message“ mit Mail-ID) durchsuchbar, nicht über Inhalt oder echten Betreff.
- **Mail verschlüsselt an eine Person** geht nur mit bekanntem Schlüssel der Station: Wer den Schlüssel der Gegenstelle nicht kennt, kann nicht verschlüsselt schreiben.
- **Blöcke fehlen / falsches Prüfzeichen** sind nur mit eingespeisten Blöcken geprüft, nicht mit einem echten Angreifer auf der Frequenz.
- **Signatur beweist den Besitz des Schlüssels, nicht die Person:** Der erste Kontakt bleibt „unbestätigt“, bis der Prüfcode auf einem zweiten Weg verglichen wurde. Wer den Prüfcode nie vergleicht, ist beim ersten Kontakt nicht gegen einen Mann in der Mitte geschützt.
- **Rechtslage:** Verschlüsselung im Amateurfunk ist nur in bestimmten Fällen und Ländern erlaubt; hamterm schaltet sie nur nach Rechtshinweis frei, die Verantwortung liegt beim Nutzer.

## Soundkarte

- **Erst mit wenigen Geräten erprobt.** 1200 Bd lief am ICOM IC-705 über USB, 1200 bis 9600 Bd an einem weiteren Funkgerät. Andere Geräte, Tonkarten und PTT-Schaltungen können sich anders verhalten.
- **IC-705 über 1200 Bd:** Höhere Baudraten gelangen mit dem IC-705 bisher nicht, vermutlich wegen seiner internen Filter.
- **FX.25:** Die Fehlerkorrektur ist mit Dire Wolf 1.8.1 in beide Richtungen über Tondateien gegengeprüft. Ein Frame muss in einen Block passen: Paclen höchstens etwa 200 (16 Prüfbyte), 180 (32) oder 150 (64), längere Frames gehen ohne Korrektur hinaus.
- **Frist beim Schließen:** Beim Ausschalten des Ports oder Beenden von hamterm gehen wartende Frames (z. B. DISC) höchstens 3,5 s lang noch hinaus; eine dann laufende Aussendung wird abgebrochen und die PTT ausgeschaltet. Was nicht mehr hinausgeht, wird verworfen (Hinweis im Monitor).
- **Port-Werte nur mit Neustart:** Sendepegel, TXDELAY und die übrigen Werte des Ports gelten nach dem Speichern; das startet den Port neu und trennt offene Verbindungen. Den Pegel während einer Aussendung zu verstellen ist nicht möglich.

- **Gleiche Abtastrate nötig:** Ein- und Ausgabegerät müssen dieselbe Abtastrate anbieten; hamterm rechnet nicht um. Sonst meldet der Port einen Fehler, der beide Raten nennt.
- **Gleiche Geräte nicht unterscheidbar:** Zwei gleiche USB-Codecs mit demselben Namen lassen sich nicht auseinanderhalten.
- **Starkes Pegelgefälle zwischen den Tönen:** Ein Pegelunterschied von etwa ±6 dB zwischen den beiden Tönen („Twist“) zusammen mit starkem Rauschen verschlechtert die Dekodierung. Das ist eine Grenze des Verfahrens, wie beim ursprünglichen afskmodem.
- **Empfang nach dem Senden:** Nach dem eigenen Senden ist der Empfang etwa 100 ms taub (Eingangslatenz).
- **Raspberry Pi und 32-bit-PC:** Die Soundkarte ist dort noch nicht an echter Hardware geprüft, auch nicht, ob die Rechenleistung für mehrere Modems reicht.
- **PTT über CM108 ungeprüft:** Die PTT-Art „CM108/CM119 (GPIO)“ ist nur mit nachgebildetem Gerät geprüft, noch an keinem echten Interface; unter macOS gibt es sie nicht.
- **CM108 hält den Zustand:** Der Chip behält den zuletzt gesetzten GPIO-Pegel. Endet hamterm beim Senden unerwartet (Absturz, Prozess beendet), bleibt der Sender an, bis der USB-Stecker gezogen wird. hamterm schaltet die PTT beim Öffnen und Schließen des Ports aus; der Sendezeitbegrenzer (TOT) des Funkgeräts sollte trotzdem an sein.
- **CM108 nach dem Umstecken:** Das Gerät wird über die USB-Buchse wiedererkannt. An einer anderen Buchse muss es unter PORTS neu gewählt werden. Zwei Ports können sich ein CM108 nicht teilen, auch nicht mit verschiedenen GPIO-Pins.

## Externes Modem (ARDOP, VARA)

- **Nur gegen ein nachgebautes Modem geprüft.** Weder mit echtem ardopcf oder VARA noch mit Funkgerät erprobt; Befehle, Meldungen, PTT-Verhalten und Zeitgrenzen können sich in der Praxis anders zeigen.
- **Eine Verbindung je Modemport.** Ein zweiter Verbindungswunsch auf demselben Port wird abgelehnt.
- **Digipeater werden über Modemports nicht unterstützt;** weiter geht es über Knoten (`C …` nach dem Verbinden).
- **Baken und APRS gehen nicht über Modemports.**
- **Langsame Strecken:** YAPP und DIDADIT brechen ab, wenn weniger als etwa ein Block je 120 s durchkommt.
- **„Zugestellt“** richtet sich nach dem vom Modem gemeldeten Sendepuffer und kann in Einzelfällen zu früh erscheinen.
- **Nach dem Verbindungsende (ARDOP)** können Daten, die schon im Netzwerkpuffer zum Modem lagen, trotz des Löschbefehls noch beim Modem ankommen; im ungünstigen Fall erreichen einzelne Bytes die nächste Gegenstelle.
- **Selbst gestartetes Modemprogramm:** Unter Windows beendet hamterm ein selbst gestartetes Programm nach kurzer Frist hart; ein schon laufendes bleibt unberührt. Unter Linux bittet hamterm es zuerst, sich zu beenden (SIGTERM), und beendet es erst nach kurzer Frist hart; das gilt für die ganze Prozessgruppe, also auch für ein über wine gestartetes VARA (mit echtem wine nicht geprüft). Sendet das Modem beim Schließen noch, wartet hamterm vorher bis zu 2 s, bis es aufhört.
- **Rückfrage zum Modemprogramm:** Sie zeigt nur ASCII-Zeichen und lateinische Buchstaben unverändert, alles andere als `\u{…}`. Portname (höchstens 40 Zeichen), Programm und Argumente (je höchstens 300) dürfen nicht länger sein, sonst speichert hamterm nicht.
- **Sicherung einspielen:** Programmpfad und Argumente werden nicht aus der Sicherung übernommen (außer sie stimmen mit den schon eingetragenen überein); unter PORTS neu eintragen.
- **Eigene Rufzeichen beim Modem:** wie bei Packet Radio nur die SSIDs der Unterkonfigurationen des Ports, das Rufzeichen ohne SSID nur mit SSID 0. Anrufe an andere Rufzeichen bricht hamterm ab.
- **Höchstens 11 eigene Rufzeichen (ARDOP)** (das erste und 10 weitere) meldet hamterm beim Modem an; für die übrigen steht ein Hinweis im Monitor. Ob das Modem so viele annimmt, ist an einem echten Modem noch nicht geprüft.
- **Die TCP-Schnittstelle des Modems hat keinen Zugangsschutz.** Wer Adresse und Befehlsport erreicht, kann das Modem steuern und senden lassen. Nur auf dem eigenen Rechner oder im eigenen Netz verwenden.
- **Höchstsendezeit:** Schaltet hamterm die PTT, schaltet es sie nach spätestens 30 s Dauersenden aus (Meldung im Monitor), ebenso, wenn das Modem nach dem Verbindungsende nicht binnen 3 s selbst aufhört zu senden.
- **VARA: Befehle nachgebaut.** Die Steuerschnittstelle von VARA (Software von EA5HVK) ist nicht offiziell beschrieben; hamterm bildet sie nach öffentlich zugänglichen Quellen nach.
- **VARA: höchstens 5 eigene Rufzeichen.** Lehnt VARA die Liste ab, meldet hamterm nur das erste an; ein Hinweis steht im Monitor.
- **VARA: Sendepuffer nach Verbindungsende.** hamterm verwirft seine noch nicht gesendeten Daten, VARA hat aber keinen Befehl zum Löschen des eigenen Sendepuffers: Schon an VARA übergebene Bytes können noch hinausgehen.
- **VARA: keine Repeaterwege** (`VIA`), keine besonderen Sitzungsarten und kein Chat.
- **VARA: PTT** entweder in VARA oder in hamterm einstellen, nicht in beiden.

## Phase 6a: KISS nur nachgebildet geprüft

- **Nur nachgebaute Gegenstellen.** KISS über TCP und KISS seriell sind nur gegen nachgebaute TNCs (lokaler TCP-Server, nachgebautes serielles Gerät) und mit zwei Engines über einen nachgebauten Funkweg geprüft. Echtes Direwolf, TH-D72, TH-D75, die Kenwood-Treiber und Bluetooth wurden nicht ausprobiert; die Befehlsfolgen der Kenwood-Profile (TH-D72: `TC 1`, `TN 2,x`, `HB`, `KISS ON`, `RESTART`; TH-D75: `AS`, `TN 2,x`) wurden einmal per Terminal an einem TH-D72 und einem TH-D75 nachvollzogen, aber nicht im laufenden hamterm; dass `AS` beim TH-D75 die Funk-Datenrate (Menü 505) ist, ist nicht dokumentiert. Pausen und Abläufe können bei anderen Geräten oder Firmware abweichen (Profil „Eigene Befehle“ als Ausweg). Beim Neustart eines seriellen Ports (Speichern geänderter Einstellungen, Ausschalten) wartet hamterm vor der Ausstiegsfolge, bis die zuletzt gesendeten Frames nach seiner Schätzung (Länge, Funk-Datenrate, TXDELAY) ausgesendet sind, höchstens 10 s; beim Beenden von hamterm wartet es dafür und für die Ausstiegsfolge höchstens 6 s (Fenster schon geschlossen), danach endet der Prozess auch ohne sie.
- **KISS-Parameter nur schreibbar.** TX-Delay, Persistenz, Slot-Zeit, TX-Tail und Vollduplex sendet hamterm nur, wenn beim Port „Parameter des Geräts verwenden“ abgewählt ist (ab Phase 6b). KISS kennt keinen Befehl zum Auslesen; welche Werte das Gerät bzw. Direwolf tatsächlich verwendet, kann hamterm nicht anzeigen. Empfangene KISS-Befehle (kein Datenrahmen oder anderer Kanal) werden verworfen und höchstens als Debug-Eintrag gemeldet.
- **TH-D75: TNC hängt beim DIDADIT-Empfang mit 9600 Bd (beobachtet 06.12.2026).** Zweimal beim Holen derselben Binärmail von OE2XZR, einmal mit, einmal ohne Abbruch: Das Gerät empfängt und sendet nicht mehr, im Display steht „STA“, die Tasten reagieren nicht; das Funkteil antwortet weiter auf PC-Befehle, lehnt aber `TN 2,0` mit „N“ ab. Nur ein Neustart des Funkgeräts hilft. hamterm meldet das jetzt beim Einschalten des Ports. „STA“ bedeutet laut Handbuch des baugleichen TNC im TH-D74 „Pakete zum Senden liegen noch im Puffer“ (je 4 kByte Sende- und Empfangspuffer im KISS-Modus); normalerweise wartet der TNC nur auf einen freien Kanal. Im Hängezustand meldete das Gerät mit `BY` aber beide Bänder frei, und über USB antwortete es normal – es spricht also für einen hängenden TNC in der Firmware (1.03), nicht für einen belegten Kanal oder einen Überlauf der USB-Verbindung. Möglich ist, dass der dichte Strom langer Frames bei 9600 Bd den kleinen Puffer überfordert. Ursache noch offen; bis dahin für lange Übertragungen 1200 Bd versuchen.
- **Ein Port ist ein Kanal.** Mehrere Kanäle desselben Direwolf sind mehrere Ports mit je eigener TCP-Verbindung.
- **KISS über TCP hat keinen Zugangsschutz.** Wer die Adresse und den Port erreicht, kann senden und mithören. Nur im eigenen Netz oder über VPN verwenden; bei nicht lokalem Host zeigt der Port-Dialog einen Hinweis.
- **Neuverbinden bei KISS über TCP:** Pause 2 s, bei Misserfolg verdoppelt bis 30 s. Frames, die in dieser Zeit gesendet werden, gehen verloren (der AX.25-Kern wiederholt, eine Verbindung kann dabei aber auch ablaufen). Unter Windows kann „Direwolf läuft nicht“ als „keine Antwort innerhalb von 5 s“ erscheinen statt „Verbindung verweigert“.
- **Seriell: Sende-Latenz bis etwa 100 ms,** weil Lesen und Schreiben in einem Thread laufen; bei 1200 Bd unerheblich, bei 9600 Bd gering.
- **Kenwood-Einschaltfolge dauert gut eine Sekunde** (TH-D74/D75 etwa 2 s, weil hamterm dort zusätzlich `ID`, `FV` und `BY` für die Gerätemeldung im Port-Menü abfragt; „Kanal frei/belegt“ gilt nur für den Moment des Einschaltens); Funk-Frames in den 500 ms nach `RESTART` gehen verloren. Antworten des TNC während der Folge werden nur als Debug-Text gezeigt.
- **Der TH-D72 bleibt im KISS-Modus, wenn hamterm hart beendet wird** (Absturz, Prozess beenden, Kabel vorher abgezogen): Die Ausstiegsfolge `C0 FF C0` wird nur beim geordneten Schließen gesendet. Dann das Gerät aus- und einschalten.
- **Windows: „belegt“ nicht sicher erkannt.** Windows meldet „nicht gefunden“ und „Zugriff verweigert“ (belegt) gleich; hamterm unterscheidet nach der Liste der vorhandenen Ports. Nicht mit echter Hardware geprüft. Der Hinweis zur Gruppe `dialout` steht im Formular auf allen Systemen, auch unter Windows.
- **Linux/Pi: Port-Liste über sysfs** (ohne `libudev`, damit die Pakete für armhf/arm64 ohne Zusatzbibliothek laufen). Erfasst werden USB-, Pi-UART- und `rfcomm`-Geräte; ein Gerät, das dort fehlt, lässt sich von Hand eintragen. Unter Linux nicht ausgeführt.
- **Unbekannte Port-Art in der Einstellungsdatei** (z. B. aus einer neueren Version): hamterm verwirft nur diesen Port mit einem Hinweis, die übrigen Ports und Einstellungen bleiben erhalten.
- **Doppelte Ports in einer von Hand bearbeiteten Datei** werden beim Laden nicht entfernt; der zweite scheitert beim Öffnen als belegt. Das Speichern in der Oberfläche lehnt Doppelte ab.

## Mail-Anhänge senden

- hamterm sendet Anhänge als MIME-Mail (Text plus base64) per SMTP an die Box. Persönliche Mails an sich selbst kommen über POP3 samt Anhang sauber an (geprüft 2026-12). Wie Empfänger am Packet-Terminal oder über Weiterleitung zu anderen Boxen die Mail sehen, ist nicht geprüft. Anhänge daher nur an persönliche Mails (Rufzeichen), nicht an Rubriken; für Dateien an Rubriken bleibt „Datei als 7plus senden“.
- Zusammen höchstens 1 MB; nicht zusammen mit Verschlüsseln.

## Phase 7a: Mail über Funk

- **OpenBCM.** Für BPQMail und FBB siehe Phase 7b.
- **Funkzeit-Schätzung fest 1200 Bd.** Die Schätzung bei „Verzeichnis vollständig holen“ rechnet immer mit 1200 Bd, unabhängig vom Port.
- **Weg über einen Knoten nur nachgebildet geprüft.** Die Weiterleitung über einen Knoten (Verbinden via) ist nur in der Simulation getestet, nicht mit echter Digipeater-/Knoten-Weiterleitung.
- **Neu nummerierte Box:** Nach einer Neunummerierung in der Box können Funk-Titel und TCP-Artikel nebeneinander erscheinen. Der Funkweg erkennt die Neunummerierung (unter der höchsten bekannten Nummer steht nicht mehr dieselbe Mail bzw. die Rubrik endet unter der zuletzt gesehenen Nummer) und ordnet die letzten N Einträge neu zu; ältere gespeicherte Einträge verlieren dabei ihre Box-Nummer („Über Funk holen“ geht für sie erst nach einem TCP-Abgleich bzw. gar nicht), offene Lücken der Rubrik werden verworfen. Geprüft nur mit der simulierten Box.
- **Mail-Sitzung reagiert auf nichts:** Während des Funk-Abgleichs beantwortet hamterm in der Sitzung zur Box nur die Anmeldeabfrage beim Aufbau; Zeilen wie `#BIN#`, `//COMP 1`, `//…`-Befehle oder `*** reconnected to` im Mail-Text lösen nichts aus.
- **Trennlinie im Mail-Text:** Enthält eine Mail eine Trennlinie mit gültiger Kopfzeile darunter, verwirft hamterm die Antwort auf den Block und liest die Mails einzeln (mehr Funkzeit, ein Hinweis im Bericht).
- **Lokal gelöschter, nicht eindeutiger Titel:** Er kann nach einem TCP-Abgleich wieder erscheinen, bis der Funkweg ihn löscht; eine vorgemerkte Löschung kann auf dem TCP-Weg länger offen bleiben.
- **Binärmails über Funk:** Mails mit `(BIN)` in der Box-Liste holt hamterm über Funk nur auf ausdrücklichen Wunsch („Über Funk holen …“ mit Rückfrage), nie im normalen Abgleich. Die Box schickt sie je nach Einstellung des Kontos (`ALTER BINMODE`) als DIDADIT- oder AutoBIN-Übertragung; die Größe steht erst bei Beginn fest. AutoBIN über die Mail-Automatik ist nur gegen die Test-Box geprüft, nicht an einer echten Box. Die Datei landet im Download-Ordner und hängt danach als Anhang an der Mail. Abbrechen verwirft die Teildatei (kein Fortsetzen) und beendet den Lauf mit Trennen; die Box sendet bis dahin weiter (siehe DIDADIT). Steht `(BIN)` nicht in der Liste, erkennt hamterm die Übertragung beim normalen Lesen erst, wenn nach der Ankündigung 10 s weder Daten noch der Prompt kommen; dann endet der Lauf, die Mail bekommt `(BIN)` und lässt sich danach von Hand holen. Ein Absender kann eine Textmail mit `(BIN)` betiteln; sie wird dann ebenfalls nur auf Wunsch geholt.
- **Kurzer Lauf „Jetzt holen“:** Der Text kommt bei sehr kurzem Lauf eventuell erst nach erneutem Öffnen der Mail zum Vorschein.
- **Erster Funk-Lauf:** Er listet je Rubrik nur die letzten N Einträge (Titel je Rubrik, ab Werk 30); der Rest bleibt als Lücke.
- **Nicht über Funk:** Nicht eindeutig sendbare 7plus-/Inhaltsschutz-Mails warten auf TCP. Mails mit Anhang ebenso, außer sie werden von Hand freigegeben („Über Funk senden …“ mit geschätzter Funkzeit).
- **Anhang über Funk senden:** Die Box nimmt je Mail genau eine Datei (per DIDADIT im Texteingabe-Modus, nachvollzogen am Mitschnitt vom 05.12.2026); mehrere Anhänge gehen als eine ZIP-Datei „anhang.zip“. Die Funkzeit ist mit 80 Byte/s (1200 Bd) geschätzt. Bricht die Übertragung ab, ist unklar, ob die Box die Mail hat: die Mail wird angehalten (wie bei unklarer Zustellung) und der Lauf endet mit Trennen. Den Titel setzt die Box selbst mit `(BIN)` davor. Geprüft mit der simulierten Box und zwischen zwei hamterm, nicht im laufenden Programm an der echten Box.

## Phase 7b: BPQMail und FBB

- **Nur gegen Simulation geprüft:** Der Abgleich mit BPQMail und FBB ist nur gegen simulierte Boxen getestet, nicht an einer echten Box.
- **FBB nur Englisch und Deutsch:** Andere Sprachen der Box werden nicht erkannt. Die deutschen Texte stammen aus einer Sprachdatei von 1997; echte Boxen können abweichen.
- **Löschen ohne bekannte Funk-Nummer:** Eine Mail, deren Nummer in der Box hamterm nicht kennt, lässt sich über Funk nicht löschen; die Löschung bleibt vorgemerkt, der Bericht nennt die Zahl wartender Löschungen.
- **Fenster von 100 Nummern:** Beim ersten Lauf und nach langer Pause liest hamterm nur die letzten 100 Nummern; ältere Nachrichten werden übersprungen.
- **Rubriken mit Ziffer:** Eine Rubrik mit Ziffer im Namen (z. B. 70CM), die hamterm nicht als Rubrik kennt (nicht in der Rubrikenliste), geht beim Senden als persönliche Mail (SP) statt als Rubrik-Beitrag (SB).
- **FBB-Rubrikenfilter (LC):** Ob ein im Konto gesetzter LC-Filter auch die Liste `L n-` einschränkt, ist an einer echten Box nicht geprüft (laut Quelltext ja: dann fehlen Rubriken). hamterm ändert den Filter nicht; zeigt die Box einen Filter an, nennt der Bericht ihn.
- **Seitenumbruch-Texte:** Die Aufforderungen bei aktivem Seitenumbruch stammen aus Quelltext und Sprachdateien; die tatsächlichen Texte echter Boxen sind nicht geprüft.
- **BPQ bei Direkt-Connect:** Ob beim direkten Connect auf das Applikations-Rufzeichen eine Zeile vor der SID kommt, ist offen (hamterm erkennt die SID auch nach solchen Zeilen); ebenso die genauen Monatsnamen und Versionsziffern echter Boxen.

## Englische, italienische, spanische und französische Oberfläche: Meldungen teils deutsch

Meldungen aus dem Rust-Teil entstehen deutsch und werden in der Oberfläche übersetzt (`ui/src/lib/engineText.ts`, Tabelle in `ui/src/lib/engineMessages.ts`). Debug-Zeilen im Monitor, die Protokolldatei und seltene interne Fehler bleiben deutsch, ebenso Texte, die Betriebssystem oder Gegenstelle liefern. Eine neue Meldung erscheint erst übersetzt, wenn sie in der Tabelle steht; ein Test meldet Vorlagen, die es im Rust-Teil nicht mehr gibt.

## Mehrere Rufzeichen und Mail

Kontakte sind für alle eigenen Rufzeichen gemeinsam; Anmeldedaten und Mail gibt es je eigenem Rufzeichen.

- **Rubriken je Rufzeichen getrennt:** Abonnieren zwei Rufzeichen dieselbe Rubrik auf derselben Box, wird sie doppelt übertragen und doppelt gespeichert.
- **Abgleiche nacheinander:** Die Abgleiche aller Rufzeichen laufen einer nach dem anderen. Ein langer Funk-Abgleich lässt TCP-Abgleiche anderer Rufzeichen warten.
- **Mails sind nicht in der Sicherung.** Eine Sicherung enthält Einstellungen und Schlüssel, aber keine Mails; sie liegen nur im lokalen Spiegel.
- **Rufzeichen umziehen:** Ports, Gruppenschlüssel, Texte, gespeicherte Schlüssel und Prüfcodes der Gegenstellen, andere Kontakte und globale Einstellungen ziehen nicht mit; nach dem Import die Ports zuordnen und bei Mail über Funk den Mail-Port in Optionen → Mail prüfen. Der Import ist bei offener Verbindung oder laufendem Mail-Abgleich gesperrt, der Export nicht. Die Sicherung vor dem Einspielen enthält keine Mails: Ersetzen löscht alle Mails des Rufzeichens hier und übernimmt die der Datei, die bisherigen lassen sich daraus nicht zurückholen (vorher ggf. eine vollständige Sicherung anlegen). Das alte Rufzeichen bleibt am alten Rechner, bis man es selbst löscht.
- **Absturz mitten im Import:** Bei einem Fehler wird alles zurückgesetzt; stürzt hamterm hart mitten im Import ab, die automatische Sicherung vor dem Einspielen selbst einspielen.

„Bei Bedarf andere SSID“ wählt jetzt nur aus den SSIDs der Unterkonfiguration. Wer bisher „nur eigene SSID“ erreichbar hatte, hat nach dem Update eine Unterkonfiguration mit genau dieser SSID; für zweite Verbindungen zur selben Gegenstelle weitere SSIDs in die Unterkonfiguration legen.

## Monitor: Kopieren

- **Markierung, die außerhalb der Monitor-Liste beginnt** (z. B. Strg+A mit Fokus außerhalb der Liste oder Ziehen von der Seite in die Liste), kopiert der Browser unverändert; das Format von hamterm gilt nur bei Markierungen, die in der Liste beginnen.
