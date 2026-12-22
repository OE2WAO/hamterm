// Anzeige der Verschlüsselung: Name des verwendeten Schlüssels (nie geheimes Material).
import type { EncryptionInfo } from "./api";
import { fill } from "./i18n";

/** „Stationsschlüssel“ bzw. „Gruppe <Name>“ in der Sprache von `tr`. */
export function encName(tr: (k: string) => string, e: EncryptionInfo): string {
  return e.method === "group" ? fill(tr("enc_group"), { name: e.group ?? "" }) : tr("enc_station");
}
