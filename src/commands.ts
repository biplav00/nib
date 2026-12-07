export type Command = {
  id: string;
  run: () => void;
};

export type CommandRegistry = {
  register: (cmd: Command) => void;
  has: (id: string) => boolean;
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

export type Keymap = Record<string, string>;

export type KeyEventLike = {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
};

export function normalizeKey(e: KeyEventLike): string {
  const parts: string[] = [];
  if (e.metaKey) parts.push("Cmd");
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  parts.push(e.key.length === 1 ? e.key.toUpperCase() : e.key);
  return parts.join("+");
}

export function resolveBinding(keymap: Keymap, e: KeyEventLike): string | null {
  return keymap[normalizeKey(e)] ?? null;
}
