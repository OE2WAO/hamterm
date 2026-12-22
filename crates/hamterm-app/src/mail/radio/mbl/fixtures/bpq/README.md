# BPQMail-Fixtures (synthetisch)

Diese Dateien sind **keine Mitschnitte**. Sie sind aus den Formatstrings im
LinBPQ-Quelltext gebaut, wie sie in
`docs/protokolle/bpqmail-benutzerdialog.md` stehen
(BBSUtilities.c: `ListMessage`, `ReadMessage`, `DoKillCommand`,
`CreateMessage`, `ProcessMsgTitle`, `CreateMessageFromBuffer`, `TrytoSend`,
`ProcessLine`; MailDataDefs.c: `BBSSID`, `NewUserPrompt`).

BPQ schickt nur CR als Zeilenende; hier ist es als `\n` gespeichert (so kommt
der Text dekodiert beim Profil an). Dateien mit `label|text` enthalten je
Zeile einen Einzelfall.
