// Spiegelt crates/hamterm-app/src/vault/mod.rs (MSG_TRANSIENT, MSG_IO, is_transient_error):
// Ein vorübergehender Tresorfehler (Schlüsselbund gesperrt, Datei gesperrt) wird durch
// Warten behoben; "Passwortspeicher zurücksetzen" darf dann nie angeboten werden.
// Der Text kann schon übersetzt sein (`engineMessages.ts`), daher alle Sprachen.
const VORUEBERGEHEND = [
  "vorübergehend",
  "Schlüsselbund gesperrt",
  "temporar",
  "Keyring locked",
  "temporaneamente",
  "Portachiavi bloccato",
];
export function isTransientVaultError(text: string): boolean {
  return VORUEBERGEHEND.some((x) => text.includes(x));
}
