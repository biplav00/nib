import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
} from "solid-js";
import { createStore, unwrap } from "solid-js/store";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { openPath } from "@tauri-apps/plugin-opener";
import { homeDir } from "@tauri-apps/api/path";
import {
  createCommandRegistry,
  resolveBinding,
  type Keymap,
} from "./commands";
import { activeAfterClose, stepIndex } from "./tabs";
import {
  closeLeaf,
  layoutTree,
  leaf,
  leafIds,
  nextLeaf,
  setRatio,
  splitLeaf,
  type Dir,
  type DividerInfo,
  type Node,
  type Rect,
} from "./panes";
import { openTerminal, type OpenOptions, type TerminalSession } from "./terminal";
import { openEditor, type EditorSession } from "./editor";
import { renderMarkdown } from "./markdown";
import Settings from "./Settings";
import CommandPalette, { type PaletteCommand } from "./CommandPalette";
import FileTree from "./FileTree";
import { applyChrome, themeById } from "./themes";
import "./App.css";

type Tab = { id: number; title: string; root: Node; activeLeaf: number };
// A pane leaf is either a terminal or a file editor. Terminal is the default (absent = term).
type LeafKind = { type: "term" } | { type: "editor"; path: string } | { type: "pdf"; path: string };

// Git state (backend git::GitStatus). `x`/`y` are porcelain index/worktree status codes.
type GitFile = { path: string; rel: string; x: string; y: string };
type GitStatus = {
  branch: string | null;
  detached: boolean;
  ahead: number;
  behind: number;
  root: string | null;
  files: GitFile[];
};
type GitMark = "modified" | "added" | "untracked" | "deleted" | "dir";

// A launch profile: a named shell (optionally with args + a starting cwd). Lives in
// settings.json under `profiles`; picked from the new-tab caret menu.
type Profile = { name: string; shell: string; args?: string[]; cwd?: string | null };

type Config = {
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

// Persisted per-tab layout: the whole pane split-tree + per-leaf cwd, so splits survive
// a restart (editor leaves restore as terminals — open files are transient).
type PersistLeaf = { id: number; cwd: string | null };
type PersistTab = { title: string; root: Node; active: number; leaves: PersistLeaf[] };
type PersistState = { version: number; tabs: PersistTab[] };

// One recognized agent CLI running in a session (emitted by the Rust monitor).
// `done` = the agent process just exited (lingers briefly, then the row drops).
type AgentStatus = "working" | "idle" | "blocked" | "done";
type AgentInfo = {
  session_id: number;
  name: string;
  status: AgentStatus;
  cwd: string | null;
  last_line: string;
  status_since_ms: number;
};

const DEFAULT_CONFIG: Config = {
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
const DEFAULT_KEYMAP: Keymap = {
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
const KEY_SECTIONS: { group: string; items: [string, string][] }[] = [
  { group: "Tabs", items: [["tab.new", "New tab"], ["tab.close", "Close tab"], ["tab.next", "Next tab"], ["tab.prev", "Previous tab"]] },
  { group: "Panes", items: [["pane.split.right", "Split right"], ["pane.split.down", "Split down"], ["pane.close", "Close pane"], ["pane.next", "Focus next pane"], ["pane.prev", "Focus previous pane"], ["pane.broadcast", "Broadcast input to panes"]] },
  { group: "View", items: [["view.explorer", "Toggle file explorer"], ["view.sidebar", "Toggle agents panel"], ["view.search", "Find"], ["view.palette", "Command palette"], ["view.settings", "Settings"]] },
  { group: "Editor", items: [["editor.save", "Save file"]] },
  { group: "Terminal", items: [["terminal.copy", "Copy"], ["terminal.paste", "Paste"]] },
];
const KEY_SYMBOLS: Record<string, string> = {
  Cmd: "⌘", Shift: "⇧", Alt: "⌥", Ctrl: "⌃",
  ArrowRight: "→", ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓",
};
// Build the grouped, display-ready keybinding list from an effective keymap (combo→id).
const buildKeybindings = (km: Keymap) => {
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

const FULL: Rect = { x: 0, y: 0, w: 100, h: 100 };

// A detached plain-object copy of a pane tree. The pure tree ops (splitLeaf/closeLeaf/
// setRatio) reuse node references for unchanged subtrees; if any reused node is still the
// object Solid's store is backed by, setState merges the new tree INTO it in place and can
// build a self-cycle (root.a === root). Cloning severs all identity with the live store.
const snapshot = (root: Node): Node => structuredClone(unwrap(root));

// Largest node id in a tree (leaf or branch), so restore can bump the id counter past it.
const maxNodeId = (n: Node): number =>
  n.kind === "leaf" ? n.id : Math.max(n.id, maxNodeId(n.a), maxNodeId(n.b));

function App() {
  const [state, setState] = createStore<{ tabs: Tab[]; activeId: number }>({
    tabs: [],
    activeId: -1,
  });
  // Live terminal sessions and per-leaf metadata, keyed by leaf id.
  const sessions = new Map<number, TerminalSession>();
  const editors = new Map<number, EditorSession>(); // editor leaves, keyed by leaf id
  const leafKind = new Map<number, LeafKind>(); // absent ⇒ terminal
  const leafCwd = new Map<number, string | undefined>(); // initial cwd for opening
  const leafShell = new Map<number, string | undefined>(); // per-leaf shell override (profiles)
  const leafArgs = new Map<number, string[] | undefined>(); // per-leaf shell args (profiles)
  const leafTitle = new Map<number, string>();
  // Manual tab-name overrides (double-click a tab to rename). Absent ⇒ derive from cwd/file.
  const [renamed, setRenamed] = createSignal<Record<number, string>>({});
  const [renaming, setRenaming] = createSignal<{ tabId: number; value: string } | null>(null);
  const [dragTab, setDragTab] = createSignal<number | null>(null);
  let cfg: Config = DEFAULT_CONFIG;
  let nextTabId = 1;
  let nextPaneId = 1;
  let panesEl: HTMLDivElement | undefined;

  const activeTab = () => state.tabs.find((t) => t.id === state.activeId);
  const activeSession = () => {
    const t = activeTab();
    return t ? sessions.get(t.activeLeaf) : undefined;
  };
  const tabPred = (tabId: number) => (t: Tab) => t.id === tabId;

  // --- Agents panel ---
  const [agents, setAgents] = createSignal<AgentInfo[]>([]);
  const [sidebarOpen, setSidebarOpen] = createSignal(false);
  const [settingsOpen, setSettingsOpen] = createSignal(false);
  const [paletteOpen, setPaletteOpen] = createSignal(false);
  const [profileMenu, setProfileMenu] = createSignal(false);
  const [now, setNow] = createSignal(Date.now()); // ticks for clock + elapsed
  // Effective keymap = built-in defaults + user overrides from settings.json (reactive so
  // the Settings list and the global handler both track live edits).
  const [keymap, setKeymap] = createSignal<Keymap>(DEFAULT_KEYMAP);
  // Broadcast mode: keystrokes in one pane are mirrored to every other pane in the active tab.
  const [broadcast, setBroadcast] = createSignal(false);
  const [profiles, setProfiles] = createSignal<Profile[]>([]);

  // --- Live cwd per tab (tab folder name + status-bar path, Terax-style) ---
  const [cwds, setCwds] = createSignal<Record<number, string>>({});
  let homePath = "";
  const tildePath = (p?: string): string => {
    if (!p) return "";
    const t = p.replace(/\/+$/, "") || "/";
    return homePath && (t === homePath || t.startsWith(homePath + "/"))
      ? "~" + t.slice(homePath.length)
      : t;
  };
  const folderName = (p?: string): string | undefined => {
    if (!p) return undefined;
    const t = p.replace(/\/+$/, "");
    if (t === homePath) return "~";
    const b = t.split("/").pop();
    return b && b.length > 0 ? b : "/";
  };
  // Poll each tab's active-pane cwd (backend resolves it from the fg pid, so it's live).
  const pollCwds = async () => {
    const entries = await Promise.all(
      state.tabs.map(async (t) => {
        // Prefer the active pane's terminal; fall back to any terminal in the tab (the
        // active pane may be an editor, which has no cwd of its own).
        const s =
          sessions.get(t.activeLeaf) ??
          leafIds(t.root)
            .map((id) => sessions.get(id))
            .find((x): x is TerminalSession => !!x);
        if (!s) return [t.id, undefined] as const;
        try {
          return [t.id, (await invoke<string | null>("session_cwd", { id: s.sessionId })) ?? undefined] as const;
        } catch {
          return [t.id, undefined] as const;
        }
      }),
    );
    const rec: Record<number, string> = {};
    for (const [id, cwd] of entries) if (cwd) rec[id] = cwd;
    // Only push a new object when something actually changed — otherwise every consumer of
    // cwds() (tab labels, pinnedRoot effect) re-runs each tick for nothing.
    setCwds((prev) => {
      const keys = Object.keys(rec);
      const same =
        keys.length === Object.keys(prev).length && keys.every((k) => prev[+k] === rec[+k]);
      return same ? prev : rec;
    });
  };
  const baseName = (p: string): string => p.replace(/\/+$/, "").split("/").pop() || p;
  // A tab shows its manual name (if renamed), else its active pane's file name when that pane
  // is an editor, else the cwd folder.
  const tabLabel = (tab: Tab): string => {
    const manual = renamed()[tab.id];
    if (manual) return manual;
    const k = leafKind.get(tab.activeLeaf);
    if (k?.type === "editor" || k?.type === "pdf") return baseName(k.path);
    return folderName(cwds()[tab.id]) ?? tab.title;
  };
  const commitRename = () => {
    const r = renaming();
    if (!r) return;
    const v = r.value.trim();
    setRenamed((prev) => {
      const next = { ...prev };
      if (v) next[r.tabId] = v;
      else delete next[r.tabId];
      return next;
    });
    setRenaming(null);
  };
  // Reorder tabs by drag-and-drop: move the dragged tab to the drop target's position.
  const reorderTabs = (fromId: number, toId: number) => {
    if (fromId === toId) return;
    setState("tabs", (tabs) => {
      const arr = [...tabs];
      const from = arr.findIndex((t) => t.id === fromId);
      const to = arr.findIndex((t) => t.id === toId);
      if (from < 0 || to < 0) return tabs;
      const [moved] = arr.splice(from, 1);
      arr.splice(to, 0, moved);
      return arr;
    });
    schedulePersist();
  };

  // Git state of the active tab's cwd: branch, ahead/behind, and changed files (status bar,
  // explorer decorations, changes panel). Polled with the cwds; the branch/ahead-behind only
  // move on cd/checkout, but file status changes on every edit, so beyond the cwd-change gate
  // we force a refresh every ~5s (and refreshGit() runs immediately after a save).
  const [git, setGit] = createSignal<GitStatus | null>(null);
  let lastGitCwd: string | undefined;
  let gitTick = 0;
  const pollGit = async () => {
    const cwd = cwds()[state.activeId];
    if (cwd === lastGitCwd && gitTick++ % 4 !== 0) return;
    lastGitCwd = cwd;
    if (!cwd) return setGit(null);
    try {
      setGit(await invoke<GitStatus>("git_status", { path: cwd }));
    } catch {
      setGit(null);
    }
  };
  const refreshGit = () => {
    lastGitCwd = undefined; // bypass the cwd gate
    void pollGit();
  };

  // Git decoration for one explorer row: a file's own status, or "dir" for a folder that
  // contains changes. Exact absolute-path match (ponytail: misses under symlinked repo roots).
  const gitMark = (path: string, isDir: boolean): GitMark | undefined => {
    const g = git();
    if (!g || !g.files.length) return undefined;
    const clean = path.replace(/\/+$/, "");
    if (isDir) {
      const prefix = clean + "/";
      return g.files.some((f) => f.path.startsWith(prefix)) ? "dir" : undefined;
    }
    const f = g.files.find((x) => x.path === clean);
    if (!f) return undefined;
    const c = f.x === " " ? f.y : f.x;
    if (c === "?" || f.y === "?") return "untracked";
    if (c === "A") return "added";
    if (c === "D" || f.y === "D") return "deleted";
    return "modified"; // M, R, C, U, …
  };

  // --- Editor dirty state (unsaved-changes dot + close guard) ---
  const [dirtyLeaves, setDirtyLeaves] = createSignal<ReadonlySet<number>>(new Set());
  const [confirmClose, setConfirmClose] = createSignal<
    { name: string; leafIds: number[]; proceed: () => void } | null
  >(null);
  // Prompt before anything that would discard unsaved editor edits in `leafIds`. If none of
  // them are dirty, run `proceed` immediately; otherwise show the Save/Discard/Cancel modal.
  const confirmDirty = (name: string, leafIds: number[], proceed: () => void) => {
    const dirty = leafIds.filter((id) => dirtyLeaves().has(id));
    if (dirty.length === 0) return proceed();
    setConfirmClose({ name, leafIds: dirty, proceed });
  };
  const markDirty = (leafId: number, d: boolean) =>
    setDirtyLeaves((prev) => {
      if (d === prev.has(leafId)) return prev;
      const next = new Set(prev);
      if (d) next.add(leafId);
      else next.delete(leafId);
      return next;
    });
  const tabHasDirty = (tab: Tab): boolean =>
    leafIds(tab.root).some((id) => dirtyLeaves().has(id));

  // App-quit guard: Cmd+Q (routed through the Rust menu's "quit-requested" event) and the
  // red traffic light (onCloseRequested) both land here. Any unsaved editor in ANY tab goes
  // through the same Save/Discard/Cancel modal as pane/tab close; proceeding destroys the
  // window directly — destroy() skips re-firing close-requested, so no loop.
  // ponytail: Dock-icon Quit / logout exit via ExitRequested and are NOT guarded — covering
  // them needs async confirm plumbing through RunEvent; Cmd+Q + red light are the
  // muscle-memory paths.
  const requestAppClose = () => {
    const dirty = state.tabs
      .flatMap((t) => leafIds(t.root))
      .filter((id) => dirtyLeaves().has(id));
    const name = dirty.length === 1 ? dirtyName(dirty[0]) : `${dirty.length} files`;
    confirmDirty(name, dirty, () => void getCurrentWindow().destroy());
  };

  // --- File explorer ---
  const [explorerOpen, setExplorerOpen] = createSignal(false);
  // The left container is tabbed: the file tree ("files") and git changes ("git").
  const [sideTab, setSideTab] = createSignal<"files" | "git">("files");
  // Root the tree at the active tab's live cwd (from the cwds poll); home until known.
  // Editor/pdf tabs have no cwd — keep the last real directory instead of snapping to "~",
  // so opening a file leaves the tree where it was.
  const [pinnedRoot, setPinnedRoot] = createSignal("~");
  createEffect(() => {
    const c = cwds()[state.activeId];
    if (c) setPinnedRoot(c);
  });
  const rootDir = pinnedRoot;
  // "Needs you": blocked (waiting on a y/n) or idle (finished its turn, your move).
  const needsYou = (a: AgentInfo) => a.status === "blocked" || a.status === "idle";
  const needsYouCount = () => agents().filter(needsYou).length;
  // Sort needs-you-first (blocked, idle), then working, then just-exited (done) last.
  const STATUS_RANK: Record<AgentStatus, number> = { blocked: 0, idle: 1, working: 2, done: 3 };
  const sortedAgents = () =>
    [...agents()].sort(
      (a, b) => STATUS_RANK[a.status] - STATUS_RANK[b.status] || a.session_id - b.session_id,
    );
  const agentCounts = () => {
    const c = { blocked: 0, idle: 0, working: 0, done: 0 };
    for (const a of agents()) c[a.status]++;
    return c;
  };
  const elapsed = (sinceMs: number) => {
    const s = Math.max(0, Math.floor((now() - sinceMs) / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  };
  const clock = () => {
    const d = new Date(now());
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  };
  // Most-urgent agent status among agents living in a tab (for its tab-bar dot).
  const tabAgentStatus = (tabId: number): AgentStatus | undefined => {
    let best: AgentStatus | undefined;
    for (const a of agents()) {
      if (locate(a.session_id)?.tabId !== tabId) continue;
      if (best === undefined || STATUS_RANK[a.status] < STATUS_RANK[best]) best = a.status;
    }
    return best;
  };
  // Which tab/leaf a backend session currently lives in (for click-to-jump).
  const locate = (sessionId: number): { tabId: number; leafId: number } | undefined => {
    for (const [leafId, s] of sessions) {
      if (s.sessionId !== sessionId) continue;
      const t = state.tabs.find((tab) => leafIds(tab.root).includes(leafId));
      if (t) return { tabId: t.id, leafId };
    }
    return undefined;
  };
  const jumpToAgent = (sessionId: number) => {
    const loc = locate(sessionId);
    if (!loc) return;
    setState("activeId", loc.tabId);
    focusLeaf(loc.tabId, loc.leafId);
  };

  // --- Search ---
  const [search, setSearch] = createSignal({ open: false, query: "" });
  let searchInput: HTMLInputElement | undefined;
  const closeSearch = () => {
    activeSession()?.clearSearch();
    setSearch({ open: false, query: "" });
    activeSession()?.focus();
  };
  const runSearch = (query: string, back = false) => {
    const s = activeSession();
    if (!s) return;
    if (back) s.findPrevious(query);
    else s.findNext(query);
  };

  // --- Focus ---
  const focusLeaf = (tabId: number, leafId: number) => {
    setState("tabs", tabPred(tabId), "activeLeaf", leafId);
    const title = leafTitle.get(leafId);
    if (title) setState("tabs", tabPred(tabId), "title", title);
    queueMicrotask(() => {
      const s = sessions.get(leafId);
      if (s) {
        s.fitAndSync();
        s.focus();
        return;
      }
      editors.get(leafId)?.focus();
    });
  };

  const activate = (tabId: number) => {
    setState("activeId", tabId);
    const t = state.tabs.find((x) => x.id === tabId);
    if (t) focusLeaf(tabId, t.activeLeaf);
  };

  // --- Tabs ---
  const openTab = (title: string, cwd?: string) => {
    const leafId = nextPaneId++;
    leafCwd.set(leafId, cwd);
    const id = nextTabId++;
    setState("tabs", (tabs) => [...tabs, { id, title, root: leaf(leafId), activeLeaf: leafId }]);
    setState("activeId", id);
    schedulePersist();
  };
  const newTab = () => openTab("Shell");

  const doCloseTab = (id: number) => {
    const ids = state.tabs.map((t) => t.id);
    const nextActive = activeAfterClose(ids, id, state.activeId);
    setRenamed((prev) => {
      if (!(id in prev)) return prev;
      const n = { ...prev };
      delete n[id];
      return n;
    });
    setState("tabs", (tabs) => tabs.filter((t) => t.id !== id));
    if (state.tabs.length === 0) newTab();
    else if (nextActive !== state.activeId) activate(nextActive);
    schedulePersist();
  };
  // Guarded entry point (tab × button, Cmd+Shift+W): a tab can hold several editor panes,
  // so confirm if ANY leaf in its subtree has unsaved edits before closing them all.
  const closeTab = (id: number) => {
    const t = state.tabs.find((x) => x.id === id);
    confirmDirty(t ? tabLabel(t) : "tab", t ? leafIds(t.root) : [], () => doCloseTab(id));
  };

  const stepTab = (dir: 1 | -1) => {
    const idx = state.tabs.findIndex((t) => t.id === state.activeId);
    const next = stepIndex(state.tabs.length, idx, dir);
    if (next >= 0) activate(state.tabs[next].id);
  };

  // --- Panes ---
  const doSplit = async (dir: Dir) => {
    const t = activeTab();
    if (!t) return;
    // Inherit the active pane's cwd so the split opens "here".
    let cwd: string | undefined;
    const s = sessions.get(t.activeLeaf);
    if (s) {
      try {
        cwd = (await invoke<string | null>("session_cwd", { id: s.sessionId })) ?? undefined;
      } catch {
        /* fall back to home */
      }
    }
    const branchId = nextPaneId++;
    const leafId = nextPaneId++;
    leafCwd.set(leafId, cwd);
    const next = splitLeaf(snapshot(t.root), t.activeLeaf, dir, branchId, leafId);
    setState("tabs", tabPred(t.id), "root", next);
    focusLeaf(t.id, leafId);
    schedulePersist();
  };

  // Load `path` into an existing editor leaf, refreshing its header name and markdown-preview
  // chrome (so preview state doesn't leak across a file swap). Caller must dirty-guard first.
  const dirtyName = (leafId: number): string => {
    const k = leafKind.get(leafId);
    return k?.type === "editor" ? baseName(k.path) : "file";
  };
  const swapEditorFile = (tabId: number, leafId: number, path: string) => {
    leafKind.set(leafId, { type: "editor", path });
    void editors.get(leafId)?.setFile(path);
    editorSetName.get(leafId)?.(relName(tabId, path));
    editorRefreshMd.get(leafId)?.(path);
    focusLeaf(tabId, leafId);
  };

  // Open a file in an editor pane: reuse the tab's existing editor pane if there is one,
  // otherwise split the focused pane to the right and make the new leaf an editor.
  const openFile = (path: string) => {
    const t = activeTab();
    if (!t) return;
    const existing = leafIds(t.root).find((id) => leafKind.get(id)?.type === "editor");
    if (existing !== undefined) {
      confirmDirty(dirtyName(existing), [existing], () => swapEditorFile(t.id, existing, path));
      return;
    }
    const branchId = nextPaneId++;
    const leafId = nextPaneId++;
    leafKind.set(leafId, { type: "editor", path });
    const next = splitLeaf(snapshot(t.root), t.activeLeaf, "row", branchId, leafId);
    setState("tabs", tabPred(t.id), "root", next);
    focusLeaf(t.id, leafId);
  };

  // Open a file from the explorer as its own tab. Text files reuse an existing editor tab
  // (so repeated clicks don't spawn a tab each time); PDFs always get a fresh viewer tab
  // (the webview renders them natively — no CodeMirror involved).
  const openFileTab = (path: string) => {
    const kind: LeafKind = /\.pdf$/i.test(path) ? { type: "pdf", path } : { type: "editor", path };
    if (kind.type === "editor") {
      const reuse = state.tabs.find((t) => leafKind.get(t.activeLeaf)?.type === "editor");
      if (reuse) {
        confirmDirty(dirtyName(reuse.activeLeaf), [reuse.activeLeaf], () => {
          setState("activeId", reuse.id);
          swapEditorFile(reuse.id, reuse.activeLeaf, path);
        });
        return;
      }
    }
    const leafId = nextPaneId++;
    leafKind.set(leafId, kind);
    const id = nextTabId++;
    setState("tabs", (tabs) => [...tabs, { id, title: baseName(path), root: leaf(leafId), activeLeaf: leafId }]);
    setState("activeId", id);
    schedulePersist();
  };

  // Remove a leaf from a tab's tree (last pane → close the tab). Session/editor disposal
  // happens when the PaneLeaf unmounts.
  const doClosePane = (tabId: number, leafId: number) => {
    const t = state.tabs.find((x) => x.id === tabId);
    if (!t) return;
    const newRoot = closeLeaf(snapshot(t.root), leafId);
    if (newRoot === null) {
      // Last pane already dirty-guarded by closePane — raw close, no second prompt.
      doCloseTab(tabId);
      return;
    }
    setState("tabs", tabPred(tabId), "root", newRoot);
    focusLeaf(tabId, leafIds(newRoot)[0]);
    schedulePersist();
  };

  const closePane = () => {
    const t = activeTab();
    if (!t) return;
    const k = leafKind.get(t.activeLeaf);
    const name = k?.type === "editor" ? baseName(k.path) : "file";
    confirmDirty(name, [t.activeLeaf], () => doClosePane(t.id, t.activeLeaf));
  };

  const stepPane = (dir: 1 | -1) => {
    const t = activeTab();
    if (!t) return;
    focusLeaf(t.id, nextLeaf(t.root, t.activeLeaf, dir));
  };

  const onRatio = (tabId: number, branchId: number, ratio: number) => {
    setState("tabs", tabPred(tabId), "root", (r) => setRatio(snapshot(r), branchId, ratio));
  };

  // --- Commands ---
  const registry = createCommandRegistry();
  registry.register({ id: "tab.new", run: newTab });
  registry.register({ id: "tab.close", run: () => closeTab(state.activeId) });
  registry.register({ id: "tab.next", run: () => stepTab(1) });
  registry.register({ id: "tab.prev", run: () => stepTab(-1) });
  registry.register({ id: "pane.split.right", run: () => void doSplit("row") });
  registry.register({ id: "pane.split.down", run: () => void doSplit("col") });
  registry.register({ id: "pane.close", run: closePane });
  registry.register({ id: "pane.next", run: () => stepPane(1) });
  registry.register({ id: "pane.prev", run: () => stepPane(-1) });
  registry.register({
    id: "editor.save",
    run: () => {
      const t = activeTab();
      if (t) void editors.get(t.activeLeaf)?.save();
    },
  });
  registry.register({
    id: "terminal.copy",
    run: () => {
      const sel = activeSession()?.getSelection();
      if (sel) void writeText(sel);
    },
  });
  registry.register({
    id: "terminal.paste",
    run: () => {
      void readText().then((text) => {
        if (text) activeSession()?.paste(text);
      });
    },
  });
  registry.register({
    id: "view.search",
    run: () => {
      setSearch({ open: true, query: "" });
      queueMicrotask(() => searchInput?.focus());
    },
  });
  registry.register({ id: "view.sidebar", run: () => setSidebarOpen((v) => !v) });
  registry.register({ id: "view.explorer", run: () => setExplorerOpen((v) => !v) });
  registry.register({ id: "view.settings", run: () => setSettingsOpen(true) });
  registry.register({ id: "view.palette", run: () => setPaletteOpen((v) => !v) });
  registry.register({ id: "pane.broadcast", run: () => setBroadcast((v) => !v) });

  // Command palette (Cmd+K): every labelled command + its current key, run via the registry.
  const paletteCommands = (): PaletteCommand[] => {
    const km = keymap();
    const idToCombo: Record<string, string> = {};
    for (const [combo, id] of Object.entries(km)) idToCombo[id] = combo;
    return KEY_SECTIONS.flatMap((s) =>
      s.items.map(([id, label]) => ({
        id,
        label,
        group: s.group,
        keys: idToCombo[id] ? idToCombo[id].split("+").map((tk) => KEY_SYMBOLS[tk] ?? tk) : undefined,
      })),
    );
  };

  // Open a path token clicked in the terminal. Relative tokens resolve against the pane's
  // live cwd; absolute/~ paths open as-is. (Directories will just fail to open — files only.)
  const openPathToken = async (token: string, leafId: number) => {
    let path = token;
    if (!path.startsWith("/") && !path.startsWith("~")) {
      let base = leafCwd.get(leafId);
      const s = sessions.get(leafId);
      if (s) {
        try {
          base = (await invoke<string | null>("session_cwd", { id: s.sessionId })) ?? base;
        } catch {
          /* keep last-known */
        }
      }
      if (base) path = base.replace(/\/+$/, "") + "/" + path;
    }
    openFile(path);
  };

  // Open a new tab from a launch profile (named shell + optional args + starting cwd).
  const openProfile = (p: Profile) => {
    const leafId = nextPaneId++;
    leafCwd.set(leafId, p.cwd ?? undefined);
    leafShell.set(leafId, p.shell);
    leafArgs.set(leafId, p.args && p.args.length ? p.args : undefined);
    const id = nextTabId++;
    setState("tabs", (tabs) => [...tabs, { id, title: p.name, root: leaf(leafId), activeLeaf: leafId }]);
    setState("activeId", id);
    setProfileMenu(false);
    schedulePersist();
  };

  // xterm consults this before sending a key to the PTY: return true to swallow it (it's an
  // app binding). The command itself is run by the global capture listener below — NOT here —
  // so a chord never double-fires. This only stops app chords from leaking into the shell.
  const onKey = (e: KeyboardEvent): boolean => resolveBinding(keymap(), e) !== null;

  // Authoritative keybinding handler. A capture-phase window listener sees every keydown
  // before xterm's textarea or CodeMirror can, so app shortcuts fire the same in a terminal,
  // an editor pane, or the explorer — fixing the old "shortcuts dead while editing" gap.
  // Commands that are terminal-oriented; inside a CodeMirror editor we let CM handle these
  // chords natively (copy/paste/find operate on the editor, not the — possibly absent — term).
  const CM_NATIVE = new Set(["terminal.copy", "terminal.paste", "view.search"]);
  const handleGlobalKey = (e: KeyboardEvent) => {
    const t = e.target as HTMLElement | null;
    // Real text fields (settings, search, command palette, tab rename) own their own keys —
    // otherwise Cmd+V pastes into the shell and Cmd+W closes the pane mid-rename.
    if (t?.closest(".modal-backdrop, .searchbar, .cmd-palette, .tab-rename")) return;
    const id = resolveBinding(keymap(), e);
    if (!id) return;
    if (CM_NATIVE.has(id) && t?.closest(".cm-editor")) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    registry.run(id);
  };

  // --- Persistence (full split-tree + per-leaf cwd, so layout survives a restart) ---
  let lastPersisted = "";
  const persist = async () => {
    const tabs: PersistTab[] = await Promise.all(
      state.tabs.map(async (t) => {
        const leaves: PersistLeaf[] = await Promise.all(
          leafIds(t.root).map(async (id) => {
            const s = sessions.get(id);
            let cwd: string | null = leafCwd.get(id) ?? null;
            if (s) {
              try {
                cwd = await invoke<string | null>("session_cwd", { id: s.sessionId });
              } catch {
                /* keep last-known */
              }
            }
            return { id, cwd };
          }),
        );
        return { title: t.title, root: snapshot(t.root), active: t.activeLeaf, leaves };
      }),
    );
    const payload = JSON.stringify({ version: 2, tabs } satisfies PersistState);
    if (payload === lastPersisted) return;
    lastPersisted = payload;
    try {
      await invoke("save_state", { state: JSON.parse(payload) });
    } catch {
      /* best-effort */
    }
  };

  // Rebuild a tab from persisted layout. Editor leaves restore as terminals (open files are
  // transient); ids are reused from the saved tree and the counter bumped past them.
  const restoreTab = (t: PersistTab) => {
    const anyT = t as PersistTab & { cwd?: string | null };
    if (!t.root) {
      // Legacy (v1) record: a single terminal with a cwd.
      openTab(t.title, anyT.cwd ?? undefined);
      return;
    }
    for (const l of t.leaves ?? []) leafCwd.set(l.id, l.cwd ?? undefined);
    nextPaneId = Math.max(nextPaneId, maxNodeId(t.root) + 1);
    const ids = leafIds(t.root);
    const active = ids.includes(t.active) ? t.active : ids[0];
    const id = nextTabId++;
    setState("tabs", (tabs) => [...tabs, { id, title: t.title, root: t.root, activeLeaf: active }]);
    setState("activeId", id);
  };
  let persistTimer: number | undefined;
  const schedulePersist = () => {
    window.clearTimeout(persistTimer);
    persistTimer = window.setTimeout(() => void persist(), 400);
  };

  onMount(async () => {
    try {
      cfg = await invoke<Config>("load_config");
    } catch {
      cfg = DEFAULT_CONFIG;
    }
    setKeymap({ ...DEFAULT_KEYMAP, ...(cfg.keybindings ?? {}) });
    setProfiles(cfg.profiles ?? []);
    applyChrome(themeById(cfg.theme).chrome);

    // Global app-shortcut handler (capture phase, before xterm/CodeMirror) — see onKey above.
    window.addEventListener("keydown", handleGlobalKey, true);
    onCleanup(() => window.removeEventListener("keydown", handleGlobalKey, true));

    let restored = false;
    try {
      // load_state now returns arbitrary JSON (null when absent/corrupt).
      const saved = await invoke<PersistState | null>("load_state");
      if (saved && saved.tabs && saved.tabs.length > 0) {
        for (const t of saved.tabs) restoreTab(t);
        restored = true;
      }
    } catch {
      /* fresh tab */
    }
    if (!restored) newTab();

    const interval = window.setInterval(() => void persist(), 5000);
    onCleanup(() => window.clearInterval(interval));

    const unlisten = await listen<AgentInfo[]>("agents-changed", (e) => setAgents(e.payload));
    onCleanup(unlisten);

    // Red light / window close: always take over (preventDefault), then requestAppClose
    // destroys immediately when nothing is dirty, or shows the confirm modal first.
    const unlistenClose = await getCurrentWindow().onCloseRequested((e) => {
      e.preventDefault();
      requestAppClose();
    });
    onCleanup(unlistenClose);

    // Cmd+Q: the Rust menu emits this instead of quitting (see lib.rs) so it gets the
    // same dirty-check as the red light.
    const unlistenQuit = await listen("quit-requested", requestAppClose);
    onCleanup(unlistenQuit);

    // Hot-reload when settings.json changes on disk (external edit or our own save).
    const unlistenCfg = await listen<Config>("config-changed", (e) => applyLive(e.payload));
    onCleanup(unlistenCfg);

    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    onCleanup(() => window.clearInterval(tick));

    try {
      homePath = (await homeDir()).replace(/\/+$/, "");
    } catch {
      /* leave blank; paths just won't collapse to ~ */
    }
    const pollAll = async () => {
      await pollCwds();
      await pollGit();
    };
    void pollAll();
    const cwdTick = window.setInterval(() => void pollAll(), 1200);
    onCleanup(() => window.clearInterval(cwdTick));
  });

  onCleanup(() => window.clearTimeout(persistTimer));

  const paneOptions = (leafId: number): OpenOptions => ({
    fontFamily: cfg.font_family,
    fontSize: cfg.font_size,
    cwd: leafCwd.get(leafId),
    shell: leafShell.get(leafId) ?? cfg.shell ?? undefined,
    args: leafArgs.get(leafId),
    theme: themeById(cfg.theme).xterm,
    webgl: cfg.webgl,
    onKey,
    onOpenPath: (p) => void openPathToken(p, leafId),
    // Broadcast mode: mirror this pane's keystrokes to every sibling pane in its tab.
    onInput: (data) => {
      if (!broadcast()) return;
      const t = state.tabs.find((x) => leafIds(x.root).includes(leafId));
      if (!t) return;
      for (const id of leafIds(t.root)) {
        if (id !== leafId) sessions.get(id)?.sendInput(data);
      }
    },
  });

  // Push the visible bits (font + theme) into every live session and the app chrome.
  // No save — used both by applySettings and by the settings.json file watcher.
  const applyLive = (next: Config) => {
    cfg = next;
    setKeymap({ ...DEFAULT_KEYMAP, ...(next.keybindings ?? {}) });
    setProfiles(next.profiles ?? []);
    const theme = themeById(next.theme);
    applyChrome(theme.chrome);
    for (const s of sessions.values()) {
      s.setFont(next.font_family, next.font_size);
      s.setTheme(theme.xterm);
    }
    for (const e of editors.values()) {
      e.setFont(next.font_family, next.font_size);
      e.setTheme(theme.xterm);
    }
  };

  // From the Settings dialog: persist to settings.json, then apply live. (An external
  // edit to the file instead arrives via the `config-changed` listener below.)
  const applySettings = async (next: Config) => {
    try {
      await invoke("save_config", { config: next });
    } catch {
      /* best-effort; the live change still applies */
    }
    applyLive(next);
  };

  // Open settings.json in the OS default editor — Zed's "Open settings.json".
  const openSettingsFile = async () => {
    try {
      const path = await invoke<string>("settings_path");
      await openPath(path);
    } catch {
      /* nothing sensible to do if the OS can't open it */
    }
  };

  const registerLeaf = (tabId: number, leafId: number, session: TerminalSession) => {
    sessions.set(leafId, session);
    session.onTitle((title) => {
      leafTitle.set(leafId, title);
      const t = state.tabs.find((x) => x.id === tabId);
      if (t && t.activeLeaf === leafId) {
        setState("tabs", tabPred(tabId), "title", title);
        schedulePersist();
      }
    });
    session.focus();
  };

  // Display name for the editor header: path relative to the tab's cwd, else basename.
  const relName = (tabId: number, path: string): string => {
    const cwd = cwds()[tabId]?.replace(/\/+$/, "");
    if (cwd && path.startsWith(cwd + "/")) return path.slice(cwd.length + 1);
    return baseName(path);
  };
  // Per-editor updater to refresh the header filename when a pane is reused for a new file.
  const editorSetName = new Map<number, (n: string) => void>();
  // Per-editor hook to re-sync the markdown-preview chrome (button visibility + preview off)
  // when a reused pane loads a different file — so preview state never leaks across a swap.
  const editorRefreshMd = new Map<number, (path: string) => void>();
  // In-flight mount guard: mountLeaf is async but unmount is sync, so a pane closed mid-mount
  // would otherwise register (and leak) a PTY/editor into a dead leaf. Holds only mounts that
  // are still resolving, so it can't grow. unmount flips `cancelled`; the mount self-disposes.
  const mountTokens = new Map<number, { cancelled: boolean }>();

  // Open the right thing in a freshly-mounted pane leaf (terminal or editor). An editor leaf
  // gets a header bar (filename · language · Ln:Col · indent · unsaved dot) above the CM6 view,
  // updated imperatively from the editor's callbacks.
  const mountLeaf = async (tabId: number, leafId: number, el: HTMLElement) => {
    const lk = leafKind.get(leafId);
    const token = { cancelled: false };
    mountTokens.set(leafId, token);
    if (lk?.type === "pdf") {
      // Native webview PDF rendering — no library. convertFileSrc needs the asset protocol
      // (enabled in tauri.conf.json). Just a header + a full-height iframe.
      el.classList.add("has-editor", "has-pdf");
      const header = document.createElement("div");
      header.className = "ed-header";
      const nameEl = document.createElement("span");
      nameEl.className = "ed-name";
      nameEl.textContent = relName(tabId, lk.path);
      header.append(nameEl);
      const frame = document.createElement("iframe");
      frame.className = "pdf-view";
      frame.src = convertFileSrc(lk.path);
      el.append(header, frame);
      mountTokens.delete(leafId);
      return;
    }
    if (lk?.type === "editor") {
      const kind = leafKind.get(leafId) as { type: "editor"; path: string };
      el.classList.add("has-editor");

      const header = document.createElement("div");
      header.className = "ed-header";
      const nameEl = document.createElement("span");
      nameEl.className = "ed-name";
      nameEl.textContent = relName(tabId, kind.path);
      const dot = document.createElement("span");
      dot.className = "ed-dot";
      const left = document.createElement("div");
      left.className = "ed-left";
      left.append(nameEl, dot);
      const diskEl = document.createElement("span");
      diskEl.className = "ed-disk";
      diskEl.textContent = "changed on disk";
      const saveErrEl = document.createElement("span");
      saveErrEl.className = "ed-saveerr";
      const langEl = document.createElement("span");
      const posEl = document.createElement("span");
      const indEl = document.createElement("span");
      const meta = document.createElement("div");
      meta.className = "ed-meta";
      meta.append(saveErrEl, diskEl, langEl, posEl, indEl);
      header.append(left, meta);

      const body = document.createElement("div");
      body.className = "ed-mount";
      el.append(header, body);
      editorSetName.set(leafId, (n) => (nameEl.textContent = n));

      const ed = await openEditor(body, {
        path: kind.path,
        theme: themeById(cfg.theme).xterm,
        fontFamily: cfg.font_family,
        fontSize: cfg.font_size,
        onDirty: (d) => {
          markDirty(leafId, d);
          header.classList.toggle("dirty", d);
          if (!d) refreshGit(); // a save/reload changed the working tree — refresh git state
        },
        onFocus: () => focusLeaf(tabId, leafId),
        onCursor: ({ line, col }) => (posEl.textContent = `Ln ${line}, Col ${col}`),
        onMeta: ({ language, indent }) => {
          langEl.textContent = language;
          indEl.textContent = indent;
        },
        // Auto-reloaded (no local edits) → clear the flag; conflict (dirty + disk changed) →
        // show the "changed on disk" pill so the user knows saving will overwrite.
        onExternalChange: ({ reloaded }) => header.classList.toggle("conflict", !reloaded),
        // Show a "save failed" pill on a rejected write (the dirty dot alone reads as
        // "unsaved", not "couldn't save"). Cleared on the next successful save.
        onSaveError: (message) => {
          header.classList.toggle("save-failed", message !== null);
          saveErrEl.textContent = message ? "save failed" : "";
          saveErrEl.title = message ?? "";
        },
      });
      if (token.cancelled) return void ed.dispose(); // pane closed mid-mount — don't register
      editors.set(leafId, ed);

      // A swapEditorFile that landed while openEditor awaited already updated leafKind and
      // the header name (editorSetName registers before the await), but had no editor to
      // retarget — the buffer would sit on the old file under the new file's name, forever.
      // Re-read the kind and catch up; no awaits separate this from editors.set above, so
      // no further swap can interleave.
      const curKind = leafKind.get(leafId);
      const curPath = curKind?.type === "editor" ? curKind.path : kind.path;
      if (curPath !== kind.path) void ed.setFile(curPath);

      // Markdown: a preview toggle in the header. Swaps the CM body for rendered HTML
      // (current buffer, so unsaved edits show) — click again to go back to editing. The
      // button + preview div always exist but hide for non-markdown files, so a pane reused
      // for a different file (editorRefreshMd) can re-sync without leaking preview state.
      const preview = document.createElement("div");
      preview.className = "md-preview";
      body.after(preview);
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ed-preview-btn";
      btn.title = "Toggle Markdown preview";
      btn.textContent = "Preview";
      left.append(btn);
      const setPreview = (on: boolean) => {
        el.classList.toggle("preview-on", on);
        btn.classList.toggle("active", on);
        btn.textContent = on ? "Edit" : "Preview";
        if (on) preview.innerHTML = renderMarkdown(ed.content());
      };
      btn.onclick = () => setPreview(!el.classList.contains("preview-on"));
      const isMd = (p: string) => /\.(md|markdown)$/i.test(p);
      const applyMd = (p: string) => {
        btn.style.display = isMd(p) ? "" : "none";
        setPreview(false); // always land in edit mode on (re)load
      };
      applyMd(curPath); // current path, not the pre-await capture (see the swap catch-up above)
      editorRefreshMd.set(leafId, applyMd);
      mountTokens.delete(leafId);
    } else {
      const s = await openTerminal(el, paneOptions(leafId));
      if (token.cancelled) return void s.dispose(); // pane closed mid-mount — don't register
      registerLeaf(tabId, leafId, s);
      mountTokens.delete(leafId);
    }
  };

  const unmountLeaf = (leafId: number) => {
    // If a mount is still in flight, tell it to self-dispose instead of registering.
    const token = mountTokens.get(leafId);
    if (token) token.cancelled = true;
    mountTokens.delete(leafId);
    // Kind + md hook are cleared for every leaf kind (pdf/terminal used to leak leafKind).
    leafKind.delete(leafId);
    editorRefreshMd.delete(leafId);
    const ed = editors.get(leafId);
    if (ed) {
      editors.delete(leafId);
      editorSetName.delete(leafId);
      markDirty(leafId, false);
      ed.dispose();
      return;
    }
    const s = sessions.get(leafId);
    sessions.delete(leafId);
    leafCwd.delete(leafId);
    leafShell.delete(leafId);
    leafArgs.delete(leafId);
    leafTitle.delete(leafId);
    s?.dispose();
  };

  return (
    <div class="app">
      <div class="tabbar" data-tauri-drag-region>
        <button
          type="button"
          class="strip-btn"
          classList={{ active: explorerOpen() }}
          onClick={() => registry.run("view.explorer")}
          title="Toggle file explorer (Cmd+E)"
        >
          <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">
            <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
            <line x1="6" y1="2.5" x2="6" y2="13.5" />
          </svg>
        </button>
        <span class="strip-sep" />
        <For each={state.tabs}>
          {(tab, i) => {
            const st = () => tabAgentStatus(tab.id);
            const isRenaming = () => renaming()?.tabId === tab.id;
            return (
              <button
                type="button"
                class="tab"
                classList={{
                  active: tab.id === state.activeId,
                  dragging: dragTab() === tab.id,
                  "st-working": st() === "working",
                  "st-idle": st() === "idle",
                  "st-blocked": st() === "blocked",
                  "st-done": st() === "done",
                }}
                onClick={() => activate(tab.id)}
                title={tildePath(cwds()[tab.id]) || tabLabel(tab)}
                draggable={!isRenaming()}
                onDragStart={() => setDragTab(tab.id)}
                onDragOver={(e) => e.preventDefault()}
                onDrop={() => {
                  const from = dragTab();
                  if (from != null) reorderTabs(from, tab.id);
                  setDragTab(null);
                }}
                onDragEnd={() => setDragTab(null)}
              >
                <span class="tab-num">{i() + 1}</span>
                {/* Status glyph so a tab's agent state reads without relying on the
                    underline colour alone (colourblind-safe). Done is omitted — it's finished. */}
                <Show when={st() && st() !== "done"}>
                  <span
                    class="tab-st"
                    classList={{
                      "st-working": st() === "working",
                      "st-idle": st() === "idle",
                      "st-blocked": st() === "blocked",
                    }}
                  >
                    {st() === "blocked" ? "▲" : st() === "idle" ? "◆" : "●"}
                  </span>
                </Show>
                <Show
                  when={isRenaming()}
                  fallback={
                    <span
                      class="tab-title"
                      onDblClick={(e) => {
                        e.stopPropagation();
                        setRenaming({ tabId: tab.id, value: tabLabel(tab) });
                      }}
                    >
                      {tabLabel(tab)}
                    </span>
                  }
                >
                  <input
                    class="tab-rename"
                    value={renaming()?.value ?? ""}
                    ref={(el) => queueMicrotask(() => (el.focus(), el.select()))}
                    onClick={(e) => e.stopPropagation()}
                    onInput={(e) => setRenaming({ tabId: tab.id, value: e.currentTarget.value })}
                    onBlur={commitRename}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        commitRename();
                      } else if (e.key === "Escape") {
                        e.preventDefault();
                        setRenaming(null);
                      }
                    }}
                  />
                </Show>
                <Show when={tabHasDirty(tab)}>
                  <span class="tab-unsaved" title="Unsaved changes" />
                </Show>
                <span
                  class="tab-close"
                  onClick={(e) => {
                    e.stopPropagation();
                    closeTab(tab.id);
                  }}
                >
                  ×
                </span>
              </button>
            );
          }}
        </For>
        <div class="new-tab">
          <button type="button" class="strip-btn" onClick={newTab} title="New tab (Cmd+T)">
            <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round">
              <line x1="8" y1="3.5" x2="8" y2="12.5" /><line x1="3.5" y1="8" x2="12.5" y2="8" />
            </svg>
          </button>
          <Show when={profiles().length > 0}>
            <button
              type="button"
              class="strip-btn caret"
              classList={{ active: profileMenu() }}
              onClick={() => setProfileMenu((v) => !v)}
              title="New tab from profile"
            >
              <svg width="9" height="9" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">
                <path d="M2 3.5L5 6.5L8 3.5" />
              </svg>
            </button>
            <Show when={profileMenu()}>
              <div class="profile-menu" onMouseLeave={() => setProfileMenu(false)}>
                <For each={profiles()}>
                  {(p) => (
                    <button type="button" class="profile-item" onClick={() => openProfile(p)}>
                      <span class="pm-name">{p.name}</span>
                      <span class="pm-shell">{baseName(p.shell)}</span>
                    </button>
                  )}
                </For>
              </div>
            </Show>
          </Show>
        </div>
        <span class="strip-grow" />
        <button
          type="button"
          class="strip-btn"
          onClick={() => registry.run("view.search")}
          title="Search (Cmd+F)"
        >
          <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="7" cy="7" r="4.2" /><path d="M10.2 10.2L14 14" />
          </svg>
        </button>
        <button
          type="button"
          class="strip-btn"
          classList={{ active: sidebarOpen() }}
          onClick={() => setSidebarOpen((v) => !v)}
          title="Toggle agents panel (Cmd+B)"
        >
          <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">
            <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
            <line x1="10" y1="2.5" x2="10" y2="13.5" />
          </svg>
          <Show when={!sidebarOpen() && needsYouCount() > 0}>
            <span class="nudge-badge">{needsYouCount()}</span>
          </Show>
        </button>
        <button
          type="button"
          class="strip-btn"
          onClick={() => setSettingsOpen(true)}
          title="Settings (Cmd+,)"
        >
          <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round">
            <path d="M6.7 1.7h2.6l.4 1.9a4.7 4.7 0 0 1 1.15.67l1.85-.66 1.3 2.25-1.45 1.28a4.7 4.7 0 0 1 0 1.34l1.45 1.28-1.3 2.25-1.85-.66a4.7 4.7 0 0 1-1.15.67l-.4 1.9H6.7l-.4-1.9a4.7 4.7 0 0 1-1.15-.67l-1.85.66-1.3-2.25 1.45-1.28a4.7 4.7 0 0 1 0-1.34L1.9 5.85l1.3-2.25 1.85.66a4.7 4.7 0 0 1 1.15-.67z" />
            <circle cx="8" cy="8" r="2.1" />
          </svg>
        </button>
      </div>

      <div class="body">
        <Show when={explorerOpen()}>
          <aside class="explorer">
            <div class="side-tabs">
              <button
                type="button"
                classList={{ active: sideTab() === "files" }}
                onClick={() => setSideTab("files")}
              >
                Files
              </button>
              <button
                type="button"
                classList={{ active: sideTab() === "git" }}
                onClick={() => setSideTab("git")}
              >
                Git
                <Show when={git()?.files.length}>
                  <span class="side-count">{git()!.files.length}</span>
                </Show>
              </button>
            </div>
            {/* Both mount; toggle with display so the tree keeps its expand state on tab switch. */}
            <div class="side-panel" style={{ display: sideTab() === "files" ? "flex" : "none" }}>
              <FileTree root={rootDir()} onOpenFile={openFileTab} statusOf={gitMark} />
            </div>
            <div class="side-panel" style={{ display: sideTab() === "git" ? "flex" : "none" }}>
              <GitChanges git={git()} onOpenFile={openFileTab} />
            </div>
          </aside>
        </Show>

        <div class="panes" ref={panesEl}>
          <Show when={search().open}>
          <div class="searchbar">
            <input
              ref={searchInput}
              class="search-input"
              placeholder="Search"
              value={search().query}
              onInput={(e) => {
                const query = e.currentTarget.value;
                setSearch({ open: true, query });
                runSearch(query);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  runSearch(search().query, e.shiftKey);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  closeSearch();
                }
              }}
            />
            <button
              type="button"
              class="search-btn"
              title="Previous (Shift+Enter)"
              onClick={() => runSearch(search().query, true)}
            >
              ↑
            </button>
            <button
              type="button"
              class="search-btn"
              title="Next (Enter)"
              onClick={() => runSearch(search().query)}
            >
              ↓
            </button>
            <button type="button" class="search-btn" title="Close (Esc)" onClick={closeSearch}>
              ×
            </button>
          </div>
        </Show>

        <For each={state.tabs}>
          {(tab) => (
            <TabView
              tab={tab}
              active={tab.id === state.activeId}
              mountLeaf={(leafId, el) => mountLeaf(tab.id, leafId, el)}
              unmountLeaf={unmountLeaf}
              onFocus={(leafId) => focusLeaf(tab.id, leafId)}
              onRatio={(branchId, ratio) => onRatio(tab.id, branchId, ratio)}
              container={() => panesEl}
            />
          )}
        </For>
        </div>

        <Show when={sidebarOpen()}>
          <aside class="dock">
            <div class="dock-head">
              <span class="t">Agents</span>
              <span class="sum">
                {agents().length} running
                <Show when={needsYouCount() > 0}>
                  {" · "}
                  <b>{needsYouCount()} need you</b>
                </Show>
              </span>
            </div>
            <Show
              when={agents().length > 0}
              fallback={<div class="dock-empty">No agents running</div>}
            >
              <For each={sortedAgents()}>
                {(a) => {
                  // Unique tab/pane locator so same-name agents never look identical.
                  const ref = () => {
                    const l = locate(a.session_id);
                    const tab = l && state.tabs.find((t) => t.id === l.tabId);
                    if (!l || !tab) return undefined;
                    const tabNo = state.tabs.indexOf(tab) + 1;
                    const ids = leafIds(tab.root);
                    const paneNo = ids.indexOf(l.leafId) + 1;
                    return ids.length > 1 ? `${tabNo}.${paneNo}` : `${tabNo}`;
                  };
                  const dir = () => (a.cwd ? a.cwd.replace(/\/+$/, "").split("/").pop() : undefined);
                  return (
                    <button
                      type="button"
                      class="arow"
                      classList={{
                        "st-block": a.status === "blocked",
                        "st-idle": a.status === "idle",
                        "st-work": a.status === "working",
                        "st-done": a.status === "done",
                      }}
                      onClick={() => jumpToAgent(a.session_id)}
                      title={a.cwd ?? undefined}
                    >
                      <span class="stripe" />
                      <span class="in">
                        <span class="l1">
                          <span class="adot" />
                          <span class="nm">{a.name}</span>
                          <span class="stt">{a.status}</span>
                          <Show when={ref()}>
                            <span class="rf">#{ref()}</span>
                          </Show>
                        </span>
                        <Show when={dir()}>
                          <span class="l2">{dir()}</span>
                        </Show>
                        <span class="l3">
                          <span class="txt">{a.last_line || "—"}</span>
                          <span class="age">{elapsed(a.status_since_ms)}</span>
                        </span>
                      </span>
                    </button>
                  );
                }}
              </For>
            </Show>
            <div class="dock-foot">
              <span class="lg"><i style={{ color: "var(--block)" }}>▲</i>blocked</span>
              <span class="lg"><i style={{ color: "var(--idle)" }}>◆</i>idle</span>
              <span class="lg"><i style={{ color: "var(--work)" }}>●</i>working</span>
            </div>
          </aside>
        </Show>
      </div>

      <div class="statusbar">
        <span class="sb path" title={tildePath(cwds()[state.activeId]) || undefined}>
          {tildePath(cwds()[state.activeId]) || activeTab()?.title || "nib"}
        </span>
        <span class="grow" />
        <Show when={agentCounts().blocked > 0}>
          <span class="sb"><span class="st b"><i style={{ background: "var(--block)" }} />{agentCounts().blocked} blocked</span></span>
        </Show>
        <Show when={agentCounts().idle > 0}>
          <span class="sb"><span class="st"><i style={{ background: "var(--idle)" }} />{agentCounts().idle} idle</span></span>
        </Show>
        <Show when={agentCounts().working > 0}>
          <span class="sb"><span class="st"><i style={{ background: "var(--work)" }} />{agentCounts().working} working</span></span>
        </Show>
        <Show when={broadcast()}>
          <span
            class="sb bcast"
            role="button"
            title="Broadcasting input to all panes — click to stop (Cmd+Shift+B)"
            onClick={() => setBroadcast(false)}
          >
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3">
              <circle cx="8" cy="8" r="1.6" />
              <path d="M4.8 4.8a4.5 4.5 0 0 0 0 6.4M11.2 4.8a4.5 4.5 0 0 1 0 6.4M2.8 2.8a7 7 0 0 0 0 10.4M13.2 2.8a7 7 0 0 1 0 10.4" />
            </svg>
            broadcast
          </span>
        </Show>
        <Show when={git()?.branch || git()?.detached}>
          <span class="sb git">
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3">
              <circle cx="4" cy="4" r="1.6" /><circle cx="4" cy="12" r="1.6" /><circle cx="12" cy="6" r="1.6" />
              <path d="M4 5.6v4.8M12 7.6c0 2.4-3.4 1.2-8 2.4" />
            </svg>
            {git()?.branch ?? "detached"}
            <Show when={git()!.ahead > 0}><span class="ab">↑{git()!.ahead}</span></Show>
            <Show when={git()!.behind > 0}><span class="ab">↓{git()!.behind}</span></Show>
            <Show when={git()!.files.length > 0}>
              <span class="dirty" title={`${git()!.files.length} changed`}>●{git()!.files.length}</span>
            </Show>
          </span>
        </Show>
        <span class="sb clock">{clock()}</span>
      </div>

      <Show when={confirmClose()}>
        {(c) => (
          <div class="modal-backdrop" onMouseDown={() => setConfirmClose(null)}>
            <div class="modal" onMouseDown={(e) => e.stopPropagation()}>
              <div class="modal-title">Unsaved changes</div>
              <div class="modal-hint" style={{ "margin-bottom": "16px" }}>
                “{c().name}” has unsaved changes. Save before continuing?
              </div>
              <div class="modal-actions">
                <button
                  type="button"
                  class="modal-btn ghost"
                  onClick={() => {
                    const { proceed } = c();
                    setConfirmClose(null);
                    proceed();
                  }}
                >
                  Discard
                </button>
                <span class="modal-spring" />
                <button type="button" class="modal-btn" onClick={() => setConfirmClose(null)}>
                  Cancel
                </button>
                <button
                  type="button"
                  class="modal-btn primary"
                  onClick={async () => {
                    const { leafIds: ids, proceed } = c();
                    try {
                      await Promise.all(ids.map((id) => editors.get(id)?.save()));
                    } catch {
                      return; // save failed → keep the modal open, don't discard edits
                    }
                    setConfirmClose(null);
                    proceed();
                  }}
                >
                  Save
                </button>
              </div>
            </div>
          </div>
        )}
      </Show>

      <Show when={settingsOpen()}>
        <Settings
          config={cfg}
          onClose={() => setSettingsOpen(false)}
          onSave={applySettings}
          onOpenFile={openSettingsFile}
          keybindings={buildKeybindings(keymap())}
          profiles={profiles()}
        />
      </Show>

      <Show when={paletteOpen()}>
        <CommandPalette
          commands={paletteCommands()}
          onRun={(id) => registry.run(id)}
          // Hand focus back to the pane, as closeSearch does. Without this the palette takes
          // the keyboard and never returns it: shortcuts still work (the keydown listener is
          // on window) but typing goes nowhere until you click a pane. The palette closes
          // BEFORE it runs the command, and focusLeaf focuses in a microtask, so a command
          // that focuses something else (view.search) still wins — its microtask queues later.
          onClose={() => {
            setPaletteOpen(false);
            activate(state.activeId);
          }}
        />
      </Show>
    </div>
  );
}

// Git changes tab inside the explorer container: staged / unstaged file lists, click to open.
function GitChanges(props: { git: GitStatus | null; onOpenFile: (path: string) => void }) {
  // Index status (x) is "staged"; worktree status (y) is "unstaged". Untracked ('?') is unstaged.
  const staged = () => (props.git?.files ?? []).filter((f) => f.x !== " " && f.x !== "?");
  const unstaged = () => (props.git?.files ?? []).filter((f) => f.y !== " ");
  const codeClass = (c: string) =>
    c === "?" ? "untracked" : c === "A" ? "added" : c === "D" ? "deleted" : "modified";
  const dirOf = (rel: string) => {
    const i = rel.replace(/\/+$/, "").lastIndexOf("/");
    return i > 0 ? rel.slice(0, i) : "";
  };
  const base = (rel: string) => rel.replace(/\/+$/, "").split("/").pop() || rel;

  const Row = (f: GitFile, code: string) => (
    <button type="button" class="gc-row" onClick={() => props.onOpenFile(f.path)} title={f.rel}>
      <span class={`gc-code ${codeClass(code)}`}>{code === " " ? "" : code}</span>
      <span class="gc-name">{base(f.rel)}</span>
      <span class="gc-dir">{dirOf(f.rel)}</span>
    </button>
  );

  return (
    <div class="gitchanges">
      <Show
        when={props.git?.root}
        fallback={<div class="ft-note">Not a git repository</div>}
      >
        <Show
          when={props.git!.files.length > 0}
          fallback={<div class="ft-note">No changes</div>}
        >
          <div class="gc-body">
            <Show when={staged().length > 0}>
              <div class="gc-group">Staged</div>
              <For each={staged()}>{(f) => Row(f, f.x)}</For>
            </Show>
            <Show when={unstaged().length > 0}>
              <div class="gc-group">Changes</div>
              <For each={unstaged()}>{(f) => Row(f, f.y)}</For>
            </Show>
          </div>
        </Show>
      </Show>
    </div>
  );
}

function TabView(props: {
  tab: Tab;
  active: boolean;
  mountLeaf: (leafId: number, el: HTMLElement) => void | Promise<void>;
  unmountLeaf: (leafId: number) => void;
  onFocus: (leafId: number) => void;
  onRatio: (branchId: number, ratio: number) => void;
  container: () => HTMLElement | undefined;
}) {
  const layout = createMemo(() => layoutTree(props.tab.root));
  const rectFor = (id: number) => layout().leaves.find((l) => l.id === id)?.rect ?? FULL;

  return (
    <div class="panetree" style={{ display: props.active ? "block" : "none" }}>
      <For each={leafIds(props.tab.root)}>
        {(leafId) => (
          <PaneLeaf
            rect={() => rectFor(leafId)}
            focused={props.active && props.tab.activeLeaf === leafId}
            mount={(el) => props.mountLeaf(leafId, el)}
            unmount={() => props.unmountLeaf(leafId)}
            onFocus={() => props.onFocus(leafId)}
          />
        )}
      </For>
      <For each={layout().dividers}>
        {(d) => <Divider info={d} container={props.container} onRatio={props.onRatio} />}
      </For>
    </div>
  );
}

function PaneLeaf(props: {
  rect: () => Rect;
  focused: boolean;
  mount: (el: HTMLElement) => void | Promise<void>;
  unmount: () => void;
  onFocus: () => void;
}) {
  let el!: HTMLDivElement;

  onMount(() => void props.mount(el));
  onCleanup(() => props.unmount());

  const r = () => props.rect();
  return (
    <div
      class="pane-leaf"
      classList={{ focused: props.focused }}
      ref={el}
      onMouseDown={() => props.onFocus()}
      style={{
        left: `${r().x}%`,
        top: `${r().y}%`,
        width: `${r().w}%`,
        height: `${r().h}%`,
      }}
    />
  );
}

function Divider(props: {
  info: DividerInfo;
  container: () => HTMLElement | undefined;
  onRatio: (branchId: number, ratio: number) => void;
}) {
  const style = () => {
    const { parent, ratio, dir } = props.info;
    return dir === "row"
      ? {
          left: `${parent.x + parent.w * ratio}%`,
          top: `${parent.y}%`,
          height: `${parent.h}%`,
        }
      : {
          top: `${parent.y + parent.h * ratio}%`,
          left: `${parent.x}%`,
          width: `${parent.w}%`,
        };
  };

  const onMouseDown = (e: MouseEvent) => {
    e.preventDefault();
    const el = props.container();
    if (!el) return;
    const box = el.getBoundingClientRect();
    const move = (ev: MouseEvent) => {
      const { parent, dir, branchId } = props.info;
      const ratio =
        dir === "row"
          ? (((ev.clientX - box.left) / box.width) * 100 - parent.x) / parent.w
          : (((ev.clientY - box.top) / box.height) * 100 - parent.y) / parent.h;
      props.onRatio(branchId, ratio);
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  return (
    <div
      class="divider"
      classList={{ row: props.info.dir === "row", col: props.info.dir === "col" }}
      style={style()}
      onMouseDown={onMouseDown}
    />
  );
}

export default App;
