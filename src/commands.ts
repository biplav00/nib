//! Command registry + keymap (the backbone for every user action).
//!
//! Every action is a named command; a keymap maps a canonical key-combo string to a
//! command id. Menus, a future command palette, and configurable keybindings all
//! dispatch through here. Pure and side-effect-free (handlers do the effects), so it's
//! unit-tested directly.

export type Command = {
  id: string;
  run: () => void;
};

export type CommandRegistry = {
  register: (cmd: Command) => void;
  has: (id: string) => boolean;
  /** Run a command by id; returns false if no such command is registered. */
  run: (id: string) => boolean;
  ids: () => string[];
};

export function createCommandRegistry(): CommandRegistry {
  const commands = new Map<string, Command>();
  return {
    register(cmd) {
      if (commands.has(cmd.id)) {
        throw new Error(`duplicate command id: ${cmd.id}`);
      }
      commands.set(cmd.id, cmd);
    },
    has: (id) => commands.has(id),
    run(id) {
      const cmd = commands.get(id);
      if (!cmd) return false;
      cmd.run();
      return true;
    },
    ids: () => [...commands.keys()],
  };
}

/** A keymap: canonical combo (e.g. "Cmd+T") -> command id (e.g. "tab.new"). */
export type Keymap = Record<string, string>;

export type KeyEventLike = {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
};

/** Canonical, order-stable string for a key event: modifiers then key. */
export function normalizeKey(e: KeyEventLike): string {
  const parts: string[] = [];
  if (e.metaKey) parts.push("Cmd");
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  parts.push(e.key.length === 1 ? e.key.toUpperCase() : e.key);
  return parts.join("+");
}

/** Resolve a key event to a command id via the keymap, or null if unbound. */
export function resolveBinding(keymap: Keymap, e: KeyEventLike): string | null {
  return keymap[normalizeKey(e)] ?? null;
}
