// Spiegelt crates/hamterm-app/src/weburl.rs (validate_url): nur http/https mit Host,
// ohne Zugangsdaten und ohne Steuer- oder Leerzeichen.
export function isValidWebsite(raw: string): boolean {
  if (/[\p{Cc}\s]/u.test(raw)) return false;
  const m = /^https?:\/\//i.exec(raw);
  if (!m) return false;
  const authority = raw.slice(m[0].length).split(/[\/?#\\]/)[0];
  if (!authority || authority.includes("@")) return false;
  try {
    const u = new URL(raw);
    return (u.protocol === "http:" || u.protocol === "https:") && u.hostname !== "" && !u.username && !u.password;
  } catch {
    return false;
  }
}
