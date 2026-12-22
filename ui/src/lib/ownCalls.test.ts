import { describe, expect, it } from "vitest";
import type { Settings } from "./api";
import { MAIL_DEFAULTS } from "./mail";
import {
  addPortToDefault, allProfiles, baseCall, callEntry, canDeleteCall, canDeleteProfile, defaultCall,
  defaultProfile, lowestSsid, mailCall, mailConfigured, mailOf, nextProfileId, outgoingCall, poolText, profileById,
  profileForLocal, profileLabel, profilesOnPort, selectAllPorts, selectAllSsids, setPortAssigned, takenSsids,
} from "./ownCalls";

const zwei = (defaultId: number): Settings =>
  ({
    station: { auto_ssid: true, send_sid: true, default_profile: defaultId },
    calls: [
      { call: "OE2WAO", name: "Mike", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [3, 1, 2], ports: [1] }] },
      { call: "OE2XKL", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 2, label: "", ssids: [0], ports: [1] }] },
    ],
  }) as unknown as Settings;

describe("eigene Rufzeichen", () => {
  it("Grundrufzeichen und Eintrag", () => {
    expect(baseCall(" oe2wao-3 ")).toBe("OE2WAO");
    expect(callEntry(zwei(1), "oe2xkl-7")?.call).toBe("OE2XKL");
    expect(callEntry(zwei(1), "")).toBeUndefined();
  });

  it("Standard-Unterkonfiguration mit Ersatz", () => {
    expect(defaultProfile(zwei(2))?.entry.call).toBe("OE2XKL");
    expect(defaultProfile(zwei(9))?.profile.id).toBe(1);
    expect(defaultCall(zwei(1))).toBe("OE2WAO");
    expect(defaultCall(null)).toBe("");
    expect(lowestSsid(defaultProfile(zwei(1))!.profile)).toBe(1);
  });

  it("Mail-Rufzeichen vorläufig: das Standard-Rufzeichen", () => {
    expect(mailCall(zwei(1))).toBe("OE2WAO");
    expect(mailCall(zwei(2))).toBe("OE2XKL");
  });
  it("Mail je Rufzeichen: mailOf und mailConfigured", () => {
    const s = zwei(1);
    expect(mailOf(s, "OE2XKL")).toBeUndefined();
    expect(mailConfigured(s, "OE2XKL")).toBe(false);
    s.calls[1].mail = { ...MAIL_DEFAULTS, host: "box.example" };
    s.calls[0].mail = { ...MAIL_DEFAULTS, radio: { ...MAIL_DEFAULTS.radio, box_call: "OE2XZR-8" } };
    expect(mailOf(s, "oe2xkl-3")?.host).toBe("box.example");
    expect(mailConfigured(s, "OE2XKL")).toBe(true);
    expect(mailConfigured(s, "OE2WAO")).toBe(true);
    expect(mailConfigured(s, "OE1ABC")).toBe(false);
    s.calls[0].mail = { ...MAIL_DEFAULTS };
    expect(mailConfigured(s, "OE2WAO")).toBe(false);
  });
  it("nur das Standard-Rufzeichen ist nicht löschbar", () => {
    expect(canDeleteCall(zwei(1), "OE2XKL")).toBe(true);
    expect(canDeleteCall(zwei(1), "OE2WAO")).toBe(false);
  });
});

const mk = (): Settings =>
  ({
    station: { auto_ssid: true, send_sid: true, default_profile: 1 },
    calls: [
      { call: "OE2XKL", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 3, label: "", ssids: [0], ports: [] }] },
      {
        call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "",
        profiles: [
          { id: 1, label: "HAMNET", ssids: [0, 1, 2, 3, 4], ports: [1] },
          { id: 2, label: "", ssids: [5, 6, 7, 8, 9, 10], ports: [] },
        ],
      },
    ],
    ports: [{ id: 1, enabled: true }, { id: 2, enabled: false }],
  }) as unknown as Settings;

describe("Hilfsfunktionen Unterkonfigurationen", () => {
  const s = mk();
  const oe2wao = s.calls[1];
  it("Kurzform", () => {
    expect(poolText([7, 0, 1, 2, 3, 4])).toBe("0–4, 7");
    expect(poolText([5])).toBe("5");
  });
  it("Bezeichnung", () => expect(profileLabel(oe2wao, oe2wao.profiles[0])).toBe("OE2WAO (0–4) · HAMNET"));
  it("Reihenfolge: Standard zuerst", () => {
    expect(allProfiles(s).map((x) => x.profile.id)).toEqual([1, 2, 3]);
    expect(profileById(s, 3)?.entry.call).toBe("OE2XKL");
  });
  it("Alle SSIDs wählt nur freie", () => {
    expect(selectAllSsids(oe2wao, 1)).toEqual([0, 1, 2, 3, 4, 11, 12, 13, 14, 15]);
    expect([...takenSsids(oe2wao, 1)]).toEqual([5, 6, 7, 8, 9, 10]);
    expect(selectAllPorts(s)).toEqual([1, 2]);
  });
  it("Port-Zuordnung, ohne Mutation", () => {
    const s2 = setPortAssigned(s, 2, 1, true);
    expect(profilesOnPort(s2, 1).map((x) => x.profile.id)).toContain(2);
    expect(profilesOnPort(s, 1).map((x) => x.profile.id)).not.toContain(2);
    expect(profilesOnPort(setPortAssigned(s2, 2, 1, false), 1).map((x) => x.profile.id)).toEqual([1]);
  });
  it("profileForLocal", () => {
    expect(profileForLocal(s, "OE2WAO-7")).toBe(2);
    expect(profileForLocal(s, "OE2WAO")).toBe(1);
    expect(profileForLocal(s, "OE9XYZ")).toBeNull();
    expect(profileForLocal(s, "OE2WAO-12")).toBeNull();
  });
  it("nextProfileId", () => {
    expect(nextProfileId(s)).toBe(4);
    expect(nextProfileId({ ...s, calls: [] })).toBe(1);
  });
  it("Löschregeln", () => {
    expect(canDeleteCall(s, "OE2WAO")).toBe(false);
    expect(canDeleteCall(s, "OE2XKL")).toBe(true);
    expect(canDeleteProfile(s, 1)).toBe(false);
    expect(canDeleteProfile(s, 2)).toBe(true);
    expect(canDeleteProfile(s, 3)).toBe(false);
  });
  it("neuer Port nur beim Standard", () => {
    expect(addPortToDefault(s, 9).calls[1].profiles[0].ports).toContain(9);
    expect(addPortToDefault(s, 9).calls[0].profiles[0].ports).not.toContain(9);
  });
  it("ausgehendes Rufzeichen", () => {
    expect(outgoingCall(oe2wao, oe2wao.profiles[0])).toBe("OE2WAO");
    expect(outgoingCall(oe2wao, oe2wao.profiles[1])).toBe("OE2WAO-5");
  });
});
