# Änderungen

Was sich von Version zu Version ändert, in Kurzform. Beim Release erscheint der Abschnitt der Version auch als Text auf der GitHub-Release-Seite. Bekannte Einschränkungen: [docs/bekannte-einschraenkungen.md](docs/bekannte-einschraenkungen.md).

## Noch nicht veröffentlicht

### Neu
- **Kenwood TS-2000:** Das Handbuch beschreibt jetzt, wie du den eingebauten TNC des TS-2000 als Port verwendest, mit 1200 und 9600 Baud.
- **APRS – Absender ignorieren:** Unter OPTIONEN › APRS › Filter trägst du Rufzeichen ein, von denen du nichts sehen willst. Stationen, Objekte, Nachrichten, Bulletins und Notfallmeldungen dieser Absender blendet hamterm aus, Anfragen beantwortet es nicht. Achtung: Auch ein echter Notruf wird dann nicht gemeldet.

### Geändert
- **APRS – Menü Ansicht:** Spuren, Namen und Neu laden stehen jetzt im Menü „Ansicht“ über der Karte.
- **APRS – Optionen:** NET, Ports und Aufbewahren haben einen eigenen Bereich „Konnektivität“ gleich nach „Allgemein“.

## [0.10.4] – 2026-12-31

### Neu
- **Höhe, Geschwindigkeit und Messwerte als Diagramm:** Wählst du auf der APRS-Karte einen Ballon, ein Fahrzeug oder eine andere bewegte Station, zeigt hamterm den Verlauf von Höhe, Geschwindigkeit und Steigrate der letzten 24 Stunden, dazu Temperatur, Luftdruck, Luftfeuchte, Spannung und Telemetriekanäle, wenn sie in der Bake stehen. Fährst du mit der Maus über ein Diagramm, markiert ein roter Punkt die Stelle auf der Karte.
- **Handbuch auf Italienisch:** Alle Seiten gibt es jetzt auch auf Italienisch, mit Bildern der italienischen Oberfläche. Der Hilfe-Knopf und „Handbuch“ in der Programm-Info öffnen es, wenn hamterm auf Italienisch eingestellt ist.

### Geändert
- **„Backup & Restore“ in den OPTIONEN:** Der Punkt „Backup“ unter „Programm“ heißt jetzt so, weil du dort auch eine Sicherung wieder einspielst.

### Behoben
- **TERMINAL wechselt schnell zu Tabs mit langem Verlauf:** Bei vielen tausend Zeilen dauerte es mehrere Sekunden, bis der Inhalt eines Tabs erschien. Jetzt berechnet hamterm nur noch den sichtbaren Teil; bei 13.500 Zeilen dauert der Wechsel unter Linux statt fast fünf Sekunden etwa eine.
- **Zwei Ports auf derselben Frequenz stören sich nicht mehr:** Hörten zwei Ports dieselbe Frequenz, zum Beispiel Soundkarte und Handfunkgerät, antwortete beim Trennen auch der unbeteiligte Port. Beide sendeten gleichzeitig, und die Gegenstelle musste das Trennen wiederholen. Einen Anruf nahmen sogar beide an. Jetzt antwortet nur der Port, über den die Verbindung läuft, beim Anruf der erste. Ruft dieselbe Station über einen anderen Weg, etwa Funk statt HAMNET, wird sie weiterhin sofort angenommen. Hört der zuständige Port die Rufe nicht, übernimmt nach zwei überhörten Rufen der andere.
- **Installation auf Raspberry Pi OS 32-Bit „Trixie“:** Das Paket ließ sich dort nicht installieren („libgtk-3-0 ist nicht installierbar“). Für diese Ausgabe (Debian 13) gibt es jetzt ein eigenes Paket mit der Endung `_armhf-trixie.deb`; für „Bookworm“ (Debian 12) bleibt `_armhf.deb`.

## [0.10.3] – 2026-12-30

### Geändert
- **Dezimalgrad wie in Kartendiensten:** Koordinaten in Dezimalgrad stehen jetzt als `48.12345, 13.12345`, Süd und West mit Minuszeichen. So lassen sie sich direkt in Kartendienste einfügen, auch mit „Position kopieren“ in der Notfallwarnung. Die anderen Formate behalten N, S, E und W; eingeben kannst du beide Schreibweisen.
- **Emojis im Terminal besser erkennbar:** Ein Emoji mitten im Text erscheint jetzt so groß wie bisher ein einzelnes, und ein Emoji allein in seiner Zeile noch etwas größer.
- **Port-Parameter bei laufender Verbindung ändern:** PACLEN, MAXFRAME, N2, T1 und T3 gelten nach dem Speichern sofort auch für offene Verbindungen; schon eingereihte Daten gehen noch in der bisherigen Paketlänge hinaus. Persistenz, Slot-Zeit, TX-Delay, TX-Tail und Sendepegel gelten ab der nächsten Aussendung. Bisher startete der Port dabei neu und trennte alles, bei der Soundkarte samt allen weiteren Modems. Neu gestartet wird nur noch, wenn du Gerät, PTT, Adresse oder Modem änderst oder bei KISS zu den Werten des Geräts zurückkehrst; hamterm warnt dann vor dem Trennen.
- **Antworten auf Fernsteuerbefehle richtig bezeichnet:** Vor diesen automatisch gesendeten Texten steht im TERMINAL jetzt „Automatische Antwort“ statt „Begrüßung“.
- **Schnellere Nachfrage auf vollem Kanal:** Bei der Soundkarte wartet hamterm mit einer Nachfrage, solange der Kanal belegt ist. Fremder Verkehr verlängert diese Wartezeit jetzt nur noch auf etwa das Doppelte, statt sie immer wieder anzuhalten. Insgesamt wartet hamterm nie länger als 30 Sekunden bis zur Nachfrage. Verlorene Texte werden dadurch auch dann bald wiederholt, wenn nebenher viel übertragen wird.
- **Später dazugekommene können bald mitlesen:** Im hamterm-Modus beginnt das Packen jetzt nach 15 Minuten neu, sobald wieder Text gesendet wird. Wer erst später zuhört oder ein Paket verpasst hat, sieht den Text im MONITOR damit spätestens dann statt erst nach rund 16.000 Zeichen. Entscheidend ist die Version der sendenden Station; ältere Versionen verstehen das ohne Änderung.

### Behoben
- **APRS-Spuren ganz sichtbar:** Bei häufig gemeldeten Objekten wie Wettersonden fehlte der Anfang der Spur, weil nur die letzten 500 Punkte blieben. Jetzt bleibt die Spur von der ersten empfangenen Meldung an, ältere Abschnitte werden gröber.
- **APRS-Objekt verschwindet nicht mehr kurz:** Meldeten zwei Stationen ein Objekt innerhalb einer Sekunde, galt die Position als „unplausibel“, und Objekt samt Spur fehlten bis zur nächsten Meldung auf der Karte.
- **TERMINAL hinkt bei viel Text nicht mehr nach:** Bei langen Verläufen brauchte die Anzeige für jedes Paket immer länger (bei 560.000 Zeichen fast eine Sekunde) und zeigte Empfangenes erst lange nach der Übertragung. Jetzt wird nur noch der neue Text aufbereitet, das geht in diesem Fall mehr als zehnmal so schnell.
- **Falscher Klartext im MONITOR:** Verpasste ein Port beim Mithören einer Verbindung im hamterm-Modus ein Paket, zeigte der MONITOR (und TRACE) danach oft Kauderwelsch als Klartext. Jetzt steht dort, dass der Text noch nicht lesbar ist, bis der Sender neu beginnt. Kommt das fehlende Paket noch, erscheint sein Text samt den wartenden.
- **Karte unter Windows:** Eine veraltete Kachel wurde manchmal nicht erneuert, wenn sie im selben Moment gelesen wurde. hamterm versucht es jetzt gleich noch einmal.

## [0.10.2] – 2026-12-29

### Neu
- **APRS-Objekte setzen:** „Objekt setzen“ im Bereich STATIONEN markiert Sammelplatz, Gefahrenstelle, Einsatzleitung, Relais und anderes auf der Karte aller. Vorlage wählen, in die Karte klicken, senden: einmal, alle 10 Minuten für 4 Stunden, alle 30 Minuten für 24 Stunden oder bis auf Widerruf, über Funk, NET oder beides. Vorher zeigt hamterm genau, was hinausgeht; ein Häkchen kennzeichnet Übungen, Namen anderer Stationen sind gesperrt. Ein Objekt ersetzt keinen Notruf.
- **Eigene Objekte im Blick:** „Deine Objekte“ lassen sich ändern, verschieben, sofort senden und beenden. „Beenden“ löscht sie auch bei den anderen Stationen, zur Sicherheit mit drei Löschmeldungen. Nach einem Neustart sendet hamterm erst weiter, wenn du zustimmst. Setzen und Löschen stehen im LOGBUCH, und `?APRSO` nennt anfragenden Stationen deine Objekte.

### Geändert
- **Bewegte Objekte auf der APRS-Karte:** Ein Klick auf den Namen eines Ballons zeigt jetzt wie bei Stationen mit Linien, wer ihn gehört hat. Dasselbe gilt für alle anderen Objekte, die mit Geschwindigkeit gemeldet werden, etwa Schiffe, Flugzeuge oder Paragleiter: Hier führen die Linien zu den Stationen, die sie melden. Sendet eine Station ihren Standort nicht, führt die Linie zu ihrem Gateway mit demselben Rufzeichen; ist auch dieser unbekannt, steht sie nur in der Liste.
- **Persistenz und Slot-Zeit** stehen jetzt in OPTIONEN → PORTS unter „Erweitert (AX.25-Parameter)“, mit empfohlenen Werten. „Standardwerte“ setzt sie mit zurück. Bei KISS sind sie einstellbar, wenn „Parameter des Geräts verwenden“ ausgeschaltet ist, bei weiteren Modems einer Soundkarte gelten die Werte des Grundports.

### Behoben
- **hamterm-Modus auf langsamen Wegen:** hamterm brach die Absprache beim Verbinden nach fester Zeit ab, auch wenn die Nachricht wegen Wiederholungen noch unterwegs war („Authentisierung: keine Antwort“). Jetzt zählt die Frist erst ab der Zustellung und richtet sich nach Laufzeit und Digipeatern. Am besten wirkt das, wenn beide Stationen diese Version haben.
- **Protokolldatei:** Beginn und Ende des hamterm-Modus samt Grund und jeder Neuaufbau einer bestehenden Verbindung werden jetzt festgehalten, damit sich ein Abbruch nachträglich klären lässt.
- **Windows-Installer:** Wählt man einen Ordner ohne Schreibrechte wie `Program Files`, erklärt der Installer das jetzt und bietet den üblichen Ordner an. Bisher kam „Fehler beim Überschreiben der Datei“, und nach „Ignorieren“ blieben eine Verknüpfung ohne Programm und ein Eintrag zurück, der sich nicht deinstallieren ließ. Einen solchen Eintrag räumt der neue Installer beim Start weg.

## [0.10.1] – 2026-12-29

### Neu
- **Uhrzeiten im TERMINAL:** Jetzt zeigen auch empfangene Zeilen ihre Ankunftszeit, klein am rechten Rand; mehrere Zeilen aus derselben Sekunde nur einmal. Zeiten eigener Zeilen stehen in der Akzentfarbe, alle anderen in Grau. Das Uhrsymbol oben rechts blendet die Uhrzeiten in allen Tabs und in beiden Stilen aus und wieder ein. Beim Kopieren empfangener Zeilen kommt die Uhrzeit nicht mit.
- **APRS-Bulletins senden:** „Neues Bulletin erstellen“ im Bereich BULLETINS sendet Rundsprüche an alle, als `BLN0–9`, als Ankündigung `BLNA–Z` oder an eine Gruppe. hamterm schlägt die nächste freie Kennung vor, teilt längeren Text auf mehrere Bulletins auf und zeigt vorher genau, was hinausgeht. Gesendet wird einmal, alle 20 Minuten für 4 Stunden oder stündlich für 4 Tage, über Funk, NET oder beides; ein Häkchen kennzeichnet jede Zeile als Übung.
- **Eigene Bulletins im Blick:** „Deine Bulletins“ stehen immer oben, mit nächster Sendung und Restzeit, und lassen sich ändern, sofort senden und beenden. Ist gerade kein Weg bereit, wartet hamterm und zeigt das an. Nach einem Neustart sendet es erst weiter, wenn du zustimmst. Die erste Aussendung steht im LOGBUCH.
- **TNC2 mit TheFirmware:** Neues Profil unter OPTIONEN → PORTS → „KISS seriell“ → „Einschaltfolge“: hamterm schaltet den TNC beim Öffnen selbst in den KISS-Modus. Mit echter Hardware noch nicht erprobt, Rückmeldungen sind willkommen.
- **Handbuch:** Neue Abschnitte, wie die Adressen von APRS-Bulletins aufgebaut sind (`BLN1`, `BLNA`, `BLN0FRA`), wie du die Echtheit einer heruntergeladenen Datei prüfst, wie du hamterm samt Daten entfernst und welche Verbindungen hamterm aufbaut.

### Geändert
- **APRS-Anfrage `?APRSP`:** hamterm sendet als Antwort weiterhin die Position als Bake und zusätzlich eine kurze Nachricht mit den Koordinaten an die fragende Station. Bisher erschien die Antwort dort nur auf der Karte.
- **Weitere APRS-Anfragen:** Auf `?APRSS` kommt der Status jetzt zusätzlich als Nachricht an die fragende Station. `?APRSM` antwortet ohne offene Nachrichten mit „No messages“ und nennt angehaltene oder aufgegebene. `?WX?` und `?IGATE?` beantwortet hamterm mit „No weather service active“ und „No IGate service active“.

## [0.10.0] – 2026-12-28

### Neu
- **Hinweis auf neue Versionen:** hamterm sieht höchstens einmal am Tag auf GitHub nach und zeigt eine neue Version oben neben dem Namen; „Über hamterm“ nennt die Neuerungen und öffnet die Release-Seite. Vor der ersten Abfrage fragt hamterm einmal nach. Es wird nichts von selbst heruntergeladen oder installiert, eine Version lässt sich überspringen, und ohne Internet bleibt die Prüfung still.
- **APRS-Notfallwarnung:** Meldet eine Station einen Notfall (Mic-E-Status „Emergency“, Symbol `\!`, Kennung `!EMERGENCY!` oder `!EM!` in Bake, Status oder einer Nachricht an dich), öffnet hamterm sofort die Karte bei ihr und zeigt eine Meldung mit Text, Position und Entfernung; ein Ton wiederholt sich bis zum Quittieren. Ein geänderter Text meldet sich erneut, dieselbe Bake nicht. `!TESTALARM!` erscheint als Probealarm in Orange und ersetzt keinen laufenden Notfall. Ein über Funk gehörter Notfall endet nur über Funk. Über Funk zählt jede Bake, über NET nur aus dem eingestellten Umkreis. Abschalten unter OPTIONEN → APRS → „Notfallwarnung“.
- **Notfälle im Logbuch:** Jeder empfangene APRS-Notfall steht rot hinterlegt im LOGBUCH, ein Probealarm orange, mit Text und Position; ein Klick zeigt den Ort auf der Karte. Das gilt auch bei ausgeschalteter Warnung.
- **Notfallsymbol für die eigene Station:** Wer unter OPTIONEN → APRS das Symbol `\!` wählt oder eine Notfallkennung in den Kommentar schreibt, bekommt einen deutlichen Hinweis, damit das nicht versehentlich passiert.
- **Schwerpunkt Notfallkommunikation:** „Über hamterm“ und das Handbuch sagen jetzt deutlich, dass hamterm speziell auch dafür entwickelt ist. Die neue Handbuchseite „Für den Notfall“ zeigt, wie du dich vorbereitest, übst und im Ernstfall vorgehst.
- **APRS-Bulletins:** Rundsprüche haben jetzt einen eigenen Bereich neben Stationen und Nachrichten: Warnungen zuerst, dann Allgemeines, Ankündigungen und Gruppen, je Absender eine Karte. Ein neuer Text ersetzt den alten, frühere bleiben abrufbar, und nicht mehr Wiederholtes rutscht nach unten. Voreingestellt sind 200 km Umkreis, „Alle“ zeigt den Rest.
- **US-Wetterwarnungen über APRS:** Warnungen im Format `NWS-…` erscheinen jetzt bei den Bulletins; bisher gingen sie verloren.
- **APRS-Gespräche als Liste:** NACHRICHTEN zeigt alle Gespräche mit letzter Nachricht, Zeit, Zustand und Zahl der ungelesenen, statt vieler Rufzeichen in einer Leiste. Ein Feld sucht darin und beginnt neue Gespräche.
- **APRS-Nachrichten:** Pfeil hoch und runter im Eingabefeld blättert durch die eigenen Nachrichten an diese Station, wie im TERMINAL, auch nach einem Neustart.

### Geändert
- **APRS-Anfragen beantworten:** Dieselbe Anfrage einer Station wird jetzt alle zehn Sekunden statt einmal je Minute beantwortet, insgesamt zehn in einer Minute statt in zehn. Auch `?APRS?` direkt an die eigene Station bringt die Position.
- **APRS-Anfragen senden:** Bekannte Anfragen wie `?APRSP` oder `?VER` gehen jetzt genau einmal und ohne Nummer hinaus, wie es der APRS-Standard vorsieht. Bisher verlangte hamterm eine Bestätigung und wiederholte sie bis zu 20-mal.

### Behoben
- **DIDADIT auf schlechter Strecke:** hamterm wartet nach der Ankündigung einer Datei jetzt bis zu 60 statt 10 Sekunden auf den ersten Block. Bisher konnte die Datei bei Wiederholungen als Text im Terminal landen.
- **Geräte anstecken:** Eine neu angesteckte Soundkarte, serielle Schnittstelle oder CM108-PTT erscheint jetzt von selbst im offenen Port-Formular. Bisher musste man OPTIONEN verlassen und wieder öffnen. „Neu einlesen“ steht auch beim Eingang der Soundkarte.
- **APRS-Nachrichten:** Ein langer Zustand wie „wartet · Versuch 10 von 20 · nächster 18:22“ bricht jetzt um, statt über den Rand der Nachricht hinauszuragen.
- **Soundkarte belegt:** Hält ein anderes Programm die Soundkarte offen, sagt hamterm das jetzt verständlich statt mit einer Windows-Fehlernummer. Auch ein offenes Fenster der Klangeinstellungen kann sie belegen.
- **APRS-Anfragen beantworten:** hamterm antwortet jetzt auch auf die Frage nach Programm und Version (`?VER`, `?APRSV`, `?ABOUT`); bisher erschien sie nur als gewöhnliche Nachricht.

## [0.9.9] – 2026-12-28

### Neu
- **Hilfe-Knopf:** Das „?“ rechts oben öffnet im Browser die Handbuchseite zur gerade offenen Ansicht; auch „Neue Verbindung“, „Datei übertragen“ und das Port-Formular haben einen eigenen, beim Port passend zur gewählten Anbindung. Deutsch öffnet das deutsche Handbuch, alle anderen Sprachen das englische.
- **Software der Station:** Nennt eine Station gleich nach dem Verbinden ihre Software (z. B. OpenBCM, BPQMail, FBB, (X)NET), steht sie samt Version als graues Abzeichen oben in der Info-Spalte.
- **Lizenz und Haftung:** „Über hamterm“ zeigt Urheber, Lizenz, Haftungsausschluss und Hinweise zu eigenen Aussendungen und Notruf; der vollständige GPL-Text lässt sich dort ohne Internet öffnen.
- **Linux-Pakete:** Die .deb- und .rpm-Pakete enthalten jetzt den GPL-Text, die Copyright-Angabe und die Lizenzen der Bestandteile Dritter.
- **APRS-Anfragen:** hamterm beantwortet die üblichen Anfragen anderer Stationen selbsttätig (`?APRSP`, `?APRSS`, `?APRST`, `?PING?`, `?APRSD`, `?APRSH`, `?APRSM`, `?APRSO`, `?APRS?`), auf demselben Weg, auf dem sie ankommen. Abschalten unter OPTIONEN → APRS → „Anfragen beantworten“.
- **Fernsteuerbefehl //CSTAT (//CS):** Die Gegenstelle bekommt eine Liste der offenen Verbindungen des Rufzeichens, mit dem sie verbunden ist, mit Port, Dauer und Weg. Automatische Mailabrufe und andere eigene Rufzeichen erscheinen nicht.

### Geändert
- **Fernsteuerbefehl //ECHO (//E):** Der Text kommt jetzt unverändert am Zeilenanfang zurück statt mit „Echo:“ davor. So löst man einen Befehl bei sich selbst aus: `//e //mh` schickt `//mh` zurück. Hat man selbst angerufen, steht vor Text ohne `//` ein „>“, damit eine Mailbox ihn nicht als Befehl ausführt.
- **Neu verbinden:** „Neu verbinden“ und „Port oder Pfad ändern …“ übernehmen jetzt den ganzen Weg aus dem Kopf des Tabs, auch die von Hand verbundenen Knoten.
- **APRS-Nachrichten:** Weblinks (http und https) in Nachrichten und Bulletins sind anklickbar.
- **APRS-Karte:** Unplausible Temperaturen stehen neben dem Rufzeichen jetzt auf grauem statt auf farbigem Grund, in jeder Kartenansicht.

### Behoben
- **Neue Verbindung:** Gespeicherter Pfad und bevorzugter Port eines Kontakts stehen jetzt auch dann im Fenster, wenn die Station über „zuletzt“ oder die Schnellauswahl gewählt wird, und lassen sich vor dem Verbinden ändern.
- **AutoBIN abbrechen:** „Abbrechen“ meldet der Gegenstelle jetzt in beiden Richtungen das Ende (`#ABORT#`, wie Paxon), und hamterm beachtet deren Abbruch; bisher lief die Übertragung weiter oder hamterm wartete bis zu 120 s. (Beitrag von udvlp)
- **AutoBIN-Empfang:** Ein `#` im Dateinamen bleibt erhalten; aus „C#.pdf“ wurde bisher „.pdf“. (Beitrag von udvlp)
- **DIDADIT-Empfang:** Fehlt unterwegs ein Block, fordert hamterm die fehlenden Teile nach, statt die Übertragung abzubrechen. (Beitrag von udvlp)
- **DIDADIT fortsetzen:** Eine fortgesetzte Übertragung schickt die Prüfsumme der ganzen Datei mit; Paxon verwarf die Daten bisher. (Beitrag von udvlp)
- **Temperaturkarte:** Wetterstationen ohne Temperatursensor (Meldung -999) zählen nicht mehr als −73 °C, und unmögliche Werte (unter −60 oder über 60 °C) fallen auch dann heraus, wenn kaum Nachbarstationen da sind; bisher färbten sie die Umgebung mit.
- **KISS-Kanal 12:** Senden auf Kanal 12 eines TNC war nicht möglich. (Beitrag von udvlp)

## [0.9.8] – 2026-12-27

### Neu
- **Externes Modem (ARDOP):** Neue Port-Art unter PORTS für Verbindungen über das Soundkarten-Modem ARDOP (ardopcf), das hamterm über das Netzwerk steuert und auf Wunsch selbst startet; Terminal, Mail über Funk und Dateiübertragung laufen darüber wie bei Packet Radio. Die PTT schaltet das Modem selbst oder hamterm (RTS, DTR, CI-V, CM108); eingehende Verbindungen nimmt hamterm nur an, wenn man es beim Port einschaltet. Ein neu eingetragenes Modemprogramm startet hamterm erst nach einer Rückfrage in einem eigenen Fenster. Noch nicht mit echtem Modem und Funkgerät erprobt.
- **Externes Modem (VARA HF und VARA FM):** Unter PORTS → „Externes Modem“ gibt es die Modemtypen VARA HF (Bandbreite 500, 2300 oder 2750 Hz) und VARA FM; VARA ist eine Software von EA5HVK und braucht für die volle Geschwindigkeit eine Lizenz. Unter Linux lässt sich VARA über wine starten. Noch nicht mit echtem Modem und Funkgerät erprobt.

### Geändert
- **Sende-Zeichensatz:** Der Eintrag „Windows-1252“ trägt nicht mehr den Zusatz „(Standard)“; neue Ports beginnen mit UTF-8.
- **Neue Verbindung:** Der Hinweis zum Pfad verwendet Beispielrufzeichen.

### Behoben
- **AXUDP:** Das Port-Formular lehnt IPv6-Adressen jetzt mit einer klaren Meldung ab; AXUDP kann nur IPv4, der Port ließ sich damit nicht öffnen.
- **Soundkarte, PTT über CM108:** Wird nur der GPIO-Pin geändert, warnt hamterm jetzt auch vor dem Trennen offener Verbindungen.
- **Port-Formular:** Bei Keep-Alive, G3RUH-Scrambler und „Eingehende Verbindungen annehmen“ klebte der Hilfstext an der Beschriftung.

## [0.9.7] – 2026-12-26

### Neu
- **PTT über CM108-Soundkarten:** Bei der Port-Art Soundkarte gibt es die PTT-Art „CM108/CM119 (GPIO)“ für USB-Soundkarten, die den Sender über einen GPIO-Pin tasten (C-Media CM108, CM119, SSS1621/1623, AIOC), mit Auswahl des Geräts und des Pins (meist GPIO 3). Unter Linux bringt das Paket die nötige udev-Regel mit; danach den USB-Stecker einmal neu stecken.
- **APRS-Spurpunkte anklicken:** Ein Klick auf einen Wegpunkt der gewählten Station markiert ihn und zeigt rechts den zugehörigen Frame farblich hervorgehoben unter den Frames der Spur (neueste zuerst); mit < und > geht es einen Punkt zurück bzw. vor, Escape hebt die Auswahl auf.
- **Vom MONITOR auf die APRS-Karte:** Empfangene Frames, die die APRS-Karte als Position übernommen hat, tragen im MONITOR ein Kartensymbol; ein Klick darauf öffnet APRS, wählt die Station, markiert den Punkt und zentriert die Karte darauf.

### Geändert
- **Koordinaten mit N/S/E/W:** Koordinaten stehen in jeder Sprache mit den Buchstaben N, S, E und W (Ost ist immer E), Dezimalgrad ebenfalls, ohne Minuszeichen (47.85883 N 13.10967 E); Dezimalgrad ist jetzt die Vorgabe, eine gespeicherte Wahl bleibt erhalten.

### Behoben
- **APRS-Spuren im Ausschnitt:** Die Spur einer Station erscheint jetzt auch, wenn nur ein Teil davon im Kartenausschnitt liegt und der aktuelle Standort außerhalb.

## [0.9.6] – 2026-12-24

### Neu
- **Spanisch:** Die Oberfläche gibt es jetzt auch auf Spanisch (Español), umzuschalten oben in der Titelleiste oder unter Optionen › Programm › Sprache.
- **Französisch:** Die Oberfläche gibt es jetzt auch auf Französisch (Français), umzuschalten oben in der Titelleiste oder unter Optionen › Programm › Sprache.
- **Einheiten wählbar:** Unter Optionen › Programm › Sprache lassen sich Entfernung, Höhe und Geschwindigkeit (km, m, km/h oder Meilen, Fuß, mph), Temperatur (°C oder °F) und das Format der Koordinaten wählen: Grad/Minuten (47°51.530), Dezimalgrad (47.85883 13.10967), Grad/Minuten/Sekunden (47°51'32") oder Locator (JN67NU). Sie gelten in APRS (Karte, Leiste, Stationen, Wetterverlauf) und in der Infospalte.
- **Locator in der Kartenleiste:** Die Leiste unter der APRS-Karte nennt zur Position unter dem Mauszeiger auch den Locator; die Angabe „Kacheln“ ist dort entfallen.
- **Hinweis „EMCOM Modus“:** Sind die Notfallfunktionen eingeschaltet, steht oben neben dem Programmnamen „EMCOM Modus – Nutzung für Notfälle bzw. außerhalb des Amateurfunks“; ein Klick führt zum Schalter unter Optionen › Programm › Erweiterte Funktionen.
- **Weitere Ports unter „+N“:** Passen nicht alle Ports in die Leiste oben, stehen die übrigen unter „+N“; der Punkt daran zeigt den schlechtesten Zustand, jeder Eintrag öffnet das gewohnte Port-Menü.
- **Datum Tag/Monat/Jahr:** Unter Optionen › Programm › Sprache gibt es das Datumsformat 23/12/2026; „Automatisch“ verwendet es für Spanisch und Französisch.
- **Binärmails auch per AutoBIN:** Der Mail-Abruf über Funk holt eine Binärmail jetzt auch, wenn das Konto in der Box auf AutoBIN steht (ALTER BINMODE), nicht nur bei DIDADIT. Bisher wartete der Abruf dann eine Minute und meldete einen Fehler.

### Geändert
- **APRS-Gerätekennung APHMTM:** Eigene APRS-Frames tragen jetzt die Gerätekennung APHMTM statt der vorläufigen APZHMT, so erkennen Empfänger und Auswertungen hamterm.
- **OPTIONEN neu geordnet:** Die Bereiche stehen jetzt unter Hauptmenüs in der Reihenfolge der Seitenleiste: Station (Rufzeichen, Ports & Anbindung, Eingehende Verbindungen), Terminal (Anzeige, Texte und Vorlagen, Übertragung), Monitor, Mail (Mailboxen), APRS (Allgemein, Karte), Programm (Darstellung, Sprache, Hinweise, Erweiterte Funktionen, Backup, Diagnose) und Über hamterm; alles bleibt auf einen Blick sichtbar.
- **Terminal merkt sich den Anzeigestil:** Ein im Tab umgeschalteter Stil (Messenger/Einfach) bleibt nach dem Beenden erhalten und gilt nach dem Start wieder für diesen Tab.
- **APRS-Spurfilter erkennt unmögliche Sprünge:** Punkte, die am Boden schneller als 300 km/h (Luftfahrzeuge und Satelliten 1000 km/h) erreicht wären oder bei denen eine Station weg und gleich wieder zurück springt, etwa zwei Geräte unter demselben Rufzeichen, erscheinen nicht mehr in der Spur.
- **Logbuch kompakter:** Die Zeilen im Logbuch stehen enger, so passen mehr Verbindungen auf eine Seite.
- **Zweck des Inhaltsschutzes erklärt:** Schalter und Rechtshinweis der Notfallfunktionen sagen jetzt, wofür die Verschlüsselung gedacht ist: im Not- und Katastrophenfall Patienten- und andere personenbezogene Daten so zu übermitteln, wie es der Datenschutz verlangen kann.

### Behoben
- **Gelöschte Mail kam als „Mail nicht gefunden“ zurück:** Zählte die Box bei einer persönlichen Mail mehr Zeilen als hamterm (z. B. 14 statt 10), erkannte hamterm sie in der Liste nicht wieder. Das Löschen in der Box blieb hängen, jeder Abruf legte sie als neuen Titel an, und beim Öffnen hieß es „Mail nicht gefunden“. Jetzt genügen Absender, Betreff und Uhrzeit, und eine angeforderte Mail verschwindet nicht mehr in ihrer gelöschten Doppelten.
- **Leeres Postfach über Funk:** Ist in der Box keine persönliche Nachricht gespeichert, gilt das jetzt in jeder Sprache der Box als leer; bisher erkannte hamterm nur den deutschen und englischen Hinweis und meldete sonst „Liste nicht lesbar“.
- **Rubriken verwalten:** Die Liste der Rubriken überlagert das Feld „Rubrik eintragen“ nicht mehr.
- **APRS-Spuren werden mit der Zeit kürzer:** Auf der Karte stehen nur noch Wegpunkte, die innerhalb von „Zeit voll sichtbar“ plus „Ausblenden“ (Menü ANSICHT) empfangen wurden; ältere fallen hinten weg. Bisher galt die Zeit nur für den letzten Empfang, und eine Station, die laufend sendete, zeigte ihre ganze gespeicherte Spur.

## [0.9.5] – 2026-12-22

### Neu
- **APRS:** Neuer Bereich APRS mit Karte, Stationsliste (Suche, Sortierung, Umschalter Alle/Funk/NET) und Detail der gewählten Station; Empfang und Senden über Funk je Port und über NET (APRS-IS) mit Serverliste nach Priorität, Rückfall auf den nächsten Server, Umkreis und eigenen Filtern; einzurichten unter Optionen › APRS.
- **APRS-Nachrichten:** Gespräche mit Bestätigung (ack, auch im Format von aprsmap) und bis zu 20 Wiederholungen, Bulletins, Weg je Gespräch (Automatik/Funk/NET), Ansicht Einfach oder Messenger wie im Terminal, Zahl ungelesener Nachrichten am Knopf der Seitenleiste und stummschaltbare Hinweise; Umlaute werden umgeschrieben (ü → ue).
- **Eigene APRS-Bake:** Position als Dezimalgrad, Grad/Minuten, Locator oder per Klick auf die Karte, Symbol mit Overlay, Kommentar mit Platzhaltern wie %myname%, Intervall und Pfad mit Vorschau; über Funk und NET (NET nur mit bestätigtem Passcode).
- **APRS-Karte:** Stationen mit Spuren in eigener Farbe und gemeldeten Standorten als Punkte, Spurfilter wie in aprsmap (Taste f), Klick auf ein Rufzeichen zeigt mit Linien, wer die Station wo gehört hat, Klick auf eine Spur zoomt auf sie, Rechtsklick geht zur vorherigen Ansicht zurück, Zoomfenster mit der rechten Maustaste, Tastenkürzel nach aprsmap (Liste mit \ oder ?).
- **Kartenleiste:** Zoomstufe, Position unter dem Mauszeiger, Geländehöhe aus lokalen SRTM-Dateien (.hgt) sowie Entfernung und Richtung von der gewählten Station zum Mauszeiger.
- **Menü ANSICHT der Karte:** Kartenwahl und Helligkeit wie in aprsmap (Zeit voll sichtbar, ab Werk 6 Stunden, Ausblenden, Text, Symbole, Objekte, Spuren, Karte je Kartenart, Gamma); Schriftfarbe der Stationsbeschriftung unter Optionen › Darstellung.
- **Wetter auf der Karte:** Temperatur neben dem Rufzeichen, Windfahne (Windstille als Kreis), Verlauf der letzten 24 Stunden beim Anklicken einer Wetterstation mit Werten unter der Maus, Taste w für nur Wetterstationen und zweites w für eine Temperaturkarte, die unplausible Werte im Vergleich mit den Nachbarstationen (mit SRTM-Höhen) ausblendet und über NET die Wetterstationen im sichtbaren Ausschnitt nachlädt.
- **Kartenquellen und Kachelablage:** Unter Optionen › Karte lassen sich Kartenquellen (auch ein HAMNET-Server) ein- und ausschalten, ordnen, bearbeiten, prüfen und selbst anlegen; Kacheln werden lokal abgelegt, mit Belegung, Größengrenze, Erneuern und Leeren.
- **Backup mit APRS:** APRS-Nachrichten lassen sich als eigener Teil sichern und zurückspielen.
- **Bake senden:** In MONITOR öffnet „Bake“ eine Zeile für eigene UI-Frames: Absender, Ziel (z. B. BEACON oder CQ), Digipeater, Port und Text mit Platzhaltern (höchstens 256 Byte); einmal senden oder alle 10 bis 1440 Minuten wiederholen. Nach einem Neustart sendet hamterm nie von selbst weiter.
- **Nachrichten aus der Liste lesen:** Listet eine Box (OpenBCM, BPQMail, FBB) im Terminal Nachrichten auf, wählt ein Klick auf die Nummer sie aus; „Lesen“ über der Eingabe holt alle gewählten nacheinander, jeweils erst nach dem Prompt der Box, und lässt sich abbrechen.
- **Einzelnes Emoji größer:** Steht im Terminal ein Emoji allein in seiner Zeile, gesendet oder empfangen, wird es etwas größer angezeigt.
- **AXUDP-Keep-Alive:** Ein AXUDP-Port sendet nach 25 Sekunden ohne Verkehr ein leeres UDP-Paket, damit Router und Firewalls den Rückweg offen halten; je Port abschaltbar (Optionen → Ports), ab Werk an. Leere Pakete der Gegenstelle erscheinen nicht mehr als fehlerhafte Frames.

### Geändert
- **Quelltext öffentlich:** hamterm ist jetzt quelloffen auf GitHub; die Programm-Info verlinkt den Quelltext und die Seite für Fehlermeldungen und Wünsche.
- **Installer:** Der Windows-Installer zeigt die Lizenz (GPL-3.0); die Paketbeschreibung ist englisch.
- **Meldungen auf Englisch und Italienisch:** Fehler und Hinweise zu Verbindungen, Ports, Mail, Dateiübertragung und Sicherung erscheinen jetzt in der gewählten Sprache statt auf Deutsch; die Debug-Zeilen im Monitor bleiben deutsch.
- **Mehr Platz in der Tableiste:** Passen die Tabs im Terminal nicht mehr nebeneinander, entfallen zuerst die Stationssymbole; der Punkt für den Verbindungszustand bleibt.

### Behoben
- **Mail-Suche nach Rufzeichen in Postausgang, Gesendet und Entwürfe:** Das Suchfeld durchsucht jetzt auch den Empfänger; bisher fand es dort nur Treffer im Betreff, weil es nur im Absender suchte.
- **Verbindungen gehen nicht mehr durch „Aktualisieren“ verloren:** Der Menüpunkt beim Rechtsklick (ebenso F5 außerhalb des Terminals und Strg+R) lud die Oberfläche neu; alle Verbindungen schienen getrennt, der Text war zurückgesetzt. Das Menü erscheint jetzt nur noch in Textfeldern und auf markiertem Text.
- **Scrollbalken der Tabs unter Linux:** Der Balken unter vielen Tabs liegt jetzt unter den Tabs statt darüber.
- **Uhrzeit im Terminal:** Terminal und Infospalte zeigten die Uhrzeit in der Schreibweise des Systems (unter Linux oft mit AM/PM) statt nach Sprache und Datumsformat in hamterm.
- **Lesestelle beim Umschalten des Stils:** Wechselte man im Terminal zwischen „Einfach“ und „Messenger“, stand die Ansicht danach irgendwo mitten im Text; jetzt bleibt sie ganz unten, wenn man unten war, sonst bleibt die unterste sichtbare Zeile stehen.
- **Grund bei der Anmeldung lesbar:** Schlug eine automatische Anmeldung fehl oder endete der hamterm-Modus, stand im Terminal vor dem Grund ein technisches „reason_“.

## [0.9.4] – 2026-12-16

### Neu
- **Soundkarte als Anschluss:** Packet Radio direkt über eine Soundkarte, ohne TNC: AFSK mit einstellbaren Tönen (Mittenfrequenz und Shift, Vorgaben für 300 und 1200 Bd) oder FSK mit G3RUH-Scrambler wie bei üblichen 9k6-Stationen (Scrambler einstellbar, Vorgabe an); Baudrate 300/1200/2400/4800/9600 oder frei (AFSK 50–19200, FSK 50–9600); PTT über RTS/DTR oder CI-V (ICOM), Pegelanzeige in den Port-Einstellungen.
- **Mehrere Modems auf einer Soundkarte:** Neue Port-Art „Soundkarte – weiteres Modem“ nutzt Gerät, PTT und Kanalzugriff eines Soundkarten-Ports mit; alle Modems hören gleichzeitig, der Kanal gilt als belegt, sobald eines etwas hört, und gesendet wird abwechselnd. Ausschalten oder „Erneut versuchen“ an einem Modem startet den ganzen Kanal neu; sind dort Verbindungen offen, fragt hamterm vorher nach. Reicht die Abtastrate des Tongeräts für ein FSK-Modem nicht, zeigt dessen Port „Fehler“ mit dem Grund statt „Bereit“.
- **Soundkarte in der Infospalte:** Oben rechts in der Leiste der Infospalte zeigt „DCD“, ob der Kanal belegt ist; unter „Port“ steht die gemessene TXDelay der Gegenstation (bzw. des Digipeaters, über den sie gehört wird) aus ihrer letzten Sendung.
- **Soundkarte bestätigt sparsamer:** Sendet die Gegenstation mehrere Frames hintereinander, geht nach ihrer Sendung nur eine Bestätigung hinaus statt einer je Frame (ein REJ bleibt erhalten); wartende eigene Info-Frames bestätigen dabei gleich alles bis dahin Empfangene. Solange der Kanal belegt ist (DCD), fragt hamterm nicht nach (höchstens 20 s lang), und die Wartezeit bis zur Nachfrage zählt ab der tatsächlichen Aussendung; wartende Nachfragen und Bestätigungen werden zu einer zusammengefasst. Der Monitor zeigt bei der Soundkarte, was tatsächlich gesendet wird, zum Zeitpunkt der Aussendung.
- **Empfangsqualität in der Infospalte:** Bei Soundkarten-Ports stehen unter „Port“ Signalqualität und Pegel des letzten Frames der direkt gehörten Station (im Tooltip das Mittel der letzten Frames) und die Zahl der Frames mit falscher Prüfsumme auf diesem Port.
- **Fehlerkorrektur FX.25 für die Soundkarte:** hamterm versteht gestörte Frames von Stationen, die mit FX.25 senden, und bessert Übertragungsfehler aus; die Infospalte zeigt, wie viele Frames so gerettet wurden. Das eigene Senden mit FX.25 lässt sich je Modem einschalten (ab Werk aus); Stationen ohne FX.25 lesen diese Frames wie bisher.
- **Lesemarke im Terminal:** Kommt neuer Text an, während das Fenster, der Tab oder die Ansicht Terminal nicht aktiv ist, zeigt ein feiner Strich, bis wohin man zuletzt gelesen hat, rechts daran die Uhrzeit, zu der der neue Text ankam; der Text verschiebt sich dadurch nicht, beim Kopieren fehlt der Strich.
- **Rufzeichen ohne Logbuch:** Unter Optionen › Station lässt sich je Rufzeichen einstellen, dass seine Verbindungen nicht ins Logbuch eingetragen werden.
- **Paket für 32-bit-PCs:** Für ältere PCs mit Debian 12 (i386) gibt es ein eigenes `.deb`; auch das Paket für Raspberry Pi OS 32-bit (armhf) ist diesmal wieder dabei.

### Geändert
- **Info und UI im Monitor:** Die Schalter „Info“ und „UI“ blenden nur noch den Inhalt dieser Frames aus, die Zeile mit Rufzeichen und Frame-Art bleibt stehen (auch beim Kopieren).
- **Ruhiger Port-Punkt:** Der Punkt in der Titelleiste pulsiert beim Empfang nicht mehr; das spart unter Linux CPU-Last. Wann zuletzt etwas empfangen wurde, steht im Tooltip.
- **Uhrzeit im Stil „Einfach“:** Eigene Zeilen und Systemzeilen zeigen die Uhrzeit jetzt auch dort (rechts); abschaltbar unter Optionen › Darstellung.

### Behoben
- **Mehrzeilige eigene Eingaben bleiben lesbar:** Eingefügter Text mit mehreren Zeilen stand im eigenen Terminal als ein Block mit Sonderzeichen statt der Zeilenumbrüche; gesendet wurde er richtig.
- **Keine Leerzeile mehr in langen Ausgaben:** Kopierte man im Terminal eine lange Ausgabe (z. B. eine Rubrikenliste), stand alle paar tausend Zeichen eine zusätzliche Leerzeile im kopierten Text; im Messenger-Stil war dort auch eine Lücke zu sehen.
- **Kein Stillstand mehr nach erneutem Verlust bei der Wiederholung:** Ging nach einem REJ bei der Wiederholung der Gegenstation wieder ein Frame verloren, wartete hamterm still, bis die Gegenstation nach einigen Sekunden nachfragte; jetzt fordert es den fehlenden Frame sofort neu an.

## [0.9.1] – 2026-12-13

### Neu
- **Entwürfe:** Die PR-Box hat einen Ordner „Entwürfe“ (mit Zähler). „Als Entwurf speichern“ legt die Mail nur lokal ab, auch die Rückfrage beim Schließen eines geänderten Schreibfensters bietet das an; ein Entwurf öffnet sich wieder im Schreibfenster (fehlt eine angehängte Datei inzwischen, gibt es einen Hinweis) und wird beim Senden gelöscht.

### Geändert
- **Aktiver Tab wieder klar erkennbar:** Tabs im hamterm-Modus haben keinen farbigen Hintergrund und keine farbige Oberkante mehr; das Rufzeichen bleibt als farbiges Feld.
- **Neue Beschreibung:** hamterm versteht sich jetzt als Kommunikationsterminal für den Amateurfunk; Packet Radio ist ein Transportweg. Programm-Info und Paketbeschreibung sind angepasst.
- **Postfach-Auswahl in MAIL:** Oben wählt man das Postfach je Rufzeichen aus einer Liste (mit Zähler ungelesener Mails, „nicht eingerichtet“ führt zur Einrichtung); ein Wechsel mit ungespeichertem Entwurf fragt vorher nach.
- **TRACE zeigt Lücken sofort:** Bestätigt die Gegenstation einen Frame, den hamterm nicht mitgehört hat, erscheint an dieser Stelle gleich die Lücke (Stil Einfach: „…“, Messenger: „… Frames fehlen (nicht mitgehört)“); danach mitgehörte Frames werden weiter gelesen statt verworfen.

## [0.9.0] – 2026-12-12

### Neu
- **TRACE:** Rechtsklick auf einen Frame einer Verbindung in MONITOR → „TRACE“ zeigt diese Verbindung in einem eigenen Tab als reine Unterhaltung (nur Text beider Seiten, ohne Quittungen und Wiederholungen), mit dem bisherigen Gespräch aus dem Puffer und live weiter; Darstellung wie der Terminal-Stil (Messenger/Einfach), je TRACE-Tab umschaltbar.
- **Kopieren im Monitor per Rechtsklick:** Das Menü einer Monitor-Zeile bietet „Kopieren“: es kopiert die Markierung wie Strg+C, ohne Markierung die angeklickte Zeile (auch im Monitor unter dem Terminal).
- **Italienisch:** Die Oberfläche gibt es jetzt auch auf Italienisch. Die Sprache wählt man in der Titelleiste über den Sprachknopf (Symbol mit Kürzel, Menü mit den Sprachen in ihrem eigenen Namen) oder unter Optionen → Sprache, dort steht Englisch zuerst. Datum „automatisch“ schreibt auf Italienisch den Tag zuerst.

### Geändert
- **Monitor-Format als Auswahlliste:** hamterm/TNC wählt man in der Monitor-Leiste jetzt aus einer Liste statt mit zwei Knöpfen; das spart Platz.
- **hamterm-Modus sichtbarer:** Tabs im hamterm-Modus zeigen das Rufzeichen auf farbigem Grund und tragen die Akzentfarbe (auch wenn sie nicht ausgewählt sind), die Eingabezeile einen Rahmen in der Akzentfarbe und das Rufzeichen als farbiges Feld; ist die Verbindung geschützt, gilt deren Farbe.

### Behoben
- **Bild aus der Zwischenablage unter Linux:** Strg+V mit einem Bild öffnet jetzt auch unter Linux „Datei übertragen“ (bisher passierte dort nichts).

## [0.8.4] – 2026-12-11

### Neu
- **Bild aus der Zwischenablage:** Strg+V mit einem Bild (z. B. Bildschirmfoto) im Eingabefeld öffnet „Datei übertragen“ mit diesem Bild; dort lässt es sich wie jedes Bild verkleinern, Größe und Dauer stehen dabei. Enthält die Zwischenablage auch Text, wird wie gewohnt der Text eingefügt.
- **Befehl am Knoten im Pfad:** Ein Eintrag mit `!` vor dem Wort (z. B. `OE2XZR, !BBS`) sendet den Befehl am letzten Knoten, statt dort `C <Rufzeichen>` zu geben; er muss der letzte Eintrag sein.
- **Mail über Funk mit BPQMail und FBB:** Der Abgleich über Funk holt und sendet persönliche Mails auch bei BPQ- und FBB-Boxen; Rubriken zeigen zunächst nur Titel (Inhalt beim Anklicken), Löschen wird in der Box geprüft; der Bericht nennt Boxtyp und Version, z. B. „über Funk (BPQMail 6.0.24.1)“.
- **Boxtyp „Automatisch“:** Unter Optionen → Mail → Funk erkennt hamterm den Boxtyp an der Begrüßung (OpenBCM, BPQMail, FBB) oder du legst ihn fest; beim ersten Besuch beantwortet hamterm die Fragen der Box aus Optionen → Station (Name, QTH), fehlen sie, endet der Lauf ohne Antwort.
- **Erster Abgleich bei BPQ/FBB:** Bei erstem Lauf oder langer Pause liest hamterm nur die letzten 100 Nummern, der Bericht nennt „ältere Nachrichten übersprungen“; danach holt jeder Abgleich nur noch Neues.
- **FBB Englisch und Deutsch:** Die Menüs englischer und deutscher FBB-Boxen werden erkannt (die deutschen Texte stammen aus einer alten Sprachdatei, echte Boxen können abweichen).
- **Hinweise bei BPQ/FBB:** Hält BPQMail eine Mail zurück, meldet der Bericht „Box hält die Mail zurück …“; bei FBB weist ein Hinweis auf den LC-Filter hin; bei Fehlern steht „Für die Fehlersuche: Mitschnitt einschalten …“.
- **Strg+Z und Strg+X im Terminal:** Strg+Z sendet die Eingabe mit Endmarke (^Z, z. B. Mail-Ende in der Box), Strg+X mit Abbruch (^X); im Verlauf erscheinen sie als ␚ bzw. ␘. Mit markiertem Text bleibt Strg+X Ausschneiden.

### Geändert
- Wiederhergestellte Tabs bekommen nach einem Neustart keine Zeile „Tab wiederhergestellt“ mehr; bereits gestapelte Zeilen verschwinden.
- Ist Mail über Funk noch nicht eingerichtet, steht der Boxtyp jetzt auf Automatisch.
- Mail über Funk mit BPQ/FBB verträgt wechselnde Prompts (Benutzerzahl, Uhrzeit, Rubrik im Prompt).

## [0.8.3] – 2026-12-09

### Neu
- **Pfad in Kontakten:** Ein Kontakt kann einen Pfad tragen (z. B. `V DB0ABC, OE2XGR, OE2XZR`); hamterm verbindet sich dann schrittweise über Digipeater und Knoten bis zur Gegenstelle, zeigt die Schritte im Terminal und meldet, wenn ein Knoten nicht weiterkommt.
- **Pfad-Schreibweise:** Einträge ohne `V` sind Knoten, die nacheinander mit `C` angesprungen werden; `V <Rufzeichen>` ist ein Digipeater für den nächsten Eintrag, auch nach einem Knoten (`C OE2XZR V DB0XYZ`).
- **Pfad in „Neue Verbindung“:** Das Feld „Pfad“ übernimmt den Pfad des Kontakts und lässt sich für diese Verbindung ändern; „Neu verbinden“ nimmt denselben Pfad.
- **Tasten im Terminal:** Strg+N und Esc öffnen „Neue Verbindung“, F1–F12 wählen die ersten zwölf Tabs, Strg+D trennt den aktuellen Tab.
- **Hinweis im Terminal**, wenn eine hamterm-Gegenstelle deine Stationsangaben abholt.
- **Dateiübertragung:** Die Abschlusszeile nennt Dauer und mittlere Rate (z. B. „12,4 kB in 1 min 52 s (113 B/s)“).
- **Anruf in den alten Tab:** Verbindet sich eine Gegenstelle mit genau demselben Rufzeichen wieder zu dir, nimmt ihr getrennter Tab die Verbindung auf; der bisherige Verlauf bleibt davor stehen.
- **Kontakte merken die Auswahl:** Wer aus den Kontakten in eine andere Ansicht wechselt und zurückkommt, findet denselben Kontakt wieder gewählt, samt Suche und Filter.
- **Pfad beim Übernehmen:** „Übernehmen“ in der Info-Spalte und das erste Abholen der Stationsdaten tragen den Pfad der Verbindung (Digipeater und Knoten) in den neuen Kontakt ein.

### Geändert
- **Trennen zweistufig:** Knopf „Trennen“, X am Tab und Strg+D senden erst nach allen ausstehenden Daten den DISC und warten auf die Bestätigung; erneutes Auslösen trennt sofort.
- Strg+T öffnet keine neue Verbindung mehr (jetzt Strg+N oder Esc).
- Unter Optionen → Mail → Funk heißt das Feld „Verbinden via“ jetzt „Pfad“; Digipeater sind auch nach Knoten erlaubt.
- Pakete für Raspberry Pi OS 32-bit (armhf) und Fedora (.rpm) gibt es nicht mehr bei jedem Release, nur noch auf Anforderung.
- Beim Verbinden über einen Pfad stehen die an die Knoten gesendeten Befehle (`C …`) wie eigene Eingaben im Terminal, mit Zustellhaken.

### Behoben
- hamterm-Modus: Meldet sich eine Gegenstelle mit einem anderen Rufzeichen als dem verbundenen, wird ihr Schlüssel nicht mehr gespeichert und die Verbindung gilt als strittig.
- Rufzeichen importieren: Das Ergebnis des Imports bleibt nach dem Neuladen der Einstellungen stehen.

## [0.8.2] – 2026-12-08

### Neu
- **Rufzeichen umziehen:** Unter Optionen → Station lässt sich ein eigenes Rufzeichen mit „Rufzeichen exportieren…“ in eine mit Passwort geschützte Datei (`<Rufzeichen>.hamterm-call`) schreiben und auf einem anderen Rechner mit „Rufzeichen importieren…“ wieder einspielen.
- **Inhalt der Rufzeichen-Datei:** Angaben, SSID-Unterkonfigurationen (ohne Ports), Mail-Einstellungen und Mail-Passwort, Stationsschlüssel, Anmeldungen bei Gegenstellen samt Passwörtern, Kontakte mit Anmeldedaten, Logbuch sowie Mails samt Rubriken und Abgleich-Stand; nach dem Umzug holt der Mail-Abgleich nichts erneut ab.
- **Import mit Vorschau und Sicherung:** Der Import zeigt vorher, was die Datei enthält und was ein vorhandenes Rufzeichen ersetzt; vor dem Einspielen legt hamterm automatisch eine Sicherung der Einstellungen, Kontakte, des Logbuchs und der Passwörter an (ohne Mails: Ersetzen löscht die Mails des Rufzeichens hier und übernimmt die der Datei), bei einem Fehler wird alles zurückgesetzt; danach führt „Ports zuordnen“ zu den Ports.
- **Rufzeichen importieren schon beim ersten Start:** Ohne eingetragenes Rufzeichen steht „Rufzeichen importieren…“ unter dem Hinweis; das importierte Rufzeichen wird zum Standard.
- **Monitor-Zeilen einstellbar:** Unter Optionen → Monitor lässt sich wählen, wie viele Frames der Monitor zum Zurückscrollen zeigt (500, 1000, 2000 oder 5000; Standard 500); dort auch das Anzeigeformat hamterm/TNC.
- **Monitor-Format hamterm/TNC:** In der Monitor-Leiste lässt sich zwischen der hamterm-Ansicht und der klassischen TNC-Anzeige (`RUF>ZIEL,DIGI* <I42+>:` und Text darunter) umschalten; die Wahl wird gespeichert.
- **Monitorzeilen kopieren:** Mehrere markierte Frames (auch alle mit Strg+A) werden mit Strg+C sauber im angezeigten Aufbau kopiert, die Spalten bleiben in einer Zeile, und lassen sich z. B. mit Strg+V in die Eingabezeile des Terminals einfügen.
- **Paket für Fedora:** Zusätzlich zum `.deb` gibt es ein `.rpm`-Paket (64-bit) für Fedora und andere RPM-basierte Systeme.

## [0.8.1] – 2026-12-07

### Neu
- **Mail je Rufzeichen:** Jedes eigene Rufzeichen hat eigene Mail-Einstellungen mit eigenen Wegen (TCP und Funk) und eigene Mails samt Rubriken; Abruf, Senden, Antworten und Weiterleiten laufen mit dem Rufzeichen der jeweiligen Mail.
- **Rufzeichen-Auswahl im Mail-Bereich** mit der Zahl ungelesener Mails je Rufzeichen; ein Rufzeichen ohne eingerichtete Mail ist als „nicht eingerichtet“ markiert und führt zu den Einstellungen; die Seitenleiste zählt die Ungelesenen aller Rufzeichen.
- **Optionen → Mail mit Auswahl „Rufzeichen“:** Wege, Port, Box-Anmeldung und Passwort werden je Rufzeichen eingestellt; ein nicht mehr freigegebener gespeicherter Port wird angezeigt statt still ersetzt.

### Geändert
- **Bestehende Mails und Mail-Einstellungen** gehören nach dem Update dem bisherigen Mail-Rufzeichen, ohne dass etwas neu geholt werden muss.
- **Abgleiche** laufen nacheinander, nie zwei gleichzeitig über denselben Funk-Port; ein wartender Abgleich zeigt „wartet auf Port …“ bzw. „wartet (… gleicht ab)“.
- **Rufzeichen löschen** löscht auch seine Mails (die Rückfrage nennt die Zahl); das Einspielen einer Sicherung löscht nie Mails.
- **Ein Rufzeichen mit Mail** lässt sich jetzt löschen (außer dem Standard-Rufzeichen); seine Mails werden mitgelöscht.
- **Mail-Signatur** trägt die Daten (Rufzeichen, Name, QTH …) des Rufzeichens, von dem die Mail gesendet wird.

## [0.8.0] – 2026-12-06

### Neu
- **Mehrere Rufzeichen:** Unter Optionen → Station lassen sich mehrere eigene Rufzeichen eintragen (je mit Name, Locator, QTH, Stationsschlüssel); hamterm nimmt Anrufe an jedes davon an und antwortet, signiert und meldet sich mit dem jeweils angerufenen Rufzeichen.
- **SSID-Unterkonfigurationen:** Jedes Rufzeichen hat eine oder mehrere Unterkonfigurationen mit eigener SSID-Auswahl (0–15, mit „Alle SSIDs auswählen“ und „Auswahl aufheben“), eigenen Ports und Bezeichnung; eine davon ist der Standard.
- **Neue Verbindung:** Das Feld „Von“ wählt die eigene Unterkonfiguration, der Port darunter zeigt nur deren Ports; vorbelegt ist die zuletzt mit dieser Gegenstelle benutzte. „Bei Bedarf andere SSID“ nimmt die nächste freie SSID aus dem Pool, ist er erschöpft, meldet hamterm „Keine freie SSID“.
- **Rufzeichen je Port:** Im Port-Dialog wird je Port gewählt, welche Rufzeichen/Unterkonfigurationen dort erreichbar sind; ein Port ohne Zuordnung zeigt „kein Rufzeichen zugeordnet“.
- **Logbuch:** Auswahl des eigenen Rufzeichens (Alle oder ein bestimmtes) oben im Logbuch.
- **Anmeldedaten je eigenem Rufzeichen:** Im Kontakt-Dialog hat jedes eigene Rufzeichen eine eigene Anmeldezeile (Benutzer, Art, Passwort, SysOp-Passwort, Automatik); die Anmelde-Automatik nimmt die Daten des Rufzeichens der Verbindung.
- **Sicherung mit allen Stationsschlüsseln:** Die Sicherung enthält die Schlüssel aller eingetragenen Rufzeichen und spielt sie wieder ein.
- **Gerätemeldung im Port-Menü:** Beim TH-D74/D75 zeigt das Port-Menü (und der Port-Dialog), was das Gerät beim Einschalten meldet: Modell, Firmware, Datenrate, Band, Kanal frei/belegt und ob der TNC bereit ist; bei allen KISS-Ports dazu die TNC-Parameter, die hamterm sendet (bzw. „Werte des Geräts“, KISS kann sie nicht auslesen).

### Geändert
- **Titelleiste:** Der Verfügbarkeits-Knopf zeigt jetzt Symbol und Wort Online, Privat oder Nicht stören.
- **Erreichbar unter** ist jetzt Teil der SSID-Unterkonfigurationen unter Station; bestehende Einstellungen werden automatisch übernommen (ausgehende SSID und erreichbare SSIDs bleiben gleich, bei SSID größer 0 und „alle SSIDs“ entsteht eine zweite Unterkonfiguration mit den niedrigeren SSIDs).
- **Anmeldungen an Boxen** wandern beim Update zum vorhandenen Rufzeichen; Mail (TCP und Funk) läuft vorerst nur über dieses Mail-Rufzeichen.
- **Bei Bedarf andere SSID** wählt jetzt nur aus den SSIDs der Unterkonfiguration; wer bisher „nur eigene SSID“ erreichbar hatte, legt für zweite Verbindungen weitere SSIDs in die Unterkonfiguration.
- **Gespeicherte Rufzeichen** lassen sich nicht mehr umbenennen: neues Rufzeichen anlegen und das alte löschen. Ein neues (weiteres) Rufzeichen ist zunächst keinem Port zugeordnet.
- **Prüfcode im Kontakt-Dialog:** Bei mehreren eigenen Rufzeichen steht je eigenem Rufzeichen ein Prüfcode („Prüfcode mit OE2WAO: …“).
- **Port oder Weg ändern** belegt „Von“ mit dem Rufzeichen der bisherigen Sitzung vor.
- **Logbuch-Suche:** Ein Rufzeichen ohne SSID findet alle SSIDs (z. B. „OE2XZR“ auch OE2XZR-8 mit eigenem Kontakt), mit SSID genau dieses.
- **Logbuch:** Die Dauer laufender Verbindungen zählt sekündlich; sehr kurze Verbindungen erscheinen sofort; nach einem Absturz ist der gesicherte Stand höchstens 10 s alt (vorher 30 s).
- **Englische Oberfläche:** Meldungen zu Datenbank, Kontakten, Logbuch und Sicherung erscheinen übersetzt.

### Behoben
- **Schreibgeschützte Datenbank** wird auch erkannt, wenn nur Ordner- oder Linux-Besitzrechte das Schreiben verhindern.
- **Logbuch:** Ein Eintrag mit unbekanntem Beendigungsgrund erscheint als „beendet (Grund unbekannt)“ statt „läuft“.
- **Port löschen** entfernt ihn auch aus allen SSID-Unterkonfigurationen.
- **Übernahme-Hinweis beim Start** erscheint nach dem Update nur einmal; die übernommenen Einstellungen werden gleich gespeichert.
- **TH-D74/D75: hängender TNC wird gemeldet:** Lehnt das Funkgerät beim Einschalten des Ports den TNC ab (Antwort „N“, z. B. nachdem er sich aufgehängt hat), meldet hamterm „TNC lässt sich nicht einschalten – Funkgerät aus- und wieder einschalten“, statt den Port als bereit zu zeigen.

## [0.7.0] – 2026-12-06

### Neu
- **Mail über Funk (OpenBCM):** Neben TCP (HAMNET) gleicht hamterm Mails jetzt auch über eine Packet-Radio-Verbindung zur Box ab; Einstellungen unter Optionen → Mail in den Abschnitten Gemeinsam, TCP (HAMNET) und Funk (Port, Verbinden mit, Verbinden via, Boxtyp, Anmeldung, Intervall).
- **Weg-Knöpfe TCP und Funk in MAIL:** Je Weg ein Knopf mit Statuspunkt und Menü (Ein/Aus, Jetzt über TCP bzw. Funk abgleichen, Einstellungen …).
- **Rückfall auf Funk:** Ist die Box über TCP nicht erreichbar, gleicht hamterm automatisch über Funk ab.
- **Funk-Abgleich im Terminal-Tab „Mail · Box“:** Die Eingabe ist gesperrt, „Abbrechen“ beendet den Lauf; nach einem fehlerfreien Lauf schließt sich der Tab von selbst, nach einem Fehler bleibt er bis zum nächsten Lauf stehen. Empfang dieses Tabs zählt nicht als ungelesen und löst keine Benachrichtigung aus.
- **Senden und Löschen über Funk:** Der Postausgang wird gesendet, Löschungen gehen mit Nummernprüfung an die Box. Mails mit Anhang warten auf TCP oder gehen auf Wunsch über Funk („Über Funk senden …“ im Postausgang, mit Rückfrage und geschätzter Funkzeit): Text, dann die Datei per DIDADIT, wie es OpenBCM erwartet; mehrere Anhänge gehen als eine ZIP-Datei „anhang.zip“, darauf weist das Formular schon vor dem Senden hin.
- **Posteingang und Rubriken über Funk:** Persönliche Mails kommen vollständig, beim ersten Lauf gelesene nur als Titel; Rubriken zeigen zunächst nur Titel mit Lückenzeilen („n Titel nicht geholt – laden“); nach einer Neunummerierung der Box ordnet hamterm die Nummern neu zu.
- **Inhalte über Funk holen:** „Beim nächsten Abgleich holen“ merkt den Text einer Mail vor, „Jetzt holen“ (auch nach dem Vormerken) holt sofort nur diese Mail bzw. Lücke, ohne ganzen Abgleich; während des Holens zeigt der Leser den Fortschritt mit „Abbrechen“, eine Vormerkung lässt sich aufheben; Binärmails (`(BIN)`) holt hamterm über Funk nur auf Wunsch nach Rückfrage per DIDADIT, mit Fortschritt (Bytes, Prozent, Restzeit), die Datei hängt danach als Anhang an der Mail, eine Mail, an der die Box nicht antwortet, wird nicht in jedem Lauf wiederholt; „Verzeichnis vollständig holen“ zeigt vorher die geschätzte Funkzeit; Rubriken lassen sich von Hand eintragen.

### Geändert
- **MAIL merkt sich die Ansicht:** Zurück aus einer anderen Funktion zeigt MAIL wieder den zuletzt gewählten Ordner bzw. die Rubrik, den Filter und die geöffnete Mail.
- **Binärmail über Funk wie Anhang über TCP:** Die empfangene Datei steckt nur in der Mail und wird erst mit „Speichern“ bzw. „Speichern unter …“ abgelegt (bisher lag sie zusätzlich gleich im Download-Ordner).
- **Dichte „Kompakt“ enger:** Weniger Abstand im Monitor und zwischen den Terminal-Einträgen.
- **Rubrik-Kennungen vereinheitlicht:** Rubrikbeiträge werden einheitlich über die BID erkannt (einmalige Umstellung beim Öffnen); TCP schließt Lücken und übernimmt Titel vom Funk ohne Doppelte.

### Behoben
- **DIDADIT-Abbruch beim Empfang aus OpenBCM:** Die Box sendet nach einem Abbruch die Datei trotzdem zu Ende; hamterm verschluckt den Rest jetzt bis zur Fehlermeldung der Box, statt nach 5 s Funkpause Binärzeichen im Terminal zu zeigen.
- **Binärmail über Funk holen:** Nach „Jetzt holen“ zeigt das Lesefenster sofort und bis zum Ende den Fortschritt, statt zwischendurch wieder „Über Funk holen …“; auch nach einem Wechsel in eine andere Funktion und zurück. Ist die Mail da, erscheinen gleich ihr Text und der Anhang (mit Vorschau) statt „Beim nächsten Abgleich holen“.
- **Über Funk geholte Rubrik-Beiträge ohne TCP:** Beim erneuten Öffnen steht der geholte Text da, statt wieder „Über Funk holen“ anzubieten.
- **Anhang über Funk senden im Postausgang:** „Über Funk senden …“ steht neben „Senden“; nach dem Klick bleibt die Mail markiert und zeigt den Fortschritt mit „Abbrechen“ (auch beim erneuten Markieren), vorher lässt sich die Freigabe aufheben; ist die Mail gesendet, schließt sich das Formular.
- **Terminal-Stil „Einfach“ mit Dichte:** „Kompakt“ hatte mehr Zeilenabstand als „Normal“; jetzt ist „Kompakt“ enger und „Luftig“ weiter als „Normal“.
- **Text von Binärmails über Funk:** Der Text der Mail vor der Datei bleibt erhalten; bisher stand nur ein Hinweis auf die Datei da.
- **Leere Doppel im Posteingang:** Funk-Titel, deren Mail schon über POP3 da ist (Zeilenzahl ±3, Uhrzeit ±1 Minute, Binärmails mit „(BIN)“, weitergeleitete Mails mit abweichendem Datum), werden jetzt zugeordnet; vorhandene leere Doppel bereinigt hamterm bei jedem Abgleich von selbst.
- **CPU-Last unter Linux:** Keine Daueranimationen mehr: das Abgleich-Symbol dreht sich nicht, der Punkt beim Verbinden und der Schlüsselknopf blinken nicht; statt des sekündlichen Countdowns steht „Nächster Abgleich um …“ (Restzeit im Tooltip).
- **Kontakt von Hand anlegen:** Ein unter dem Rufzeichen schon gespeichertes Passwort (z. B. die Box-Anmeldung aus den Mail-Einstellungen) bleibt beim Anlegen des Kontakts erhalten statt gelöscht zu werden.

## [0.6.9] – 2026-12-04

### Neu
- **Framesammler (AX.25):** Fehlt ein Paket, behält hamterm die danach intakt angekommenen zurück und zeigt alles erst lückenlos in der richtigen Reihenfolge; ist das fehlende da, bestätigt es gegenüber hamterm ab 0.6.6 (Probeversuch) sofort bis zum letzten gesammelten, gegenüber anderen Programmen ebenfalls bis zum letzten lückenlos gesammelten, wenn diese nur den fehlenden Frame wiederholen (nach einer kurzen Wartezeit); wiederholen sie der Reihe nach, folgt die Bestätigung ihren Wiederholungen. Antwortet eine Gegenstelle auf die volle Bestätigung mit FRMR oder Neuaufbau, bestätigt hamterm auf dieser Verbindung nur noch vorsichtig. Wiederholungen und Echos werden erkannt und nie doppelt angezeigt.
- **Mail-Anhänge:** Mails mit Dateianhang (so liefert die Box Binärmails) zeigen nur noch ihren Text statt des Binärtextes; darunter stehen die Anhänge mit Größe, „Speichern“ (Download-Ordner), „Speichern unter …“ und „Ordner öffnen“. Bilder (JPEG, PNG, GIF, BMP) erscheinen gleich als Vorschau. Gilt auch für schon abgerufene Mails.
- **Stationsschlüssel ohne Passwort exportieren:** Unter Station → Stationsschlüssel ist „Mit Passwort schützen“ jetzt ein Schalter, ab Werk aus; die Datei ist dann wie ein Haustürschlüssel zu verwahren. Beim Import fragt hamterm nur bei geschützten Dateien nach dem Passwort.
- **Backup mit Schalter „Mit Passwort schützen“:** ab Werk ein. Ohne Schutz enthält das Backup keine Passwörter, aber neu den Teil „Stationsschlüssel“; dieser Teil steht auch in geschützten Backups zur Wahl. Ein Schlüssel aus einer älteren Sicherung, der inzwischen ersetzt wurde, wird beim Einspielen nicht wieder aktiv.
- **Spaltenbreiten in MAIL:** Ordner- und Listenspalte lassen sich am rechten Rand mit der Maus breiter oder schmaler ziehen (auch Pfeil links/rechts, Doppelklick: Standard); die Breiten bleiben gespeichert.
- **Mail weiterleiten:** Neuer Knopf „Weiterleiten“ in Posteingang, Rubriken und Gesendet: Betreff „Fwd: …“, Text mit Kopfblock der Ursprungsmail, ihre Anhänge gehen mit (einzeln entfernbar; mit Anhang nur an Rufzeichen). Verschlüsselte Mails lassen sich nicht weiterleiten.
- **Dateien an Mails anhängen:** Unter „Neue Mail“ lassen sich Dateien anhängen (zusammen höchstens 1 MB, Hinweis ab 50 KB); hamterm sendet sie als MIME-Anhang. Vorerst nur an persönliche Mails (Rufzeichen), nicht an Rubriken und nicht verschlüsselt. Im Postausgang bleibt der Anhang beim Ändern des Textes erhalten.
- **Büroklammer im Posteingang:** Mails mit Dateianhang sind in der Liste an einer Büroklammer vor dem Betreff erkennbar.
- **7plus-Empfang mit Fortschritt:** Kommt ein 7plus-Teil im Terminal herein, zeigt die Übertragungsleiste Name, Teil (z. B. 2/5) und Fortschritt; bisher erschien erst nach dem ganzen Teil eine Meldung.
- **Profil „Kenwood TH-D74 / TH-D75“ (KISS seriell):** hamterm stellt die gewählte Funk-Datenrate 1200/9600 ein (PC-Befehl AS), schaltet KISS selbst ein (TN 2,0 für Band A bzw. TN 2,1 für Band B) und beim Schließen wieder aus; das Datenband ist am Port wählbar. KISS muss am Gerät nicht mehr von Hand eingeschaltet werden.
- **Lizenzen von Drittanbietern:** Unter Einstellungen → Über hamterm zeigt „Lizenztexte anzeigen“ die Lizenzhinweise aller mitgelieferten Bibliotheken, Schriften und übernommenen Daten; sie sind in Installer und .deb enthalten.
- **Sparsames Wiederholen:** Meldet die Gegenstelle eine Lücke (REJ), sendet hamterm zuerst nur das fehlende Paket mit Abfrage. Sammelt die Gegenstelle ebenfalls, entfällt die Wiederholung der übrigen; sammelt sie nicht, wiederholt hamterm für diese Verbindung wieder wie bisher alles ab der Lücke. Voll verträglich mit AX.25 2.0.

### Geändert
- **Terminal springt beim Absenden ans Ende:** Wer weiter oben gelesen hat und eine Zeile absendet, sieht das Empfangsfenster wieder ganz unten.
- **Statusleiste über der Info-Spalte:** Das U (unbestätigte Frames) wird wie T farbig: gelb, sobald Frames offen sind, rot bei vollem Fenster (Maxframe).
- **Eigene Befehle (KISS seriell):** Ist „Beim Schließen KISS verlassen“ an, sendet hamterm C0 FF C0 und ein CR auch vor den Befehlen, damit ein noch im KISS-Modus stehender TNC sie annimmt.
- **Profil „Kenwood TH-D72 / TM-D710“:** Das Datenband (A/B) ist jetzt wählbar, und hamterm schaltet den TNC auch dann ein, wenn er am Gerät aus ist (TC 1, TN 2,x); beim Schließen des Ports und beim Beenden von hamterm schaltet es den TNC wieder aus (TC 1, TN 0,0). Beim Beenden mit seriellen Ports wartet hamterm dafür bis zu 6 s im Hintergrund.
- **Verbindungsaufbau und Trennen (AX.25):** Beim Verbinden gehen nur noch ein Viertel der eingestellten Wiederholungen (N2) als SABM hinaus, aufgerundet (bei 10 also 3); bleibt die Gegenstelle stumm, schickt hamterm zum Schluss ein DISC, damit eine nur einseitig zustande gekommene Verbindung drüben nicht stehen bleibt. Beim Trennen wird DISC höchstens halb so oft wie N2 wiederholt, aufgerundet (bei 10 also 5, bisher 3).
- **Verbindung verloren (AX.25):** Bleiben alle Abfragen unbeantwortet, sendet hamterm zum Schluss DISC statt DM, damit auch die Gegenstelle abbaut.
- **Antwort auf Abfrage mit Paket (AX.25):** Fragt die Gegenstelle mit einem Paket außer der Reihe nach (meist eine Wiederholung, weil unsere Bestätigung verloren ging), antwortet hamterm mit RR statt REJ; das vermeidet eine doppelte Wiederholung.
- **Wortwahl im Programm:** Die Notfallfunktion heißt jetzt durchgehend „Inhaltsschutz“ (Einstellungen, Tab, Mail, Info-Spalte, Meldungen); Sicherungen sind „mit Passwort geschützt“. Der Hinweis unter „Erweiterte Funktionen“ sagt klar: Kompression und Signatur sind offen beschrieben und für jeden lesbar.

### Behoben
- **Framesammler:** Nach einem REJ schickte hamterm manchmal kurz darauf noch ein RR mit derselben Bestätigung hinterher (aus einem Mitschnitt); entfällt jetzt.
- **Kenwood TH-D72 / TM-D710 (KISS seriell):** Stand das Funkgerät im PC-Befehlsmodus (TNC aus), kamen HB, KISS ON und RESTART nicht beim TNC an; die Funk-Datenrate wurde dann nicht gesetzt und KISS nicht eingeschaltet.
- **KISS seriell, Port-Neustart mit offener Verbindung:** hamterm verlässt KISS erst, wenn das Trennen (DISC) ausgesendet ist; vorher startete der TH-D75 dabei neu (z. B. beim Umstellen der Funk-Datenrate mit bestehender Verbindung).

## [0.6.5] – 2026-11-30

### Neu
- **Emojis:** Knopf 🙂 im Eingabefeld mit einer Auswahl; im hamterm-Modus und auf UTF-8-Ports gehen sie als solche hinaus, an Ports mit Windows-1252 oder CP437 als Textform (🙂 als „:-)“, 👍 als „(y)“, unbekannte als „(?)“).
- **Tabs verschieben:** im Terminal mit der Maus ziehen oder mit Strg+Umschalt+Pfeil links/rechts; die Reihenfolge bleibt beim nächsten Start.
- **Höhe des Monitors im Terminal** am oberen Rand per Maus ziehen (oder Griff anwählen und Pfeil auf/ab); sie wird gespeichert.

- **Zusammenfassung nach der Übertragung:** Ist eine Datei fertig, zeigt die Leiste statt Balken und Zählern eine Zeile mit Größe, Dauer und mittlerer Geschwindigkeit (z. B. „12,0 kB in 1 min 23 s · Ø 148 B/s“).
- **Erreichbar unter** (Einstellungen → Eingehende Verbindungen): Verbindungswünsche an alle SSIDs des eigenen Rufzeichens annehmen (Vorgabe, wie bisher), nur an Rufzeichen und SSID aus „Station“ oder an diese plus eine Liste weiterer SSIDs; Wünsche an andere SSIDs bleiben ganz ohne Antwort, damit ein anderes eigenes Gerät mit dieser SSID nicht gestört wird.
- **Getrennter Tab: „Port oder Weg ändern …“** neben „Neu verbinden“ öffnet den Verbindungsdialog mit Gegenstelle, Port und Digipeaterweg vorbelegt; die neue Verbindung übernimmt den Tab samt Verlauf.
- **Kleinere Schrift:** In Optionen → Darstellung sind jetzt auch 10 und 11 px einstellbar.

### Geändert
- **Neue Namen:** „Stationen“ heißt jetzt **Kontakte** (keine Verwechslung mehr mit „Station“ in den Optionen), „Protokoll“ heißt **Logbuch** (keine Verwechslung mit Protokolldatei und Protokollbeschreibung).
- Nach dem Programmstart heißt die Meldung in wiederhergestellten Tabs „Tab wiederhergestellt (Stand …) – nicht verbunden“.
- **Dateien im hamterm-Modus schneller:** Statt fest 2 Blöcken gehen so viele Blöcke auf einmal hinaus, wie in etwa 5 s Sendezeit passen (höchstens das Fenster der Verbindung weniger eins, damit Chat sofort durchkommt); auf AXUDP und 9600 Baud ein Vielfaches schneller, bei 1200 Baud unverändert.
- **Schriftgröße in Optionen → Darstellung** wirkt jetzt auf Terminal samt Kopfleiste, Info-Spalte und Monitor als Ganzes (Text, Statusmeldungen, Symbole, Abstände); Knöpfe werden beim Verkleinern nicht kleiner (außer im Eingabefeld, die skalieren mit ihm), Dialoge und der Rest des Programms bleiben unverändert.
- Neue Ports senden standardmäßig UTF-8 (vorhandene Ports bleiben, wie sie sind).
- AXUDP-Port anlegen: Name, Ziel und UDP-Ports sind leer mit Beispielen als Platzhalter (z. B. „HAMNET Salzburg“, „44.143.40.90“, „10094“).
- **Geschützte Mail (Notfallfunktion):** Der Betreff in der Box heißt „Secure Message“ mit einer Mail-ID aus den gesicherten Daten (z. B. „Secure Message 7F3A-91C2“), die Kopfzeile „Secure hamterm message from …“; ein Hinweis auf den Schutz steht nirgends mehr im Klartext. Mails älterer Versionen werden weiter erkannt.

### Behoben
- **Neu verbinden** lässt den Tab an seiner Stelle in der Tableiste, statt ihn ganz nach rechts zu schieben.
- **Terminal bleibt unten:** Öffnet man den Monitor (oder wächst die Eingabe), rutscht die Ansicht nicht mehr nach oben, wenn man vorher ganz unten war.
- **Rahmen- und Blockzeichen (CP437) im Terminal genau im Raster:** ┌─┐│ ░▒▓█, griechische und mathematische Zeichen kamen aus einer Ersatzschrift anderer Breite, Boxen verrutschten; sie kommen jetzt aus der mitgelieferten JetBrains Mono mit derselben Zeichenbreite wie IBM Plex Mono (Ausnahme: die seltenen ₧ ⌐ ⌠ ⌡ ⁿ).
- **Linux: Emojis als Kästchen oder einfarbig:** Die Farb-Emoji-Schrift wird jetzt bevorzugt; das .deb-Paket empfiehlt dazu fonts-noto-color-emoji (wird bei apt mitinstalliert).
- **Linux: dauerhafte CPU-Last im Leerlauf:** Der grüne Port-Punkt in der Titelleiste pulsierte endlos; er pulsiert jetzt nur einmal kurz, wenn ein Frame empfangen wird.
- **Sendezeit im Dialog „Datei übertragen“ (Bild)** war oft viel zu hoch, weil die Ruhezeit der Verbindung mitgerechnet wurde; sie kommt jetzt aus der gemessenen Laufzeit der Verbindung (ohne Messung aus der Funk-Datenrate des Ports, z. B. „geschätzt bei 9600 Baud“).

## [0.6.3] – 2026-11-29

### Neu
- **//ACTIVITY** (//ACT) nennt die Zeit seit der letzten Eingabe des Funkers; **//MHEARD** (//MH) listet die zuletzt gehörten Stationen mit Zeit und Port.
- **Empfangsanzeige der Ports:** Ein AXUDP-Port ohne Empfang in den letzten 10 Minuten zeigt einen hohlen grünen Punkt und in der Portliste „Bereit, nichts empfangen“; der Tooltip nennt „zuletzt empfangen vor …“.
- **//UPTIME** nennt die Laufzeit von hamterm und der Verbindung; Platzhalter **%uptime%** für Texte und Vorlagen.
- **Mail-Signatur als Vorschau:** Beim Schreiben steht die Signatur nicht bearbeitbar unter dem Text, genau dort, wo sie beim Senden angehängt wird.

### Geändert
- **//RT** (//RTT) misst jetzt die Umlaufzeit von Station zu Station wie in Packet-Programmen üblich: hamterm antwortet mit „//E //RT <Kennung>“, die Gegenstelle schickt „//RT <Kennung>“ zurück, hamterm meldet die Zeit (z. B. „Umlaufzeit OE5DXL <-> OE2WAO: 1,8 s“); das funktioniert auch über Digipeater und Knoten. Ein Echo gibt nur diese Rückmeldung unverändert zurück.
- Datei übertragen: Der Dialog ist nie höher als das Fenster; Kopf und „Übertragen“ bleiben sichtbar, der Inhalt scrollt. Bildgröße und Qualität stehen nebeneinander.

### Behoben
- //HELP löste bei einem zweiten hamterm eine Antwortflut aus: Die Befehlsliste begann mit „//HELP“ am Zeilenanfang. Die Antwort steht jetzt in einer Zeile, keine automatische Antwortzeile beginnt mehr mit „/“, und eine Zeile mit mehreren Befehlen gilt nicht als Befehl.

## [0.6.2] – 2026-11-29

### Neu
- **Fernsteuerbefehle „//“** der Gegenstelle: //HELP, //INFO, //NEWS, //NAME, //RT (Laufzeit von hamterm und der Verbindung), //TIME, //VERSION, //ECHO, //RING und //QUIT bzw. //BYE; einschaltbar unter Optionen › Station (Vorgabe an), nicht bei Mailboxen und Digis aus dem Stationsverzeichnis, höchstens 10 je Minute.
- **//NAME** trägt die Gegenstelle mit ihrem Namen ins Stationsverzeichnis ein (neuer Eintrag, falls sie noch fehlt).
- **//QUIT** sendet den Abschiedstext und trennt danach; **//RING** klingelt mit Ton und Hinweis (bei „Nicht stören“ nicht).
- **Texte und Vorlagen:** neue Vorlagen für //INFO, //NEWS, den Abschied bei //QUIT und die **Mail-Signatur**.
- **Mail-Signatur:** Häkchen „Signatur anhängen“ beim Schreiben (Vorgabe an); die Signatur steht nach der Trennzeile „-- “ und wird bei einer Antwort mit vorhandener Signatur nicht doppelt angehängt.
- **KISS über TCP:** Anbindung an Direwolf auf demselben oder einem anderen Rechner (Vorgabe 127.0.0.1:8001, Kanal 0 bis 15); zwei Funkgeräte an einem Direwolf sind zwei Ports mit Kanal 0 und 1.
- **KISS seriell:** Anbindung über USB oder Bluetooth-COM-Port an Funkgeräte mit eingebautem TNC (Kenwood TH-D75 mit KISS am Gerät, TH-D72 / TM-D710 mit Kenwood-Einschaltfolge, eigene Befehle); Schnittstellenliste mit „Neu einlesen“, Eingabe von Hand möglich.
- Beim Kenwood-Profil schaltet hamterm den TNC beim Öffnen ein und beim Schließen wieder in den Normalbetrieb zurück.
- **Funk-Datenrate** (1200 oder 9600) je Port als Startwert der Zeitgeber, beim Kenwood-Profil zugleich für den Befehl `HB`.
- Anzeige „getrennt, verbinde neu“ (Statusleiste, Port-Anzeige, Portliste), wenn ein KISS-Port ausfällt; KISS über TCP verbindet sich selbst neu (2 bis 30 s), ein serieller Port versucht es alle 5 s.
- Hinweis im Port-Dialog: KISS über TCP zu einem entfernten Rechner hat keinen Zugangsschutz.
- **Port-Menü in der Titelleiste:** Klick auf einen Port öffnet „Neu verbinden“ (seriell mit Einschaltfolge, TCP ohne Wartezeit), „Ausschalten“/„Einschalten“ und „Port-Einstellungen …“.
- **Ports ausschalten:** Schalter „aktiv“ je Port; ein ausgeschalteter Port wird nicht geöffnet, hat in der Titelleiste einen grauen Punkt und ist beim Verbinden nicht wählbar. Zwei Profile für dasselbe Gerät sind erlaubt, solange nur eines an ist.
- **Verfügbarkeit am Rufzeichen:** Symbol in der Titelleiste (grün Online, gelb Privat, rot Nicht stören); Klick öffnet ein Menü zum Umschalten (entspricht „Eingehende Verbindungen“) und zu den Optionen.
- **TNC-Parameter** je KISS-Port (TX-Delay, Persistenz, Slot-Zeit, TX-Tail, Vollduplex); Vorgabe „Parameter des Geräts verwenden“, erst nach Abwahl änderbar und dann bei jedem Verbindungsaufbau gesendet.
- Kenwood-Profil: Verlässt der TNC den KISS-Modus (z. B. Gerät aus und ein), schaltet hamterm ihn selbst wieder ein (höchstens alle 30 s).
- **Monitor:** Schalter „Port“ zeigt je Frame den Namen des Ports.
- **Monitor:** Die Frame-Art zeigt Folgenummern und Poll/Final in der Kurzform der Packet-Monitore (z. B. SABM+, UA-, I42 = N(S) 4 und N(R) 2, I75+, RR3-, REJ1-); Erklärung im Tooltip. Die Spalte „Details“ zeigt nur noch PID und Länge.
- **Terminal in der linken Leiste** zeigt die Zahl neuer Ausgaben aller Tabs (wie Mail); auch der gerade gewählte Tab zählt, solange eine andere Ansicht offen ist.

### Geändert
- „Ports & Anbindungen“ zeigt je Port die Art (AXUDP, KISS TCP, KISS seriell); vorhandene Einstellungen und Backups werden unverändert als AXUDP übernommen.
- Doppelte KISS-Ports werden beim Speichern abgelehnt (gleiches Gerät bzw. gleiche Kombination aus Host, TCP-Port und Kanal).
- Unter „Später“ stehen nur noch AGWPE und FlexNet.
- Serielle Ports setzen beim Öffnen DTR und RTS (nötig für den TNC des TH-D72 unter Windows).

## [0.6.1] – 2026-11-29

### Neu
- **Kurzzeile der Link-Parameter** ganz oben in der Info-Spalte, gleich hoch wie die Titelleiste des Terminals (bleibt beim Blättern sichtbar): T1 mit Uhr-Symbol (hervorgehoben, solange er läuft), unbestätigte Frames „U2“, aktuelles Fenster „M3“, Sendeversuch „T0“ … „T3“ (gelb bei Wiederholung, kurz vor dem Abbruch rot), wartende Frames „Q5“ und „RNR“, wenn die Gegenstelle belegt ist; Erklärung im Tooltip.
- **Schlüssel prüfen direkt im Terminal:** Schild-Symbol in der Leiste über dem Terminal (grün bestätigt, gelb unbestätigt, rot strittig); Klick öffnet den Prüfcode zum Vergleichen mit „Stimmt überein“. Auch über „Prüfcode vergleichen …“ in der Info-Spalte erreichbar.
- **Signatur als Symbol in der Kurzzeile** der Info-Spalte (Schild grün bestätigt, gelb unbestätigt, rot strittig; Klick öffnet die Prüfung); „Gegenstelle ohne Signatur“ als durchgestrichenes Schild.
- **Monitor entpackt gepackten hamterm-Chat:** Die Zeile zeigt die Bytes so, wie sie über die Luft gehen, und im selben Eintrag darunter den Klartext; auch bei fremden Verbindungen (wer mitten in einer Verbindung einsteigt, liest ab dem nächsten Neuvorladen mit). Dateiblöcke zeigen die übertragenen Bytes.
- Hinweis unter „Erweiterte Funktionen“: Kompression und Signatur sind offen beschrieben und für jeden lesbar; die Protokollbeschreibung (verlinkt, github.com/OE2WAO/hamterm-protokoll) enthält Verfahren, Wörterbuch und Codetabellen vollständig.

### Geändert
- Noch nicht bestätigte Eingaben zeigen eine Uhr statt „…“ (gelb, sobald wiederholt wird), bestätigte wie bisher den Haken.
- Titelleiste über dem Terminal ist niedriger und immer gleich hoch wie die Kurzzeile der Info-Spalte; ein langer Pfad wird abgeschnitten (voller Pfad im Tooltip).
- Die Hilfezeile unter dem Eingabefeld wird bei kleinem Fenster (unter 720 Pixel Höhe oder 900 Pixel Breite) ausgeblendet.
- Das Abzeichen „hamterm“ am Tab entfällt; den Modus zeigt die Info-Spalte.

### Behoben
- Der Hinweis zur Geschwindigkeit in bit/s (Mauszeiger über kB/s bei einer Übertragung) verschwand sofort wieder; er bleibt jetzt stehen, solange der Mauszeiger darauf ist.
- Der Hinweis „Gegenstelle ohne Signatur“ kam während einer bestehenden Verbindung alle paar Minuten erneut (nach jeder Abfrage oder Wiederholung); jetzt einmal je Verbindung und Station.

## [0.6.0] – 2026-11-28

### Neu
- **hamterm-Modus** zwischen zwei hamterm-Stationen: Chat und Dateien gleichzeitig über eine Verbindung, Datei-Verfahren „hamterm“ (Senden und Empfangen parallel, jede Richtung einzeln abbrechbar, Chat bleibt währenddessen bedienbar).
- **Verbindungsdetails** in der Info-Spalte (Modus, Gegenstelle, Nutzdaten gegenüber gesendeten Bytes, Verwaltung, Durchsatz) und Abzeichen „hamterm“ am Tab.
- Einstellungsbereich **„Erweiterte Funktionen“** mit Schalter für den hamterm-Modus (auch während einer Verbindung umschaltbar; Ausschalten beendet den Modus auf beiden Seiten).
- **Notfallfunktionen freischalten** unter „Erweiterte Funktionen“: Schalter mit Rechtshinweis (erst nach „Verstanden, einschalten“ aktiv), Schalter zum automatischen Annehmen des Inhaltsschutzes (Vorgabe aus), Hinweis auf ein Backup des Stationsschlüssels; ohne Freischaltung ist der Inhaltsschutz nicht erreichbar.
- Der **Monitor** zeigt hamterm-Blöcke dekodiert.
- **Signatur im hamterm-Modus** (Oberfläche): Haken am Tab (grün bestätigt, ○ unbestätigt, rot strittig; Warnzeichen bei Prüfzeichen-Fehlern), Abschnitt „Sicherheit“ in der Info-Spalte (Signatur, Fingerabdruck, Prüfcode, Prüfzeichen-Fehler, Verfahren, Inhaltsschutz der Notfallfunktionen), nicht bestätigte Nachrichten mit Warnfarbe und Hinweis „nicht bestätigt“, Systemzeilen zu fehlenden Blöcken und abweichenden Rufzeichen, dauerhaftes Tab-Abzeichen „Modus beendet (nicht bestätigt)“ und ein Warnungsdialog bei strittigem Schlüssel (Prüfcode vergleichen, zusätzlich annehmen, ersetzen, später).
- **Chat im hamterm-Modus wird gepackt** (eigenes Verfahren mit eingebautem Wörterbuch, in unseren Proben rund 60 % kürzer als Klartext und 40 % kürzer als //COMP); die Info-Spalte zeigt unter „Kompression“ Klartext, Gesendetes und die Ersparnis. Mit hamterm-Gegenstellen älterer Version läuft der Chat ungepackt wie bisher.
- Dateien zwischen hamterm-Stationen werden automatisch gepackt; bricht der Sender ab oder reißt die Verbindung, setzt ein erneutes Senden derselben Datei dort fort, wo sie aufgehört hat, auch in einer späteren Verbindung (beide Seiten mit dieser Version).
- Info-Spalte zeigt die **AX.25-Werte der Verbindung** laufend: T1/Frack (aktueller Wert, läuft), T2, T3, Versuche (T), unbestätigte Pakete (U) samt wartenden, Max Frames (M) (wirksam / eingestellt), Paketlänge, „Gegenstelle belegt“ und das Laufzeit-Modell (Grundzeit, Zeit je Byte, Schwankung).
- **Bilder senden** im Dialog „Datei übertragen“: jpg/png werden vor dem Senden verkleinert (320/640/1024 Pixel oder Originalgröße, Qualität Niedrig/Mittel/Hoch) oder unverändert gesendet; angezeigt werden die geschätzte Größe und Dauer (nach der Rate der Verbindung, sonst bei 1200 Baud).
- Eine **Datei auf das Fenster ziehen** öffnet bei verbundener Sitzung den Dialog „Datei übertragen“ mit dieser Datei.
- **Bildkarte beim Empfang**: Ein JPEG, das über hamterm ankommt, erscheint im Verlauf als Karte und wird während des Empfangs schrittweise schärfer; ein Klick zeigt die Datei im Ordner. Bricht der Empfang ab, bleibt der empfangene Teil als „<Name> (unvollständig).jpg“ im Download-Ordner.
- **Stationsschlüssel**: hamterm legt für das eigene Rufzeichen einen Schlüssel im Passwortspeicher an (Einstellungen → Station zeigt den Fingerabdruck); er lässt sich mit Passwort als `.hamterm-key` exportieren und auf einem zweiten Rechner importieren, ist im mit Passwort geschützten Backup enthalten (nie im Diagnosepaket) und lässt sich durch einen neuen ersetzen, den der alte unterschreibt.
- **Schlüssel der Gegenstellen** im Stationsverzeichnis: je Rufzeichen Fingerabdruck, Status (unbestätigt, bestätigt, strittig, ersetzt), Erstkontakt, zuletzt gesehen und Prüfcode zum Vergleichen mit der Gegenstelle; Schlüssel lassen sich bestätigen, zusätzlich annehmen, ersetzen oder entfernen; die Schlüssel sind Teil der Sicherung (Stationen).
- **Signierter hamterm-Modus** (Version 3) zwischen hamterm-Stationen dieser Version: Beide Seiten weisen sich beim Modusbeginn mit ihrem Stationsschlüssel aus, jede Nachricht und jeder Dateiblock trägt ein Prüfzeichen; verfälschte, wiederholte oder fremde Blöcke erscheinen als „nicht bestätigt“, fehlende Blöcke werden gemeldet, ein neuer Schlüssel zu einem bekannten Rufzeichen gilt als strittig, und eine bekannte Gegenstelle ohne Signatur wird angezeigt. Mit älteren hamterm-Versionen oder gesperrtem Passwortspeicher läuft der Modus wie bisher ohne Signatur.
- **Gruppenschlüssel** unter „Erweiterte Funktionen → Notfallfunktionen“ (nur bei eingeschalteten Notfallfunktionen): anlegen mit Namen, als `.hamterm-group`-Datei speichern, als QR-Code zeigen, Text kopieren, aus Datei oder Text einlesen (Tippfehler und doppelte Schlüssel werden erkannt), löschen; der Schlüssel liegt versiegelt im Passwortspeicher und ist im Backup mit Passwort enthalten.
- **Inhaltsschutz im Terminal (Notfallfunktion)** (nur mit eingeschalteten Notfallfunktionen beider Seiten und signiertem hamterm-Modus): Schloss-Symbol über dem Terminal, Auswahl Stationsschlüssel oder ein eigener Gruppenschlüssel; die Gegenstelle wird gefragt (Annehmen/Ablehnen, nach 60 s „keine Antwort“) oder nimmt automatisch an; danach laufen Chat und Dateien geschützt (auch mitten in einer Übertragung), jede empfangene Nachricht zeigt den verwendeten Schlüssel, Tab und Eingabefeld erscheinen in der Schutzfarbe (unter „Darstellung“ einstellbar), Systemzeilen melden ein, aus und abgelehnt mit Grund. Beendet die Gegenstelle den Schutz oder endet der Modus, bleibt die Eingabe gesperrt, bis du „Klartext senden“ bestätigst; Klartext während des Schutzes wird als ungeschützt empfangen markiert. Bei strittigem Schlüssel ist das Symbol gesperrt.
- **Geschützte Mail (Notfallfunktion)** (nur mit eingeschalteten Notfallfunktionen): Beim Schreiben ein Schalter für den Inhaltsschutz – an eine Station nur mit bekanntem, nicht strittigem Schlüssel (aus einer Verbindung im hamterm-Modus), an eine Rubrik nur mit einem gewählten Gruppenschlüssel, sonst gesperrt mit Grund. Die Mail besteht aus einer lesbaren Kopfzeile und reinem 7-Bit-Text, Betreff und Text sind geschützt, die Box sieht nur eine neutrale Kopfzeile. Der Mail-Leser öffnet sie automatisch, markiert die Mail in der Schutzfarbe und zeigt „von OE2WAO, Schlüssel bestätigt/unbestätigt/strittig/unbekannt“, Fingerabdruck, signierten Zeitpunkt und Abweichungen (Box-Absender, Empfänger); falscher Schlüssel, fehlender Gruppenschlüssel oder verfälschte Mails ergeben eine klare Meldung. Antworten auf geschützte Mails zitieren nicht. Ist der Schutz-Haken gesetzt, die Mail aber gerade nicht zu schützen (etwa nach Wechsel zu einem Empfänger ohne Schlüssel), wird sie nicht gesendet, sondern mit Grund gemeldet; der Haken bleibt (auch im Entwurf), bis du ihn entfernst.

### Geändert
- T1 passt sich an Paketgröße, Last und Schwankung der Strecke an; vor der ersten Messung zählen Digipeater mit, nach einer Wiederholung bleibt der verlängerte T1 bis zur nächsten gültigen Messung; auf schnellen Strecken (AXUDP) liegt T1 von Anfang an nahe der gemessenen Laufzeit.
- Im Dialog „Datei übertragen“ steht „hamterm“ immer zur Wahl; ist es gerade nicht möglich, steht der Grund dabei (Gegenstelle ohne hamterm-Modus, wird ausgehandelt, in den Optionen ausgeschaltet). Im hamterm-Modus sind die alten Verfahren sichtbar, aber gesperrt.
- Das Abzeichen „hamterm …“ einer erkannten hamterm-Gegenstelle in der Info-Spalte erscheint in der Akzentfarbe.
- Das Programmfenster lässt sich jetzt bis 640 × 480 verkleinern (bisher 900 × 600).
- Beim Verkleinern des Fensters wird die Info-Spalte schmaler statt den Terminaltext zu überdecken; erst bei sehr schmalem Fenster klappt sie zu und lässt sich über das Info-Symbol einblenden.
- Solange der hamterm-Modus ausgehandelt oder aktiv ist, werden AutoBIN, DIDADIT und YAPP verweigert; für sie den Schalter „hamterm-Modus“ ausschalten. Verbindungen zu Boxen und anderen Programmen sind unverändert.
- Läuft T1 mit unbestätigten Paketen ab, halbiert sich das Sendefenster (Max Frames) und wächst mit jeder Bestätigung wieder bis zum eingestellten Wert; nach einem Neuaufbau gilt wieder der eingestellte Wert.

### Behoben
- Bei 1200 Baud wiederholt hamterm mit den Vorgabewerten für T1 keine Pakete mehr unnötig (in der Nachbildung geprüft).

## [0.5.0] – 2026-11-26

### Neu
- **Datei übertragen** im Terminal, Verfahren wählbar:
  - **AutoBIN** senden und empfangen, Kompression Keine, ZIP oder //COMP (Huffman, kompatibel zu TNT/LinPac).
  - **DIDADIT** senden und empfangen mit MD5-Prüfung; abgebrochene Empfänge werden fortgesetzt. An OpenBCM zum Lesen einmalig `ALTER BINMODE DIDADIT`.
  - **YAPP/YAPP-C** senden und empfangen, Empfang startet automatisch; Fortsetzen abgebrochener Empfänge. An OpenBCM nur im Fileserver (`FS YGET`/`YPUT`).
  - Fortschrittsleiste mit Verfahren und Geschwindigkeit, Abbrechen, „Teildatei verwerfen“.
  - Höchstens 10 MB je Datei in beide Richtungen; Dateien landen im Download-Ordner und überschreiben nie.
  - Systemzeile „Datei gespeichert unter …“ mit Link „Ordner öffnen“.
- **7plus:**
  - Teile aus dem Terminal (z. B. beim Lesen mit `R <nr>`) und aus Mails werden gesammelt und zusammengesetzt, sobald alle da sind; Meldung mit Link „Ordner öffnen“.
  - Mail-Leser: „7plus zusammensetzen“ mit Anzeige der vorhandenen Teile.
  - „Datei als 7plus senden…“ legt je Teil eine Mail in den Postausgang.
- **Neue Verbindung** schlägt den Port der letzten erfolgreichen Verbindung zum Rufzeichen vor (oder den bevorzugten Port aus dem Stationsverzeichnis).
- **Bild auf/Bild ab** blättern im Terminal und im Monitor seitenweise.

### Geändert
- Eigene SSID: Zu derselben Gegenstelle (Rufzeichen samt SSID) gibt es über alle Ports nur eine Verbindung je eigener SSID; eine zweite Verbindung bekommt automatisch eine andere SSID.
- Einstellung „Dateien automatisch empfangen“ gilt für AutoBIN, DIDADIT und YAPP.

### Behoben
- Ein zweiter Programmstart holt das laufende Fenster nach vorn, statt Protokolleinträge des ersten zu schließen.
- Stationsformular: Rückfrage nach dem Speichern, Fokus und Esc.
- Neue Verbindung markiert Vorschläge erst nach Pfeiltaste.
- Mail-Leser: Kopfzeilen-Block nicht mehr zu einem Streifen gestaucht.

## [0.4.0] – 2026-11-25

### Neu
- **Mail über TCP** (POP3/SMTP/NNTP der Mailbox, getestet mit OpenBCM; Host und Ports einstellbar):
  - Lokaler Spiegel der persönlichen Mails und abonnierten Rubriken, Abgleich im Hintergrund mit Fortschritt und Countdown.
  - Lesen, Schreiben, Antworten, Postausgang; gelesen/ungelesen, Kopfzeilen, Rubrik-Beiträge.
  - Löschen persönlicher Mails löscht auch in der Box, Rubriken nur lokal.
  - Mail-Passwort im Tresor; Mail schreiben aus dem Rufzeichen-Menü.
- **Terminal:**
  - Tabs werden beim Start wiederhergestellt; Anzahl der Einträge je Tab einstellbar.
  - Suche im Verlauf (Strg+F).
  - Terminal-Stil „Einfach“ neben „Messenger“, je Tab umschaltbar; Wiederholen-Symbol an eigenen Befehlen.
  - Rufzeichen-Liste im Dialog „Neue Verbindung“.

### Behoben
- Suchleiste mit fester Höhe; Tabs bei Tab-Wechsel sofort übergeben.
- Mail: Zeichensatz bei SMTP und XOVER, Entwurf bleibt erhalten, unklare Zustellung wird angehalten.

## [0.3.0] – 2026-11-24

### Neu
- **Linux und Raspberry Pi:** Pakete `.deb` für amd64, armhf (Pi 32-bit) und arm64 (Pi 64-bit).
- Tresor-Schlüssel unter Linux im Schlüsselbund, sonst in einer Schlüsseldatei.
- Linux-Anpassungen: Ports unter 1024, Mitschnitt-Ordner, eigener Menüordner „Hamradio“.

### Behoben
- Gesperrter Schlüsselbund: kein Angebot zum Zurücksetzen, die Engine wartet nie auf die Entsperr-Abfrage.
- Tresor-Schlüssel wird nie überschrieben.

## [0.2.0] – 2026-11-24

### Neu
- **Stationsverzeichnis** (User, Mailbox, Digi) und **Info-Spalte** zur Gegenstelle mit Rufzeichen-Menü.
- **Verbindungsprotokoll**, durchsuchbar.
- **Hinweise** bei neuen Nachrichten (Blinken, Hinweisfenster, Zähler, Ton), Stummschalter je Tab.
- **Eingehende Verbindungen:** annehmen oder abweisen, Begrüßungstext (CTEXT), Texte und Vorlagen mit Platzhaltern.
- Eigene Station mit QTH, E-Mail, Webseite und Bemerkung; Datums- und Zeitformat einstellbar.
- Eingabe-Historie je Tab.
- **hamterm-Gegenstellen** erkennen und deren Stationsdaten abholen und übernehmen.
- **Passwort-Tresor** (mit Passwort geschützt) und **automatische Anmeldung** an Mailbox und Digi (auch SysOp).
- **Backup** erstellen und einspielen (optional mit Passwort geschützt), **Diagnosepaket**, Protokolldatei mit Stufen und Absturzberichte.
- Monitor kompakter, Details schaltbar.

## [0.1.0] – 2026-11-21

Erste Version (Windows).

### Neu
- Eigener AX.25-Protokollkern (Connected Mode) mit Anbindung über **AXUDP** (HAMNET).
- **Terminal** mit Tabs je Verbindung, Weiterverbindung über Knoten im Tab, Zustellstatus eigener Zeilen.
- **Monitor** mit Filter, Zeitstempel, Hex-Ansicht, Info-/UI-/Status-Frames, Debug-Ansicht und pcap-Mitschnitt.
- **Einstellungen:** Ports, Station, Aussehen (Hell/Dunkel, Farben), Sprache Deutsch/Englisch.
