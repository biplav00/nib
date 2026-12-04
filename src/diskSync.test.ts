import { describe, expect, it } from "vitest";
import { canOverwrite, isCrlf } from "./diskSync";

describe("canOverwrite", () => {
  it("allows a save when the disk still matches what was loaded", () => {
    expect(canOverwrite("a\n", "a\n", false)).toBe(true);
  });
  it("refuses the first save after the file changed on disk (an agent edited it)", () => {
    expect(canOverwrite("agent edit\n", "a\n", false)).toBe(false);
  });
  it("allows the second, deliberate save after the conflict was shown", () => {
    expect(canOverwrite("agent edit\n", "a\n", true)).toBe(true);
  });
  it("allows recreating a file that was deleted", () => {
    expect(canOverwrite(null, "a\n", false)).toBe(true);
  });
});

describe("isCrlf", () => {
  it("detects an all-CRLF file", () => expect(isCrlf("a\r\nb\r\n")).toBe(true));
  it("leaves LF files alone", () => expect(isCrlf("a\nb\n")).toBe(false));
  it("leaves mixed files alone so bare \\n still splits lines", () => expect(isCrlf("a\r\nb\nc")).toBe(false));
  it("catches a bare \\n at the very start", () => expect(isCrlf("\na\r\n")).toBe(false));
  it("treats a file with no line breaks as LF", () => expect(isCrlf("abc")).toBe(false));
});
