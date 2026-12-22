# Contributing to hamterm

**English** · [Deutsch](#deutsch)

Thank you for helping! hamterm is developed by one radio amateur in spare time, so please be patient with answers.

## Reporting bugs and ideas

- Please search the [issues](../../issues) first; maybe it is already known.
- Use the templates "Bug report" or "Idea". English or German are both fine.
- For bugs, the version (About hamterm), the operating system and the kind of port (AXUDP, KISS, sound card) help a lot. Steps to reproduce it are worth more than a long description.
- **Recordings and logs:** remove passwords, mailbox contents and anything private before attaching them. Callsigns of other stations should only appear if they agree.
- Security issues please not as a public issue, see [SECURITY.md](SECURITY.md).

## Code changes

Pull requests are welcome, but please open an issue first for anything larger, so we can agree on the approach before you invest the time.

- Build: Rust (see `rust-toolchain.toml`) and Node.js 22; `npm --prefix ui ci`, then `npm --prefix ui run tauri -- build`.
- Before a pull request please run: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all -- --check`, `npm --prefix ui test` and `npm --prefix ui run check`.
- The protocol core (`crates/hamterm-ax25`) has no I/O; access to the system goes through interfaces.
- User interface texts live in `ui/src/lib/i18n/` (de, en, it); new texts are needed in all three languages.
- Translations into further languages are very welcome.
- By contributing you agree that your contribution is published under the GPL-3.0.

---

<a id="deutsch"></a>

# Mitarbeit an hamterm

[English](#contributing-to-hamterm) · **Deutsch**

Danke für die Hilfe! hamterm entsteht in der Freizeit eines Funkamateurs, Antworten können daher etwas dauern.

## Fehler und Wünsche melden

- Bitte zuerst in den [Issues](../../issues) suchen; vielleicht ist es schon bekannt.
- Die Vorlagen „Bug report“ oder „Idea“ verwenden. Deutsch oder Englisch, beides ist in Ordnung.
- Bei Fehlern helfen die Version (Programm-Info), das Betriebssystem und die Art des Ports (AXUDP, KISS, Soundkarte). Schritte zum Nachstellen sind mehr wert als eine lange Beschreibung.
- **Mitschnitte und Protokolle:** Vor dem Anhängen Passwörter, Mailbox-Inhalte und Privates entfernen. Rufzeichen anderer Stationen nur, wenn diese einverstanden sind.
- Sicherheitslücken bitte nicht als öffentliches Issue, siehe [SECURITY.md](SECURITY.md).

## Änderungen am Code

Pull Requests sind willkommen; bei Größerem bitte zuerst ein Issue öffnen, damit wir den Weg abstimmen, bevor du Zeit investierst.

- Bauen: Rust (siehe `rust-toolchain.toml`) und Node.js 22; `npm --prefix ui ci`, danach `npm --prefix ui run tauri -- build`.
- Vor einem Pull Request bitte ausführen: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all -- --check`, `npm --prefix ui test` und `npm --prefix ui run check`.
- Der Protokollkern (`crates/hamterm-ax25`) hat keine Ein-/Ausgabe; Systemzugriffe laufen über Schnittstellen.
- Texte der Oberfläche liegen in `ui/src/lib/i18n/` (de, en, it); neue Texte werden in allen drei Sprachen gebraucht.
- Übersetzungen in weitere Sprachen sind sehr willkommen.
- Mit einem Beitrag bist du einverstanden, dass er unter der GPL-3.0 veröffentlicht wird.
