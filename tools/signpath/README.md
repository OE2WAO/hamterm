# Windows-Signatur über SignPath

Der CI-Auftrag `release-windows` (`.github/workflows/ci.yml`) baut den Windows-Installer und lässt ihn von [SignPath](https://signpath.org) signieren. Ohne die Angaben unten baut er unsigniert.

**Derzeit nicht in Betrieb:** hamterm hat kein Zertifikat, Releases sind unsigniert. Vor dem Einschalten die Handbuchseite `help/code-signing` (DE/EN) wieder um die von SignPath verlangten Angaben ergänzen, Vorlage im Commit `acedfea`.

## Einrichten

In SignPath, Projekt `hamterm`:

- Trusted Build System „GitHub.com“ mit dem Projekt verknüpfen
- Artifact Configurations `app` und `installer` mit dem Inhalt der gleichnamigen Dateien hier anlegen
- Signing Policies `test-signing` und `release-signing`, beide mit Freigabe von Hand

Auf GitHub unter Settings → Secrets and variables → Actions:

| Art | Name | Wert |
|---|---|---|
| Variable | `SIGNPATH_ORGANIZATION_ID` | Kennung der Organisation in SignPath |
| Secret | `SIGNPATH_API_TOKEN` | Token eines Benutzers, der Anträge stellen darf |
| Variable | `BUILD_WINDOWS` | `true`, damit Tags den Installer bauen |

## Ablauf

1. Probelauf: Actions → CI → Run workflow mit dem Häkchen „windows“ (`test-signing`). Der Installer liegt danach als Artefakt `windows` am Lauf.
2. Release: Tag `v*` (`release-signing`).

Je Lauf gibt es zwei Anträge nacheinander, erst `hamterm.exe`, dann der Installer: SignPath kann nicht in einen NSIS-Installer hineinsignieren. Der Lauf wartet auf jede Freigabe höchstens zwei Stunden. Ohne Freigabe entsteht kein Release; dann den Lauf mit „Re-run failed jobs“ wiederholen.

Das Deinstallationsprogramm im Installer bleibt unsigniert, weil es erst beim Verpacken entsteht.
