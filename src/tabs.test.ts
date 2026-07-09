import { describe, expect, it } from "vitest";
import { activeAfterClose, stepIndex } from "./tabs";

describe("stepIndex", () => {
  it("wraps forward and backward", () => {
    expect(stepIndex(3, 0, 1)).toBe(1);
    expect(stepIndex(3, 2, 1)).toBe(0); // wrap forward
    expect(stepIndex(3, 0, -1)).toBe(2); // wrap backward
  });

  it("returns -1 for an empty list", () => {
    expect(stepIndex(0, 0, 1)).toBe(-1);
  });
});

describe("activeAfterClose", () => {
  it("leaves the active id unchanged when a non-active tab closes", () => {
    expect(activeAfterClose([1, 2, 3], 2, 1)).toBe(1);
  });

  it("picks the right-hand neighbour when the active tab closes", () => {
    expect(activeAfterClose([1, 2, 3], 2, 2)).toBe(3);
  });

  it("falls back to the left neighbour when closing the last tab", () => {
    expect(activeAfterClose([1, 2, 3], 3, 3)).toBe(2);
  });

  it("returns -1 when the only tab closes", () => {
    expect(activeAfterClose([1], 1, 1)).toBe(-1);
  });
});
