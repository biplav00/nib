import { describe, expect, it, vi } from "vitest";
import {
  createCommandRegistry,
  normalizeKey,
  resolveBinding,
  type Keymap,
} from "./commands";

describe("command registry", () => {
  it("runs a registered command and reports it handled", () => {
    const reg = createCommandRegistry();
    const run = vi.fn();
    reg.register({ id: "tab.new", run });
    expect(reg.run("tab.new")).toBe(true);
    expect(run).toHaveBeenCalledOnce();
  });

  it("returns false for an unknown command", () => {
    const reg = createCommandRegistry();
    expect(reg.run("does.not.exist")).toBe(false);
  });

  it("rejects duplicate ids", () => {
    const reg = createCommandRegistry();
    reg.register({ id: "tab.close", run: () => {} });
    expect(() => reg.register({ id: "tab.close", run: () => {} })).toThrow(
      /duplicate/,
    );
  });

  it("lists registered ids", () => {
    const reg = createCommandRegistry();
    reg.register({ id: "a", run: () => {} });
    reg.register({ id: "b", run: () => {} });
    expect(reg.ids()).toEqual(["a", "b"]);
  });
});

describe("normalizeKey", () => {
  it("orders modifiers canonically and upper-cases single chars", () => {
    expect(
      normalizeKey({
        key: "t",
        metaKey: true,
        ctrlKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBe("Cmd+T");
    expect(
      normalizeKey({
        key: "ArrowRight",
        metaKey: false,
        ctrlKey: true,
        shiftKey: true,
        altKey: false,
      }),
    ).toBe("Ctrl+Shift+ArrowRight");
  });
});

describe("resolveBinding", () => {
  const keymap: Keymap = { "Cmd+T": "tab.new", "Cmd+W": "tab.close" };

  it("maps a bound combo to its command id", () => {
    expect(
      resolveBinding(keymap, {
        key: "t",
        metaKey: true,
        ctrlKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBe("tab.new");
  });

  it("returns null for an unbound combo", () => {
    expect(
      resolveBinding(keymap, {
        key: "q",
        metaKey: true,
        ctrlKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBeNull();
  });
});
