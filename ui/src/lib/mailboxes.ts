// Postfachliste des Mail-Bereichs: je Rufzeichen PR-Box und Winlink-Konto als eigene Einträge.
import type { MailAccount, MailOverview, MailStatus, Settings, WinlinkStatus } from "./api";
import { mailConfigured, ownCallList } from "./ownCalls";
import { winlinkAllowed, winlinkEnabled, winlinkGroupVisible } from "./winlink";

/** `account: null` = Rufzeichen ohne eingerichtetes Postfach („nicht eingerichtet“). */
export type MailboxEntry = { call: string; account: MailAccount | null; unread: number };

export function mailboxKey(e: { call: string; account: MailAccount | null }): string {
  return `${e.call}|${e.account ?? "none"}`;
}

/** Postfächer in Reihenfolge der Rufzeichen (Übersicht, dann übrige eigene); frischer Stand geht vor der Übersicht. */
export function mailboxEntries(
  s: Settings | null | undefined,
  overview: MailOverview[],
  mailStates: Record<string, MailStatus>,
  wlStates: Record<string, WinlinkStatus>,
): MailboxEntry[] {
  const calls: { call: string; o?: MailOverview }[] = [];
  for (const o of overview) calls.push({ call: o.call.trim().toUpperCase(), o });
  for (const c of ownCallList(s)) if (!calls.some((x) => x.call === c)) calls.push({ call: c });
  const out: MailboxEntry[] = [];
  const allowed = winlinkAllowed(s);
  for (const { call, o } of calls) {
    // PR-Box aus den aktuellen Einstellungen (die Übersicht wird nach Änderungen nicht immer neu geholt); Übersicht nur ohne Einstellungen.
    const pr = s ? mailConfigured(s, call) : (o?.configured ?? false);
    const wlSt = wlStates[call];
    const fresh = winlinkGroupVisible(s, call, wlSt);
    // Frische Einstellungen können das Postfach hinzufügen (gerade eingeschaltet); die Übersicht gilt nur ohne frischen Stand.
    const wl = allowed && (winlinkEnabled(s, call) || (wlSt ? fresh : o?.winlink_visible === true));
    if (pr) out.push({ call, account: "prbox", unread: mailStates[call]?.counts.inbox_unread ?? o?.unread_prbox ?? o?.unread ?? 0 });
    if (wl) out.push({ call, account: "winlink", unread: wlSt?.counts.inbox_unread ?? o?.unread_winlink ?? 0 });
    if (!pr && !wl) out.push({ call, account: null, unread: 0 });
  }
  return out;
}
