import { describe, expect, it } from "vitest";
import { isValidWebsite } from "./weburl";

describe("isValidWebsite", () => {
  it("akzeptiert http und https", () => {
    for (const ok of ["https://oe5dxl.example.org", "http://example.org/x?y=1", "HTTPS://example.org"]) {
      expect(isValidWebsite(ok), ok).toBe(true);
    }
  });
  it("weist alles andere ab (wie das Backend)", () => {
    for (const bad of [
      "javascript:x",
      "file:///C:/Windows/notepad.exe",
      "data:text/html,x",
      "ftp://example.org",
      "https://",
      "https:///x",
      " https://example.org",
      "",
      "mailto:a@b.c",
      "https://a.com\r\nx",
      "https://?x",
      "https://#x",
      "https://@h",
      "https://user:pw@host",
      "https://user@host",
      "https://host/a b",
      "https:javascript:alert(1)",
      "https:\\\\host",
      "https://\\host",
      "http://[bad",
    ]) {
      expect(isValidWebsite(bad), bad).toBe(false);
    }
  });
});
