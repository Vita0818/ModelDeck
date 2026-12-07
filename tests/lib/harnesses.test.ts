import { describe, expect, it } from "vitest";
import { hasHarnessUpdate } from "@/lib/api/harnesses";
import { parseRoute, serializeRoute } from "@/components/app/routes";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import zhTW from "@/i18n/locales/zh-TW.json";
import ja from "@/i18n/locales/ja.json";

describe("harness versions", () => {
  it.each([
    ["1.2.9", "1.2.10", true],
    ["2.0.0", "1.9.0", false],
    ["1.2.0", "1.2.0", false],
    ["1.0.0-alpha.2", "1.0.0-alpha.10", true],
    ["1.0.0-alpha", "1.0.0", true],
    ["1.0.0", "1.0.0-beta.1", false],
    ["1.0.0+dev", "1.0.0+other", false],
    [null, "1.0.0", false],
    ["1.0.0", null, false],
    ["custom", "1.0.0", false],
    ["1.0.0-alpha.1", "1.0.0-alpha", false],
    ["v1.2.3", "1.2.4", true],
  ])("compares %s with %s", (current, latest, expected) =>
    expect(hasHarnessUpdate(current, latest)).toBe(expected),
  );
  it("persists the harness manager destination", () => {
    expect(parseRoute(serializeRoute({ kind: "harnesses" }))).toEqual({
      kind: "harnesses",
    });
  });
  function flatten(value: unknown, prefix = ""): Record<string, string> {
    return typeof value === "string"
      ? { [prefix]: value }
      : Object.assign(
          {},
          ...Object.entries(value as Record<string, unknown>).map(
            ([key, val]) => flatten(val, `${prefix}.${key}`),
          ),
        );
  }
  it.each([zh, zhTW, ja])(
    "covers the management UI in every locale",
    (locale) => {
      const reference = flatten(en.harnessManager);
      const translated = flatten(locale.harnessManager);
      expect(Object.keys(translated)).toEqual(Object.keys(reference));
      for (const [key, value] of Object.entries(reference)) {
        expect(translated[key].trim()).not.toBe("");
        expect(translated[key].match(/\{\{.*?\}\}/g)).toEqual(
          value.match(/\{\{.*?\}\}/g),
        );
      }
    },
  );
});
