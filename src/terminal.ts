//! One xterm.js Terminal bound to one backend Session. Kept alive for the tab's whole
//! life (hidden when inactive) so switching tabs is instant and scrollback survives.

import { Channel, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Terminal, type ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { SearchAddon } from "@xterm/addon-search";
import "@xterm/xterm/css/xterm.css";

export type TerminalSession = {
  sessionId: number;
  /** Refit to the container and tell the PTY the new grid — call after (re)showing. */
  fitAndSync: () => void;
  /** Change the live font and refit (the cell size, and thus the grid, changes). */
  setFont: (family: string, size: number) => void;
  /** Swap the live color palette (no grid change). */
  setTheme: (theme: ITheme) => void;
  focus: () => void;
  onTitle: (cb: (title: string) => void) => void;
  /** Currently selected text (empty string if none). */
  getSelection: () => string;
  /** Paste text into the shell (honours bracketed-paste mode). */
  paste: (text: string) => void;
  findNext: (query: string) => void;
  findPrevious: (query: string) => void;
  clearSearch: () => void;
  /**
   * Write `data` straight to THIS session's PTY, bypassing the local
   * onData/onInput path (so callers can fan input out to sibling panes without
   * triggering feedback loops).
   */
  sendInput: (data: string) => void;
  dispose: () => void;
};

export type OpenOptions = {
  fontFamily: string;
  fontSize: number;
  /** Working directory to start the shell in (restore); undefined → home. */
  cwd?: string;
  /** Shell binary override; undefined → auto-detect. */
  shell?: string;
  /** Terminal color palette. */
  theme: ITheme;
  /** Use the WebGL renderer. False → xterm's DOM renderer (see Config::webgl). */
  webgl: boolean;
  /** Consulted for each keydown before the shell sees it (see below). */
  onKey: (e: KeyboardEvent) => boolean;
  /**
   * Extra arguments passed to the shell binary when spawning the PTY.
   * undefined → the backend picks the shell's defaults.
   */
  args?: string[];
  /**
   * Invoked when a file-path token in the terminal is clicked. When provided, a
   * link provider is registered that recognizes absolute (`/foo/bar.ts`), home
   * (`~/foo`), and relative (`./x`, `../x`, `src/App.tsx`, `foo.rs`) paths and
   * calls this with the clicked path. http(s) URLs are left to WebLinksAddon.
   * If omitted, no path link provider is registered.
   */
  onOpenPath?: (path: string) => void;
  /**
   * Invoked with every chunk of user input after it has been written to this
   * PTY (useful for broadcasting keystrokes to sibling panes). Input arriving
   * via `sendInput` deliberately does NOT trigger this callback.
   */
  onInput?: (data: string) => void;
};

// Extensions that make a slash-less token (e.g. `foo.rs`) recognizable as a path.
const KNOWN_PATH_EXT =
  /\.(ts|tsx|js|jsx|mjs|cjs|json|rs|py|go|rb|java|kt|kts|c|h|cc|cpp|hpp|cs|php|swift|vue|svelte|css|scss|sass|less|html|htm|xml|yaml|yml|toml|md|mdx|txt|sh|bash|zsh|fish|sql|lock|cfg|ini|conf|env|log|csv|tsv)$/i;
// Characters that can appear inside a path token (URLs are excluded by the ':'
// guard in the provider, since ':' is not part of this class).
const PATH_TOKEN_SRC = "[A-Za-z0-9._~@+\\-/]+";

/**
 * Search options derived from the terminal theme: case-insensitive matching,
 * full-scrollback wrap-around (the SearchAddon wraps by default), and match
 * highlight decorations tinted from the palette.
 */
function makeSearchOptions(theme: ITheme) {
  const active = theme.cursor ?? theme.brightYellow ?? "#ff9e3b";
  return {
    caseSensitive: false,
    decorations: {
      // Translucent so the underlying glyphs stay readable.
      matchBackground: "rgba(255, 214, 0, 0.30)",
      matchBorder: "rgba(255, 214, 0, 0.55)",
      matchOverviewRuler: theme.brightYellow ?? "#ffd600",
      activeMatchBackground: active,
      activeMatchBorder: active,
      activeMatchColorOverviewRuler: active,
    },
  };
}

/** True if `t` should be treated as a clickable file path (not a URL). */
function isPathToken(t: string): boolean {
  if (t.length < 2) return false;
  if (t.includes("://")) return false;
  if (t.startsWith("/")) return true; // absolute
  if (t.startsWith("~/")) return true; // home
  if (t.startsWith("./") || t.startsWith("../")) return true; // explicit relative
  if (t.includes("/")) return true; // relative with a slash, e.g. src/App.tsx
  return KNOWN_PATH_EXT.test(t); // slash-less but recognizable, e.g. foo.rs
}

/**
 * Open a terminal into `container`. `opts.onKey` is consulted for every keydown *before*
 * the shell sees it: return true to consume the event as an app command (it won't reach
 * the PTY), false to let it through to the shell.
 */
export async function openTerminal(
  container: HTMLElement,
  opts: OpenOptions,
): Promise<TerminalSession> {
  const term = new Terminal({
    fontFamily: opts.fontFamily,
    fontSize: opts.fontSize,
    cursorBlink: true,
    allowProposedApi: true,
    theme: opts.theme,
  });
  const fit = new FitAddon();
  const search = new SearchAddon();
  term.loadAddon(fit);
  term.loadAddon(search);
  // Clickable links open in the system browser via Tauri's opener (not window.open,
  // which a webview blocks).
  term.loadAddon(new WebLinksAddon((_e, uri) => void openUrl(uri)));
  // Unicode 11 widths. Measured against xterm's default (V6) tables: the two agree on every
  // non-emoji codepoint — `›`, `•`, box-drawing and braille are width 1 in both — and differ
  // only on emoji presentation (U+1F600 is 1 in V6, 2 in V11). V11 is the one that matches
  // what modern producers (Node/Rust/Python width libs) advance, so dropping this desyncs
  // emoji, and buys nothing elsewhere. 0.1.3 removed it on a bogus "ambiguous-width drift"
  // theory and regressed emoji for no gain; don't remove it again without measuring first.
  const unicode11 = new Unicode11Addon();
  term.loadAddon(unicode11);
  term.unicode.activeVersion = "11";

  // The webview caps live WebGL contexts (~16) and force-loses the OLDEST when a new terminal
  // pushes past it. Panes outlive tab switches, so a long session hits that cap — and oldest
  // means the tab you actually live in, not the throwaway you just opened. xterm's contract:
  // dispose the addon on loss and it falls back to the DOM renderer — without that the evicted
  // pane keeps a dead renderer and silently stops painting. But dispose alone is permanent: the
  // pane stays DOM-rendered forever, even once it's visible again. `sync` re-loads a fresh addon
  // when a lost pane is next shown (a disposed addon can't be re-loaded; a new one on the same
  // Terminal can), which turns the cap into an LRU over the panes you're actually looking at.
  // Hidden panes render nothing (xterm pauses them via IntersectionObserver), so a context they
  // lose is one they weren't using.
  let webgl: WebglAddon | undefined;
  let wantWebgl = opts.webgl;
  const loadWebgl = () => {
    try {
      const addon = new WebglAddon();
      addon.onContextLoss(() => {
        addon.dispose();
        webgl = undefined; // let `sync` re-acquire when this pane is shown again
      });
      term.loadAddon(addon);
      webgl = addon;
    } catch {
      wantWebgl = false; // no WebGL here — keep the DOM renderer, and stop retrying
    }
  };

  term.open(container);
  if (wantWebgl) loadWebgl();

  // On mount the pane hasn't reached its final layout size yet, so the first frame can render
  // at a wrong (too-large, "zoomed") size until the ResizeObserver corrects it. Wait one frame
  // for layout, then fit; keep the viewport hidden until then so nothing flashes.
  //
  // This used to re-assign fontFamily/fontSize here "to force a cell remeasure". That was dead
  // code: xterm's OptionsService only fires onOptionChange when the value actually *changes*
  // (OptionsService.ts) and CharSizeService remeasures only off that event — so writing back
  // the value the constructor already got did nothing at all. The rAF + fit is what works.
  container.style.visibility = "hidden";
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  fit.fit();
  container.style.visibility = "";

  // Intercept command keybindings before they become shell input.
  term.attachCustomKeyEventHandler((e) => {
    if (e.type !== "keydown") return true;
    return !opts.onKey(e); // consumed by a command → false stops xterm from sending it
  });

  // File-path click-through. http(s) URLs stay with WebLinksAddon; this provider
  // only surfaces filesystem-path tokens and routes clicks to opts.onOpenPath.
  let pathLinkSub: { dispose(): void } | undefined;
  const onOpenPath = opts.onOpenPath;
  if (onOpenPath) {
    pathLinkSub = term.registerLinkProvider({
      provideLinks(bufferLineNumber, callback) {
        const line = term.buffer.active.getLine(bufferLineNumber - 1);
        if (!line) {
          callback(undefined);
          return;
        }
        const text = line.translateToString(true);
        if (!text || (!text.includes("/") && !text.includes("."))) {
          callback(undefined);
          return;
        }
        const links: Array<{
          text: string;
          range: {
            start: { x: number; y: number };
            end: { x: number; y: number };
          };
          activate: (e: MouseEvent, uri: string) => void;
          decorations: { pointerCursor: boolean; underline: boolean };
          hover: () => void;
          leave: () => void;
        }> = [];
        const re = new RegExp(PATH_TOKEN_SRC, "g");
        let m: RegExpExecArray | null;
        while ((m = re.exec(text)) !== null) {
          let token = m[0];
          let start = m.index;
          // Skip scheme-qualified tokens (e.g. the `//host/path` of an http URL):
          // ':' is not part of PATH_TOKEN_SRC, so a preceding ':' means a scheme.
          if (start > 0 && text[start - 1] === ":") continue;
          // Trim trailing sentence/bracket punctuation the token may have swept up.
          let end = start + token.length; // exclusive
          while (end > start && ".,:;!?)]}>'\"".includes(text[end - 1])) end--;
          token = text.slice(start, end);
          if (!isPathToken(token)) continue;
          const link = {
            text: token,
            range: {
              start: { x: start + 1, y: bufferLineNumber },
              end: { x: end, y: bufferLineNumber }, // inclusive last cell
            },
            activate: (_e: MouseEvent, uri: string) => onOpenPath(uri),
            decorations: { pointerCursor: false, underline: false },
            hover() {
              link.decorations.pointerCursor = true;
              link.decorations.underline = true;
            },
            leave() {
              link.decorations.pointerCursor = false;
              link.decorations.underline = false;
            },
          };
          links.push(link);
        }
        callback(links.length ? links : undefined);
      },
    });
  }

  // One shell process at a time; `start` (re)creates it, so an exited pane can restart in place.
  // `sessionId` is the live one — read through the getter on the returned object.
  let sessionId = -1;
  let exited = false;
  let restartCwd: string | undefined;
  const start = async (cwd: string | undefined): Promise<void> => {
    // Flow control (see IN_FLIGHT_CAP in pty.rs): ack each batch once xterm has *parsed* it, not
    // merely received it — that's what term.write's callback means, and it's the only signal that
    // tracks the parser rather than the IPC layer. Batches can arrive before create_session has
    // returned the id, so those acks are held and flushed once it does. Scoped per start, so a
    // late ack from a previous (exited) shell can never credit the new one.
    let id: number | undefined;
    let ackDebt = 0;
    let earlyExit = false;
    const ack = (n: number) => {
      if (id === undefined) {
        ackDebt += n;
        return;
      }
      void invoke("ack_pty", { id, n }).catch(() => {
        /* session closed — the backend drops acks for unknown ids */
      });
    };
    const output = new Channel<ArrayBuffer>();
    output.onmessage = (buf) => {
      // An empty batch is the backend's "shell exited" signal (see the flusher in pty.rs).
      if (buf.byteLength === 0) {
        if (id === undefined) earlyExit = true;
        else void onExit(id);
        return;
      }
      const n = buf.byteLength;
      term.write(new Uint8Array(buf), () => ack(n));
    };
    id = await invoke<number>("create_session", {
      cols: term.cols,
      rows: term.rows,
      channel: output,
      cwd: cwd ?? null,
      shell: opts.shell ?? null,
      args: opts.args ?? null,
    });
    sessionId = id;
    exited = false;
    if (ackDebt > 0) ack(ackDebt);
    if (earlyExit) void onExit(id);
  };
  const onExit = async (id: number) => {
    if (id !== sessionId) return;
    exited = true;
    // Remember where the shell was so a restart lands in the same place, then free the session.
    restartCwd = (await invoke<string | null>("session_cwd", { id }).catch(() => null)) ?? opts.cwd;
    void invoke("close_session", { id });
    term.write("\r\n\x1b[2m[Process exited — press Enter to restart, ⌘W to close]\x1b[0m\r\n");
  };
  const restart = () => {
    exited = false; // block a second Enter while the new shell spawns
    term.write("\r\n");
    start(restartCwd).catch((e) => {
      exited = true;
      term.write(`\x1b[31m[Couldn't restart: ${e}]\x1b[0m\r\n`);
    });
  };

  try {
    await start(opts.cwd);
  } catch (e) {
    // Don't leak a live xterm (and its WebGL context) behind a pane that failed to open.
    pathLinkSub?.dispose();
    term.dispose();
    throw e;
  }

  const dataSub = term.onData((data) => {
    if (exited) {
      if (data === "\r") restart();
      return; // a dead pane swallows typing instead of writing into nothing
    }
    void invoke("write_pty", { id: sessionId, data });
    opts.onInput?.(data);
  });
  // xterm's binary strings carry one byte per char (legacy mouse reports); send them raw.
  const binarySub = term.onBinary((data) => {
    if (exited) return;
    void invoke("write_pty_bytes", { id: sessionId, data: Array.from(data, (c) => c.charCodeAt(0) & 0xff) });
  });

  const titleCbs: Array<(t: string) => void> = [];
  const titleSub = term.onTitleChange((t) => {
    for (const cb of titleCbs) cb(t);
  });

  const sync = () => {
    // Re-acquire a WebGL context for a pane that lost one (see loadWebgl). The ResizeObserver
    // below fires on both hide and show; offsetWidth is 0 while the tab is hidden, so this only
    // re-loads for panes actually on screen — a hidden pane must not take a context back.
    if (wantWebgl && !webgl && container.offsetWidth > 0) loadWebgl();
    fit.fit();
    void invoke("resize_pty", { id: sessionId, cols: term.cols, rows: term.rows });
  };

  let searchOptions = makeSearchOptions(opts.theme);

  let resizeTimer: number | undefined;
  const ro = new ResizeObserver(() => {
    window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(sync, 50);
  });
  ro.observe(container);

  return {
    get sessionId() {
      return sessionId;
    },
    fitAndSync: sync,
    setFont: (family, size) => {
      term.options.fontFamily = family;
      term.options.fontSize = size;
      sync();
    },
    setTheme: (theme) => {
      term.options.theme = theme;
      searchOptions = makeSearchOptions(theme);
    },
    focus: () => term.focus(),
    onTitle: (cb) => titleCbs.push(cb),
    getSelection: () => term.getSelection(),
    paste: (text) => term.paste(text),
    findNext: (query) => {
      search.findNext(query, searchOptions);
    },
    findPrevious: (query) => {
      search.findPrevious(query, searchOptions);
    },
    clearSearch: () => search.clearDecorations(),
    sendInput: (data) => {
      if (!exited) void invoke("write_pty", { id: sessionId, data });
    },
    dispose: () => {
      ro.disconnect();
      dataSub.dispose();
      binarySub.dispose();
      titleSub.dispose();
      pathLinkSub?.dispose();
      void invoke("close_session", { id: sessionId });
      term.dispose();
    },
  };
}
