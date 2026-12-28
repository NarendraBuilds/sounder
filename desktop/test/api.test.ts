import { describe, expect, test } from "bun:test";
import { isTauri } from "../src/lib/api";

describe("api", () => {
  test("detects that tests run outside Tauri", () => {
    expect(isTauri()).toBe(false);
  });
});
