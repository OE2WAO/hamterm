import { describe, expect, it } from "vitest";
import { ENGINE_MESSAGES } from "./engineMessages";
import { isTransientVaultError } from "./vaultError";

describe("vorübergehende Tresorfehler", () => {
  it("gleiches Ergebnis in jeder Sprache", () => {
    for (const [de, en, it] of ENGINE_MESSAGES) {
      expect(isTransientVaultError(en), en).toBe(isTransientVaultError(de));
      expect(isTransientVaultError(it), it).toBe(isTransientVaultError(de));
    }
    expect(ENGINE_MESSAGES.filter(([de]) => isTransientVaultError(de)).length).toBe(3);
  });
});
