import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const listen = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: (...a: unknown[]) => listen(...a) }));

import * as api from "./api";

beforeEach(() => {
  invoke.mockReset();
  listen.mockReset();
});

describe("api-Wrapper", () => {
  it("ruft die Befehle mit camelCase-Argumenten der Rust-Namen auf", async () => {
    invoke.mockResolvedValue(7);
    expect(await api.connect(1, 3, "OE2XZR-8", "V DB0X")).toBe(7);
    expect(invoke).toHaveBeenLastCalledWith("connect", {
      port: 1,
      profile: 3,
      remote: "OE2XZR-8",
      path: "V DB0X",
    });
    await api.send(7, "hallo\n");
    expect(invoke).toHaveBeenLastCalledWith("send", { session: 7, text: "hallo\n" });
    await api.disconnect(7);
    expect(invoke).toHaveBeenLastCalledWith("disconnect", { session: 7 });
    await api.previewSsid("OE5DXL", 3);
    expect(invoke).toHaveBeenLastCalledWith("preview_ssid", { remote: "OE5DXL", profile: 3 });
    await api.startCapture();
    expect(invoke).toHaveBeenLastCalledWith("start_capture");
    await api.stopCapture();
    expect(invoke).toHaveBeenLastCalledWith("stop_capture");
    await api.openUrl("https://example.org");
    expect(invoke).toHaveBeenLastCalledWith("open_url", { url: "https://example.org" });
    await api.getSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_settings");
  });

  it("7plus-Befehle mit den Argumentnamen aus mail.rs", async () => {
    invoke.mockResolvedValue(null);
    await api.sevenplusCheck(4);
    expect(invoke).toHaveBeenLastCalledWith("sevenplus_check", { id: 4 });
    await api.sevenplusCollect(4);
    expect(invoke).toHaveBeenLastCalledWith("sevenplus_collect", { id: 4 });
    await api.sevenplusPlan("C:/a.bin");
    expect(invoke).toHaveBeenLastCalledWith("sevenplus_plan", { path: "C:/a.bin", lines: undefined });
    await api.sevenplusSend("OE2WAO", "C:/a.bin", "OE2XZR", 200);
    expect(invoke).toHaveBeenLastCalledWith("sevenplus_send", { call: "OE2WAO", path: "C:/a.bin", to: "OE2XZR", lines: 200 });
  });

  it("reicht Fehlertexte als Ablehnung durch", async () => {
    invoke.mockRejectedValue("Nur http- und https-Adressen sind erlaubt");
    await expect(api.openUrl("javascript:x")).rejects.toMatch(/http/);
  });

  it("onEngineEvent registriert den Listener vor dem Start der Weiterleitung", async () => {
    const order: string[] = [];
    const unlisten = vi.fn();
    let handler: (e: { payload: api.EngineEvent }) => void = () => {};
    listen.mockImplementation(async (name: string, h: typeof handler) => {
      order.push(`listen:${name}`);
      handler = h;
      return unlisten;
    });
    invoke.mockImplementation(async (name: string) => {
      order.push(`invoke:${name}`);
    });
    const got: api.EngineEvent[] = [];
    const un = await api.onEngineEvent((e) => got.push(e));
    expect(order).toEqual(["listen:engine", "invoke:start_events"]);
    handler({ payload: { type: "SessionData", id: 1, text: "x" } });
    expect(got).toEqual([{ type: "SessionData", id: 1, text: "x" }]);
    expect(un).toBe(unlisten);
  });

  it("Tresor-Wrapper reichen call, kind und eigenes Rufzeichen durch", async () => {
    invoke.mockResolvedValue({ login: true, sysop: false });
    expect(await api.vaultStatus("OE2XZR-8")).toEqual({ login: true, sysop: false });
    expect(invoke).toHaveBeenLastCalledWith("vault_status", { call: "OE2XZR-8", ownCall: null });
    await api.vaultStatus("OE2XZR-8", "OE2WAO");
    expect(invoke).toHaveBeenLastCalledWith("vault_status", { call: "OE2XZR-8", ownCall: "OE2WAO" });
    await api.setStationSecret("OE2XZR-8", "login", "geheim", "OE2WAO");
    expect(invoke).toHaveBeenLastCalledWith("set_station_secret", { call: "OE2XZR-8", kind: "login", value: "geheim", ownCall: "OE2WAO" });
    await api.setStationSecret("OE2WAO", "mail", null);
    expect(invoke).toHaveBeenLastCalledWith("set_station_secret", { call: "OE2WAO", kind: "mail", value: null, ownCall: null });
    await api.revealStationSecret("OE2XZR-8", "sysop", "OE2XKL");
    expect(invoke).toHaveBeenLastCalledWith("reveal_station_secret", { call: "OE2XZR-8", kind: "sysop", ownCall: "OE2XKL" });
    await api.stationLogins("OE2XZR-8");
    expect(invoke).toHaveBeenLastCalledWith("station_logins", { call: "OE2XZR-8" });
    const login = { call: "OE2XZR-8", own_call: "OE2WAO", login_user: "", login_method: "numbers" as const, login_auto: true };
    await api.saveStationLogin(login);
    expect(invoke).toHaveBeenLastCalledWith("save_station_login", { login });
    await api.resetVault();
    expect(invoke).toHaveBeenLastCalledWith("reset_vault");
  });

  it("Winlink-Befehle und Konto bei Liste/gelesen", async () => {
    invoke.mockResolvedValue(undefined);
    await api.mailList("OE2WAO", "inbox");
    expect(invoke).toHaveBeenLastCalledWith("mail_list", { call: "OE2WAO", folder: "inbox", board: "", filter: "" });
    await api.mailList("OE2WAO", "inbox", "", "x", "winlink");
    expect(invoke).toHaveBeenLastCalledWith("mail_list", {
      call: "OE2WAO",
      folder: "inbox",
      board: "",
      filter: "x",
      account: "winlink",
    });
    await api.mailMarkAllRead("OE2WAO", "inbox", "", "winlink");
    expect(invoke).toHaveBeenLastCalledWith("mail_mark_all_read", {
      call: "OE2WAO",
      folder: "inbox",
      board: "",
      account: "winlink",
    });
    await api.mailMarkAllRead("OE2WAO", "inbox");
    expect(invoke).toHaveBeenLastCalledWith("mail_mark_all_read", { call: "OE2WAO", folder: "inbox", board: "" });
    await api.winlinkSyncNow("OE2WAO");
    expect(invoke).toHaveBeenLastCalledWith("winlink_sync_now", { call: "OE2WAO" });
    await api.winlinkCheck("OE2WAO");
    expect(invoke).toHaveBeenLastCalledWith("winlink_check", { call: "OE2WAO" });
    await api.winlinkSyncNow("OE2WAO", "packet");
    expect(invoke).toHaveBeenLastCalledWith("winlink_sync_now", { call: "OE2WAO", route: "packet" });
    await api.winlinkCheck("OE2WAO", "telnet");
    expect(invoke).toHaveBeenLastCalledWith("winlink_check", { call: "OE2WAO", route: "telnet" });
    await api.winlinkAbort("OE2WAO");
    expect(invoke).toHaveBeenLastCalledWith("winlink_abort", { call: "OE2WAO" });
    await api.winlinkSetPassword("OE2WAO", "pw");
    expect(invoke).toHaveBeenLastCalledWith("winlink_set_password", { call: "OE2WAO", password: "pw" });
    await api.winlinkSetPassword("OE2WAO", null);
    expect(invoke).toHaveBeenLastCalledWith("winlink_set_password", { call: "OE2WAO", password: null });
    invoke.mockResolvedValue(true);
    expect(await api.winlinkHasPassword("OE2WAO")).toBe(true);
    expect(invoke).toHaveBeenLastCalledWith("winlink_has_password", { call: "OE2WAO" });
    await api.winlinkStatus("OE2WAO");
    expect(invoke).toHaveBeenLastCalledWith("winlink_status", { call: "OE2WAO" });
    invoke.mockResolvedValue(42);
    expect(await api.winlinkQueue("OE2WAO", ["OE1ABC"], ["x@y.at"], "Betreff", "Text", ["C:/a.txt"])).toBe(42);
    expect(invoke).toHaveBeenLastCalledWith("winlink_queue", {
      call: "OE2WAO",
      to: ["OE1ABC"],
      cc: ["x@y.at"],
      subject: "Betreff",
      body: "Text",
      files: ["C:/a.txt"],
    });
  });

  it("Ereignis mail: Winlink-Stand getrennt vom PR-Box-Stand", async () => {
    let handler: ((ev: { payload: unknown }) => void) | undefined;
    listen.mockImplementation(async (_name: string, h: (ev: { payload: unknown }) => void) => {
      handler = h;
      return () => {};
    });
    const box = vi.fn();
    await api.onMailEvent(box);
    expect(listen).toHaveBeenLastCalledWith("mail", expect.any(Function));
    handler!({ payload: { account: "winlink", call: "OE2WAO" } });
    handler!({ payload: { call: "OE2WAO", running: false } });
    expect(box).toHaveBeenCalledTimes(1);
    expect(box).toHaveBeenLastCalledWith({ call: "OE2WAO", running: false });
    const wl = vi.fn();
    await api.onWinlinkEvent(wl);
    handler!({ payload: { call: "OE2WAO", running: false } });
    handler!({ payload: { account: "winlink", call: "OE2WAO" } });
    expect(wl).toHaveBeenCalledTimes(1);
    expect(wl).toHaveBeenLastCalledWith({ account: "winlink", call: "OE2WAO" });
  });
});

describe("APRS und Kartenkacheln", () => {
  const win = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36 Edg/120.0";
  const linux = "Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.0 Safari/605.1.15";

  it("tileUrl: Windows über http://hamtile.localhost, sonst hamtile://localhost", () => {
    expect(api.tileUrl("standard", win)).toBe("http://hamtile.localhost/standard/{z}/{x}/{y}");
    expect(api.tileUrl("sat", linux)).toBe("hamtile://localhost/sat/{z}/{x}/{y}");
    expect(api.tileViaIpc).toBe(false);
  });

  it("ruft die APRS- und Kachelbefehle mit den Rust-Namen auf", async () => {
    invoke.mockResolvedValue(undefined);
    await api.aprsStations();
    expect(invoke).toHaveBeenLastCalledWith("aprs_stations");
    await api.aprsMessages();
    expect(invoke).toHaveBeenLastCalledWith("aprs_messages");
    await api.aprsSend("DL1ABC", "hallo");
    expect(invoke).toHaveBeenLastCalledWith("aprs_send", { to: "DL1ABC", text: "hallo" });
    await api.aprsMsgAction(4, "kick");
    expect(invoke).toHaveBeenLastCalledWith("aprs_msg_action", { id: 4, action: "kick" });
    await api.aprsMarkRead("OE2WAO-9", "DL1ABC");
    expect(invoke).toHaveBeenLastCalledWith("aprs_mark_read", { ownCall: "OE2WAO-9", peer: "DL1ABC" });
    await api.updateStatus();
    expect(invoke).toHaveBeenLastCalledWith("update_status");
    await api.updateCheck(true);
    expect(invoke).toHaveBeenLastCalledWith("update_check", { manual: true });
    await api.updateAck();
    expect(invoke).toHaveBeenLastCalledWith("update_ack");
    await api.updateSkip(null);
    expect(invoke).toHaveBeenLastCalledWith("update_skip", { version: null });
    await api.deviceFingerprint();
    expect(invoke).toHaveBeenLastCalledWith("device_fingerprint");
    await api.aprsBulletinsRead(12);
    expect(invoke).toHaveBeenLastCalledWith("aprs_bulletins_read", { upToId: 12 });
    await api.aprsDeletePeer("OE2WAO-9", "DL1ABC");
    expect(invoke).toHaveBeenLastCalledWith("aprs_delete_peer", { ownCall: "OE2WAO-9", peer: "DL1ABC" });
    await api.aprsBeaconNow();
    expect(invoke).toHaveBeenLastCalledWith("aprs_beacon_now");
    await api.aprsBeaconPause(true);
    expect(invoke).toHaveBeenLastCalledWith("aprs_beacon_pause", { paused: true });
    await api.aprsPasscodeCheck();
    expect(invoke).toHaveBeenLastCalledWith("aprs_passcode_check");
    await api.tileGet("standard", 5, 17, 11);
    expect(invoke).toHaveBeenLastCalledWith("tile_get", { map: "standard", z: 5, x: 17, y: 11 });
    await api.tileReload("standard", 5, 16, 18, 10, 12);
    expect(invoke).toHaveBeenLastCalledWith("tile_reload", { map: "standard", z: 5, x0: 16, x1: 18, y0: 10, y1: 12 });
    await api.tileCheck("http://a/{z}/{x}/{y}.png");
    expect(invoke).toHaveBeenLastCalledWith("tile_check", { url: "http://a/{z}/{x}/{y}.png" });
    await api.tileUsage();
    expect(invoke).toHaveBeenLastCalledWith("tile_usage");
    await api.tileClear(null);
    expect(invoke).toHaveBeenLastCalledWith("tile_clear", { map: null });
    await api.tileOpenFolder();
    expect(invoke).toHaveBeenLastCalledWith("tile_open_folder");
    await api.tileStatus();
    expect(invoke).toHaveBeenLastCalledWith("tile_status");
  });
});
