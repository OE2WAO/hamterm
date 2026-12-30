# hamterm und AX.25 – Abweichungen vom Standard

Stand: 2026-12-12, hamterm 0.9.x. Quelle: Code in `crates/hamterm-ax25` (Protokollkern, selbst geschrieben, ohne fremden AX.25-Code) und `crates/hamterm-app/src/engine/routing.rs`.

## Grundlage

hamterm spricht **AX.25 2.0 im Verbindungsmodus** (Connected Mode) mit Modulo-8-Folgenummern; einzelne Verhaltensregeln folgen **AX.25 2.2**. Das **Frame-Format ist unverändert**: Adressfeld, Steuerfeld, PID und FCS entsprechen dem Standard, jede AX.25-Gegenstelle (TNC, BPQ, Xnet, FlexNet-Knoten, Direwolf, andere Terminalprogramme) versteht hamterm. Die Abweichungen betreffen nur **Entscheidungen**: wann bestätigt, wann wiederholt, wie lange gewartet wird, was bei Störungen geschieht.

## 1. Nicht unterstützt

| Funktion | Verhalten von hamterm |
|---|---|
| **SABME / Modulo 128** (AX.25 2.2) | Ein ankommendes SABME wird mit **DM** beantwortet, damit die Gegenstelle auf SABM (Modulo 8) zurückfällt. hamterm selbst sendet nie SABME. Frames mit 2-Byte-Steuerfeld werden nicht dekodiert. |
| **XID** (Parameter aushandeln, 2.2) | wird erkannt, aber nicht beantwortet; Parameter kommen aus den Einstellungen. |
| **SREJ** (selektive Wiederholung, 2.2) | wird nicht gesendet; die Wirkung wird über den Framesammler (Abschnitt 3) erreicht, ohne dass die Gegenstelle SREJ können muss. |
| **FRMR senden** | hamterm sendet nie FRMR (siehe 2.3). |

## 2. Abweichungen im Verbindungsablauf

### 2.1 Zurücksetzen durch die Gegenstelle: keine Daten verwerfen
Setzt die Gegenstelle eine bestehende Verbindung mit **SABM** zurück (oder kommt unerwartet ein **UA** und hamterm baut neu auf), verwirft AX.25 2.2 die unbestätigten Frames. hamterm **behält sie** und sendet sie nach dem Neuaufbau ab N(S)=0 erneut. Grund: kein stiller Datenverlust. Die Oberfläche bekommt das als „Verbindung zurückgesetzt“ gemeldet.

### 2.2 FRMR und unerwartetes UA → Neuaufbau
- Empfangenes **FRMR** → Verbindung neu aufbauen (wie AX.25 2.0).
- **UA** im verbundenen Zustand → Neuaufbau (wie AX.25 2.2, DL-ERROR C/D).
In beiden Fällen gilt 2.1: unbestätigte Frames werden wiederholt.

### 2.3 Ungültige N(R) werden ignoriert
Bestätigt die Gegenstelle mit einer N(R) außerhalb des gültigen Bereichs, sendet hamterm **kein FRMR** und baut nicht neu auf, sondern **ignoriert** die Bestätigung. Hintergrund: Nach einer Wiederholung mit verkleinertem Fenster kann eine sammelnde Gegenstelle legitim Frames bestätigen, die aus hamterms Sicht gerade „zurückgenommen“ wurden.

## 3. Empfang: Framesammler (statt Verwerfen außer der Reihe)

AX.25 2.0 verwirft I-Frames außer der Reihe und fordert mit REJ ab der Lücke neu an (Go-back-N); alles danach muss noch einmal über die Luft.

hamterm **hält intakte Frames außer der Reihe zurück** (je N(S)), wartet auf den fehlenden Frame und gibt dann alles lückenlos in der richtigen Reihenfolge aus; ein **RR bestätigt bis zum letzten** gesammelten Frame. Wiederholungen und verspätete Kopien schon angenommener Frames werden am Inhalt erkannt.

**Sicherheitsnetz:** Antwortet die Gegenstelle innerhalb von 30 s auf eine solche „volle“ Bestätigung mit FRMR oder Neuaufbau (sie hat ihr V(S) doch zurückgesetzt), baut hamterm neu auf und bestätigt auf dieser Verbindung danach nur noch **vorsichtig wie im Standard**.

Bleibt hinter einer Lücke eine weitere Lücke, sendet hamterm **kein zweites REJ, solange der angeforderte Frame aussteht**: Die laufende Wiederholung der Gegenstelle füllt die weitere Lücke meist von selbst. Ist der angeforderte Frame da, gilt das REJ als erledigt. Kommt danach wieder ein Frame außer der Reihe (neu oder schon zurückgehalten), ging bei der Wiederholung erneut einer verloren: hamterm sendet sofort ein **neues REJ** für die neue Lücke. Vorher (bis 0.9.3) wartete hamterm in diesem Fall still, bis die Gegenstelle nach ihrem T1 abfragte (in der Praxis etwa 5 s Stillstand).

## 4. Senden: Probeversuch nach REJ

Nach einem **REJ** der Gegenstelle sendet hamterm zuerst **nur den fehlenden Frame mit P=1**. Die N(R) der Antwort zeigt, ob die Gegenstelle die übrigen Frames gesammelt hat – dann entfällt die Wiederholung des Rests. Bleibt das **zweimal** ohne Erfolg, wiederholt hamterm für diese Verbindung wieder **vollständig ab N(R)** (Go-back-N, wie Standard).

## 5. Zeitgeber

### 5.1 T1 aus einem Laufzeit-Modell (statt fester Wert)
Der Standard rechnet T1 aus einem festen Startwert bzw. (2.2) aus einer geglätteten Umlaufzeit. hamterm misst die Umlaufzeit **abhängig von der Datenmenge** und lernt eine Gerade:

`Umlaufzeit ≈ Grundzeit + Zeit_je_Byte × Byte_auf_der_Strecke`

- **T1 = Vorhersage für die ausstehenden Byte + 4 × mittlere Abweichung**, begrenzt auf **1000 … 30 000 ms**.
- Vor der ersten Messung: `T1 = min(t1_init × (2 × Digipeater + 1), t1_max)`.
- Startwert für die Zeit je Byte aus der eingestellten Funk-Datenrate (1200 Bd ≈ 8,3 ms/Byte, 9600 Bd ≈ 1,0 ms/Byte); schnelle Strecken (AXUDP/HAMNET) bekommen sofort einen T1 nahe der Messung.
- Glättung: neue Messungen mit Gewicht 1/8 (Mittelwerte) bzw. 1/4 (Abweichung).

Folge: Lange Frames über langsame Strecken oder mehrere Digipeater führen nicht zu unnötigen Wiederholungen, kurze Frames über schnelle Strecken nicht zu langem Warten.

### 5.2 Karn-Regel mit Backoff
- Über **wiederholte** Frames wird **nicht gemessen** (Karn).
- Bei Wiederholungen verdoppelt sich T1 je Versuch: `min(T1 × 2^(n−1), t1_max)`. Die erreichte Verdopplung **bleibt in Kraft**, bis wieder eine gültige Messung kommt.
- Meldet die Soundkarte einen belegten Kanal (DCD), ruht T1: während einer einzelnen Belegung höchstens 20 s, über mehrere Belegungen zusammen nur etwa seine eigene Dauer. Samt Ruhen dauert T1 nie länger als 30 s.

### 5.3 T2 und T3
- **T2 (verzögerte Bestätigung): 200 ms** nach einem I-Frame in Folge.
- **T3 (Leerlauf-Abfrage): 180 s** (Vorgabe).

## 6. Sendefenster passt sich an (statt festem MAXFRAME)

Der Standard sendet immer bis zu MAXFRAME (k) unbestätigte Frames. hamterm führt ein **wirksames Fenster**:
- **Verlust** (T1 läuft ab, während Frames unbestätigt sind) → Fenster **halbieren** (mindestens 1), höchstens einmal je Verlustereignis.
- Jede Bestätigung → Fenster wächst **um 1 je bestätigtem Frame** bis zum eingestellten MAXFRAME.
- **REJ verkleinert das Fenster nicht** (die Wiederholung ab N(R) genügt).

## 7. Vorgaben

| Parameter | Vorgabe | Bereich |
|---|---|---|
| PACLEN | 256 Byte | einstellbar |
| MAXFRAME | 4 | 1 … 7 |
| N2 (Versuche je Kommando) | 10 | einstellbar |
| T1 Start / min / max | 3000 / 1000 / 30 000 ms | siehe 5.1 |
| T2 | 200 ms | fest |
| T3 | 180 000 ms | einstellbar |
| Funk-Datenrate (Startwert T1-Modell) | 1200 Bd | 1200 / 9600 |
| PID der I-Frames | F0 (kein Layer 3) | fest |

## 8. Zusammenfassung

| Bereich | Standard | hamterm |
|---|---|---|
| Folgenummern | Modulo 8 / 128 | nur Modulo 8 (SABME → DM) |
| Frames außer der Reihe | verwerfen, REJ | sammeln, bis Lücke gefüllt; Rückfall bei Ablehnung |
| nach REJ | Go-back-N | erst Probe des fehlenden Frames, nach 2 Fehlschlägen Go-back-N |
| Zurücksetzen durch Gegenstelle | unbestätigte Frames verwerfen (2.2) | behalten und neu senden |
| ungültige N(R) | FRMR / Neuaufbau | ignorieren |
| T1 | fest bzw. geglättete Umlaufzeit | Laufzeit-Modell je Byte + Karn + bleibender Backoff |
| Fenster | fest MAXFRAME | halbiert bei Verlust, wächst bei Bestätigung |
| XID, SREJ | 2.2 | nicht unterstützt |
