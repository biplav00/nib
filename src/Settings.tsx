//! Settings dialog: a sidebar-based layout (nav on the left, section content on the right,
//! Zed/VS Code style). Holds a local editable copy of the user fields; "Save" builds the next
//! Config (preserving `version`) and hands it back via onSave. Escape and a backdrop click both
//! cancel. "Edit settings.json" opens the underlying file. The backend save is the caller's
//! concern (see applySettings in App.tsx).

import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { THEMES } from "./themes";

type Profile = { name: string; shell: string; args?: string[]; cwd?: string | null };

type Config = {
  version: number;
  font_family: string;
  font_size: number;
  shell: string | null;
  theme: string;
  webgl: boolean;
  // Managed via settings.json (Zed-style); preserved verbatim across a dialog Save.
  keybindings: Record<string, string>;
  profiles: Profile[];
};

const FONT_SIZE_MIN = 6;
const FONT_SIZE_MAX = 40;

const clampSize = (n: number): number => {
  if (Number.isNaN(n)) return FONT_SIZE_MIN;
  return Math.min(FONT_SIZE_MAX, Math.max(FONT_SIZE_MIN, Math.round(n)));
};

type KeyGroup = { group: string; items: { label: string; keys: string[] }[] };

// Nav sections. Add a section here (and a matching <Show> below) as settings grow.
const SECTIONS = [
  { id: "appearance", label: "Appearance" },
  { id: "terminal", label: "Terminal" },
  { id: "profiles", label: "Profiles" },
  { id: "keymap", label: "Keybindings" },
] as const;
type SectionId = (typeof SECTIONS)[number]["id"];

export default function Settings(props: {
  config: Config;
  onSave: (next: Config) => void;
  onClose: () => void;
  onOpenFile: () => void;
  keybindings: KeyGroup[];
  profiles: Profile[];
}) {
  const [fontFamily, setFontFamily] = createSignal(props.config.font_family);
  const [fontSize, setFontSize] = createSignal(props.config.font_size);
  const [shell, setShell] = createSignal(props.config.shell ?? "");
  const [theme, setTheme] = createSignal(props.config.theme);
  const [webgl, setWebgl] = createSignal(props.config.webgl);
  const [section, setSection] = createSignal<SectionId>("appearance");

  const save = () => {
    const trimmedShell = shell().trim();
    props.onSave({
      version: props.config.version,
      font_family: fontFamily(),
      font_size: clampSize(fontSize()),
      shell: trimmedShell === "" ? null : trimmedShell,
      theme: theme(),
      webgl: webgl(),
      // Preserve settings.json-managed fields the dialog doesn't edit.
      keybindings: props.config.keybindings,
      profiles: props.config.profiles,
    });
    props.onClose();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      props.onClose();
    }
  };

  onMount(() => window.addEventListener("keydown", onKeyDown));
  onCleanup(() => window.removeEventListener("keydown", onKeyDown));

  return (
    <div class="modal-backdrop" onMouseDown={() => props.onClose()}>
      <div class="modal settings-modal" onMouseDown={(e) => e.stopPropagation()}>
        <div class="settings-body">
          <nav class="settings-nav">
            <div class="settings-nav-title">Settings</div>
            <For each={SECTIONS}>
              {(s) => (
                <button
                  type="button"
                  class="settings-nav-item"
                  classList={{ active: section() === s.id }}
                  onClick={() => setSection(s.id)}
                >
                  {s.label}
                </button>
              )}
            </For>
          </nav>

          <div class="settings-content">
            <Show when={section() === "appearance"}>
              <div class="settings-section-title">Appearance</div>
              <label class="modal-row">
                <span class="modal-label">Theme</span>
                <select
                  class="modal-input"
                  value={theme()}
                  onChange={(e) => setTheme(e.currentTarget.value)}
                >
                  <For each={THEMES}>{(t) => <option value={t.id}>{t.label}</option>}</For>
                </select>
              </label>
              <label class="modal-row">
                <span class="modal-label">Font family</span>
                <input
                  class="modal-input"
                  type="text"
                  value={fontFamily()}
                  onInput={(e) => setFontFamily(e.currentTarget.value)}
                />
              </label>
              <label class="modal-row">
                <span class="modal-label">Font size</span>
                <input
                  class="modal-input"
                  type="number"
                  min={FONT_SIZE_MIN}
                  max={FONT_SIZE_MAX}
                  value={fontSize()}
                  onInput={(e) => setFontSize(e.currentTarget.valueAsNumber)}
                />
              </label>
            </Show>

            <Show when={section() === "terminal"}>
              <div class="settings-section-title">Terminal</div>
              <label class="modal-row">
                <span class="modal-label">Shell override</span>
                <input
                  class="modal-input"
                  type="text"
                  placeholder="auto-detect"
                  value={shell()}
                  onInput={(e) => setShell(e.currentTarget.value)}
                />
                <span class="modal-hint">Absolute path to a login shell, e.g. /bin/zsh. Leave blank to auto-detect.</span>
              </label>
              <label class="modal-row">
                <span class="modal-label">WebGL renderer</span>
                <input
                  class="modal-checkbox"
                  type="checkbox"
                  checked={webgl()}
                  onChange={(e) => setWebgl(e.currentTarget.checked)}
                />
                <span class="modal-hint">
                  Fast GPU rendering. Turn off if the terminal flickers or renders wrong — the DOM
                  renderer is slower on heavy output but works everywhere. Applies to panes opened
                  after saving.
                </span>
              </label>
            </Show>

            <Show when={section() === "profiles"}>
              <div class="settings-section-title">Profiles</div>
              <p class="modal-hint" style={{ "margin-bottom": "12px" }}>
                Named shells for the new-tab menu. Add or edit them in settings.json under
                <code> "profiles"</code> — e.g. <code>{`{ "name": "ssh box", "shell": "/usr/bin/ssh", "args": ["myhost"] }`}</code>.
              </p>
              <Show
                when={props.profiles.length > 0}
                fallback={<div class="settings-empty">No profiles defined.</div>}
              >
                <div class="profile-list">
                  <For each={props.profiles}>
                    {(p) => (
                      <div class="profile-card">
                        <span class="pc-name">{p.name}</span>
                        <span class="pc-cmd">
                          {p.shell}
                          {p.args && p.args.length ? " " + p.args.join(" ") : ""}
                        </span>
                        <Show when={p.cwd}>
                          <span class="pc-cwd">{p.cwd}</span>
                        </Show>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </Show>

            <Show when={section() === "keymap"}>
              <div class="settings-section-title">Keybindings</div>
              <p class="modal-hint" style={{ "margin-bottom": "12px" }}>
                Remap any command in settings.json under <code>"keybindings"</code> (combo → command),
                e.g. <code>{`{ "Cmd+P": "view.palette" }`}</code>. Overrides merge over the defaults below.
              </p>
              <For each={props.keybindings}>
                {(g) => (
                  <div class="key-group">
                    <div class="key-group-title">{g.group}</div>
                    <For each={g.items}>
                      {(k) => (
                        <div class="key-row">
                          <span class="key-label">{k.label}</span>
                          <span class="key-combo">
                            <For each={k.keys}>{(cap) => <kbd class="kcap">{cap}</kbd>}</For>
                          </span>
                        </div>
                      )}
                    </For>
                  </div>
                )}
              </For>
            </Show>
          </div>
        </div>

        <div class="modal-actions">
          <button type="button" class="modal-btn ghost" onClick={() => props.onOpenFile()}>
            Edit settings.json
          </button>
          <span class="modal-spring" />
          <button type="button" class="modal-btn" onClick={() => props.onClose()}>
            Cancel
          </button>
          <button type="button" class="modal-btn primary" onClick={save}>
            Save
          </button>
        </div>
      </div>
    </div>
  );
}
