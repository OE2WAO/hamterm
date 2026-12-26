# Fehlersuche bei Ports

Such dir das passende Anzeichen. Im unteren Teil stehen alle Fehlermeldungen des Formulars.

::: tip Der Monitor zeigt, wo es hakt
Öffne den **[[nav_monitor]]**. Siehst du fremde Pakete, funktioniert der Empfang. Siehst du nur eigene, fehlt der Rückweg.
:::

## Der Port wird nicht grün {#not-ready}

Zeige mit der Maus auf den Port in der Titelleiste, dort steht der genaue Grund.

| Meldung | Ursache | Abhilfe |
|---|---|---|
| UDP-Port ist belegt | Ein anderes Programm verwendet ihn, oder hamterm läuft zweimal | Anderes Programm beenden, dann **[[port_retry]]** |
| Gegenstelle nicht auflösbar (AXUDP) | Name falsch, Netz oder VPN war beim Start noch nicht da, oder die Adresse ist IPv6 | Netz und Adresse prüfen (nur IPv4), dann **[[port_retry]]**. Von selbst versucht hamterm es hier nicht noch einmal. |
| Verbindung zum TNC fehlgeschlagen | Direwolf läuft nicht, falsche Adresse oder Firewall | Direwolf starten, Adresse und Port 8001 prüfen |
| Gerät nicht gefunden | Kabel, Treiber oder andere Nummer der Schnittstelle | Gerät einschalten, **[[po_rescan]]**, neu wählen |
| Gerät ist belegt | Anderes Programm oder zweiter Port | Dort schließen, dann **[[port_reconnect]]** |
| Gerät lässt sich nicht öffnen (Linux) | Berechtigung fehlt | [[po_hint_linux]] |
| Tongerät nicht gefunden | Soundkarte abgesteckt oder umbenannt | Anstecken, im Formular neu wählen |
| PTT lässt sich nicht schalten | Falsche Schnittstelle oder belegt | Siehe [PTT](./ptt) |
| Abtastrate reicht für FSK nicht | Soundkarte zu langsam eingestellt | Im Betriebssystem 48 000 Hz wählen |
| [[port_base_off]] | Weiteres Modem ohne seinen Grundport | Grundport einschalten |

Bei „[[port_base_missing]]“ oder „[[port_base_not_soundcard]]“ wähle im Formular des weiteren Modems einen anderen **[[po_md_base]]**.

## Nichts wird empfangen {#nothing-received}

**AXUDP**
1. Hat der Sysop deine IP-Adresse und deinen lokalen UDP-Port eingetragen?
2. Lässt die Firewall hamterm durch? Leitet der Router den Port weiter?
3. Ist **[[po_keepalive]]** eingeschaltet?

**KISS**
1. Zeigt der TNC oder Direwolf selbst Empfang an? Wenn nicht, liegt es am Funkgerät oder am Ton.
2. Ist der TNC im KISS-Modus? Prüfe die **[[po_init]]**.
3. Stimmen **[[po_baud]]** und **[[po_channel]]**?

**Soundkarte**
1. Bewegt sich die Anzeige **[[po_sc_level]]**? Wenn nicht, ist der falsche Eingang gewählt.
2. Liegt der Pegel zwischen −20 und −6 dBFS?
3. Leuchtet **[[po_sc_dcd]]** bei einem Signal? Wenn nicht, stimmen Verfahren oder Geschwindigkeit nicht.
4. Sind die Audioverbesserungen des Betriebssystems aus? Siehe [Soundkarte](./soundcard).

## Der Sender geht nicht an {#no-ptt}

1. Ist bei **[[po_calls]]** dein Rufzeichen angehakt?
2. Ist der Kanal dauernd belegt? hamterm wartet, bis er frei ist.
3. Soundkarte: Prüfe [PTT](./ptt), Art und Schnittstelle.
4. KISS über TCP: Die PTT schaltet das andere Programm, zum Beispiel Direwolf.

## Der Sender geht an, aber niemand antwortet {#no-answer}

1. Stimmen Frequenz, Rufzeichen und SSID der Gegenstelle?
2. Ist der **[[po_sc_tx_level]]** zu hoch? Das ist die häufigste Ursache. Verringere ihn und versuche es erneut.
3. Erhöhe **[[po_tnc_txdelay]]** auf 400 oder 500 ms.
4. Verwenden beide Seiten dasselbe Verfahren und dieselbe Geschwindigkeit?
5. Höre mit einem zweiten Empfänger, ob überhaupt Ton gesendet wird.

## Verbindung steht, ist aber zäh {#slow}

1. Verringere **[[po_paclen]]** auf 128 oder 64.
2. Verringere **[[po_maxframe]]** auf 1 oder 2.
3. Prüfe, ob **[[po_radio_baud]]** zur Funkstrecke passt.
4. Erhöhe **[[po_tnc_txdelay]]** in Schritten von 50 ms.

Was die Werte bewirken, steht unter [Parameter](./parameters).

## Der Sender bleibt an {#stuck-ptt}

1. Schalte sofort das Funkgerät aus.
2. Schalte am Funkgerät den Sendezeitbegrenzer (TOT) ein.
3. Prüfe die PTT-Art, siehe [PTT](./ptt).

Endet hamterm unerwartet, hängt es von der PTT-Art ab, was geschieht:

- **CI-V:** Das Funkgerät erhält keinen Befehl zum Aufhören und kann weitersenden. Den Stecker zu ziehen hilft hier nicht, denn das Funkgerät wartet auf diesen Befehl.
- **CM108/CM119:** Der Sender bleibt an, bis der USB-Stecker gezogen wird.

## Meldungen im Formular {#messages}

Diese Meldungen erscheinen beim Speichern. Der Port wird erst gespeichert, wenn alles stimmt. Statt der Wörter in geschweiften Klammern zeigt hamterm den Namen oder Wert, zum Beispiel statt {name} den Namen des anderen Ports.

### Alle Anbindungen

| Meldung | Abhilfe |
|---|---|
| [[po_err_name]] | Jeder Port braucht einen Namen. |
| [[po_err_paclen]] | Vorgabe: 256 |
| [[po_err_maxframe]] | Vorgabe: 4 |
| [[po_err_n2]] | Vorgabe: 10 |
| [[po_err_t1]] | Mit **[[po_defaults]]** zurücksetzen. |
| [[po_err_t3]] | Vorgabe: 180000 |
| [[po_err_tnc]] | Vorgaben stehen unter [Parameter](./parameters#tnc). |

### Netzwerk (AXUDP, KISS über TCP)

| Meldung | Abhilfe |
|---|---|
| [[po_err_host]] | Adresse der Gegenstelle bzw. des Rechners mit Direwolf eintragen. |
| [[po_err_host_invalid]] | Nur die Adresse eintragen, ohne `http://` und ohne Portnummer. |
| [[po_err_host_ipv4]] | IPv6-Adressen gehen nur bei KISS über TCP und beim externen Modem. |
| [[po_err_remote]] | Den Wert nennt der Sysop der Gegenstelle. |
| [[po_err_local]] | Ohne Absprache denselben Wert wie beim Ziel nehmen. |
| [[po_err_dup_local]] | Einen anderen lokalen Port wählen oder den anderen Port ausschalten. |
| [[po_err_tcp_port]] | Bei Direwolf 8001. |
| [[po_err_channel]] | Meist 0. |
| [[po_err_dup_tcp]] | Für einen zweiten Kanal eine andere Kanalnummer eintragen. |

### Serielle Schnittstelle

| Meldung | Abhilfe |
|---|---|
| [[po_err_device]] | Gerät anstecken und **[[po_rescan]]** anklicken. |
| [[po_err_dup_device]] | Den anderen Port ausschalten oder dort ein anderes Gerät wählen. |
| [[po_err_baud]] | Meist 9600, bei CI-V 115200. |
| [[po_err_init_lines]] | Befehle deines TNC eintragen, siehe [KISS seriell](./kiss-serial). |

### Soundkarte und PTT

| Meldung | Abhilfe |
|---|---|
| [[po_sc_err_input]] | Das Tongerät des Funkgeräts wählen. |
| [[po_sc_err_output]] | Das Tongerät des Funkgeräts wählen. |
| [[po_sc_err_level]] | Mit 30 % beginnen. |
| [[po_sc_err_ptt_device]] | Zum Einstellen des Empfangs vorerst **[[po_sc_ptt_none]]** wählen. |
| [[po_sc_err_civ_addr]] | Die Adresse steht im CI-V-Menü des Funkgeräts. |
| [[po_sc_err_dup_input]] | Für ein zweites Verfahren ein [weiteres Modem](./modems#second) anlegen. |
| [[po_sc_err_dup_output]] | Ebenso. |
| [[po_sc_err_dup_ptt]] | Jede PTT gehört genau einem Port. |

### Verfahren und weitere Modems

| Meldung | Abhilfe |
|---|---|
| [[po_md_err_base]] | Zuerst einen Port mit Soundkarte anlegen. |
| [[po_md_err_baud]] | Einen Wert aus der Liste wählen. |
| [[po_md_err_fsk_baud]] | Höchstens 9600 wählen. |
| [[po_md_err_tones]] | Für 1200 Baud: Mitte 1700, Shift 1000. |
| [[po_md_err_dup]] | Ein anderes Verfahren oder eine andere Geschwindigkeit wählen. |
| [[po_md_err_base_used]] | Zuerst das weitere Modem ändern oder löschen. |

### Externes Modem

| Meldung | Abhilfe |
|---|---|
| [[po_em_err_port]] | ARDOP 8515, VARA 8300. |
| [[po_em_err_attempts]] | Vorgabe: 5 |
| [[po_em_err_dup]] | Jedes Modem gehört zu genau einem Port. Für ein zweites Modem wähle einen um mindestens 2 höheren Befehlsport. |

## Nichts davon hilft?

Melde das Problem auf [GitHub](https://github.com/OE2WAO/hamterm/issues), auf Deutsch oder Englisch. Nenne dabei Anbindung, Funkgerät, Betriebssystem und den genauen Text der Meldung.
