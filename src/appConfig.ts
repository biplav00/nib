//! App config shape (mirrors config::Config in Rust) and the built-in keymap.
import type { Keymap } from "./commands";

// A launch profile: a named shell (optionally with args + a starting cwd). Lives in
// settings.json under `profiles`; picked from the new-tab caret menu.
export type Profile = { name: string; shell: string; args?: string[]; cwd?: string | null };

export type Config = {
  version: number;
  font_family: string;
  font_size: number;
  shell: string | null;
  theme: string;
  // combo → commandId overrides, merged over the built-in KEYMAP (edit in settings.json).
  keybindings: Record<string, string>;
  profiles: Profile[];
  webgl: boolean;
};

export const DEFAULT_CONFIG: Config = {
  version: 1,
  font_family: 'ui-monospace, "SF Mono", Menlo, Consolas, monospace',
  font_size: 13,
  shell: null,
  theme: "dark",
  keybindings: {},
  profiles: [],
  webgl: true,
};

// Built-in keybindings. User overrides from settings.json (`keybindings`) merge over these.
export const DEFAULT_KEYMAP: Keymap = {
  "Cmd+T": "tab.new",
  "Cmd+W": "pane.close",
  "Cmd+Shift+W": "tab.close",
  "Cmd+D": "pane.split.right",
  "Cmd+Shift+D": "pane.split.down",
  "Cmd+]": "pane.next",
  "Cmd+[": "pane.prev",
  "Cmd+Alt+ArrowRight": "tab.next",
  "Cmd+Alt+ArrowLeft": "tab.prev",
  "Cmd+C": "terminal.copy",
  "Cmd+V": "terminal.paste",
  "Cmd+F": "view.search",
  "Cmd+K": "view.palette",
  "Cmd+B": "view.sidebar",
  "Cmd+E": "view.explorer",
  "Cmd+Shift+B": "pane.broadcast",
  "Cmd+,": "view.settings",
  "Cmd+S": "editor.save",
};

// Human labels + grouping for the Settings > Keybindings view (Terax-style reference list).
export const KEY_SECTIONS: { group: string; items: [string, string][] }[] = [
  { group: "Tabs", items: [["tab.new", "New tab"], ["tab.close", "Close tab"], ["tab.next", "Next tab"], ["tab.prev", "Previous tab"]] },
  { group: "Panes", items: [["pane.split.right", "Split right"], ["pane.split.down", "Split down"], ["pane.close", "Close pane"], ["pane.next", "Focus next pane"], ["pane.prev", "Focus previous pane"], ["pane.broadcast", "Broadcast input to panes"]] },
  { group: "View", items: [["view.explorer", "Toggle file explorer"], ["view.sidebar", "Toggle agents panel"], ["view.search", "Find"], ["view.palette", "Command palette"], ["view.settings", "Settings"]] },
  { group: "Editor", items: [["editor.save", "Save file"]] },
  { group: "Terminal", items: [["terminal.copy", "Copy"], ["terminal.paste", "Paste"]] },
];
export const KEY_SYMBOLS: Record<string, string> = {
  Cmd: "⌘", Shift: "⇧", Alt: "⌥", Ctrl: "⌃",
  ArrowRight: "→", ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓",
};
// Build the grouped, display-ready keybinding list from an effective keymap (combo→id).
export const buildKeybindings = (km: Keymap) => {
  const idToCombo: Record<string, string> = {};
  for (const [combo, id] of Object.entries(km)) idToCombo[id] = combo;
  const keysOf = (id: string): string[] => {
    const combo = idToCombo[id];
    return combo ? combo.split("+").map((tk) => KEY_SYMBOLS[tk] ?? tk) : [];
  };
  return KEY_SECTIONS.map((s) => ({
    group: s.group,
    items: s.items.map(([id, label]) => ({ id, label, keys: keysOf(id) })),
  }));
};
