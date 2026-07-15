//! One xterm.js Terminal bound to one backend Session. Kept alive for the tab's whole
//! life (hidden when inactive) so switching tabs is instant and scrollback survives.

import { Channel, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Terminal, type ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { WebLinksAddon } from "@xterm/addon-web-links";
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
  // ponytail: stay on xterm's default Unicode width tables. Unicode 11 widths
  // desync from the OS wcwidth that the shell/prompt/CLIs use, drifting glyphs
  // on ambiguous-width chars (›, •, box-drawing). Re-add if emoji/CJK alignment
  // matters more than agreeing with the programs being run.

  term.open(container);
  if (opts.webgl) {
    try {
      const webgl = new WebglAddon();
      // The webview caps live WebGL contexts (~16) and force-loses the oldest when a new
      // terminal pushes past it. Panes outlive tab switches, so a long session hits that cap.
      // xterm's contract: dispose the addon on loss and it falls back to the DOM renderer —
      // without this the evicted pane keeps a dead renderer and silently stops painting.
      webgl.onContextLoss(() => webgl.dispose());
      term.loadAddon(webgl);
    } catch {
      /* no WebGL — keep the default renderer */
    }
  }

  // On mount the pane hasn't reached its final layout size yet, but xterm measures its cell
  // size at open() — so the first frame renders at a wrong (too-large, "zoomed") cell size
  // until the ResizeObserver corrects it. Wait one frame for layout, re-apply the font to
  // force a cell remeasure, then fit; keep the viewport hidden until then so nothing flashes.
  container.style.visibility = "hidden";
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  term.options.fontFamily = opts.fontFamily;
  term.options.fontSize = opts.fontSize;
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

  // Flow control (see IN_FLIGHT_CAP in pty.rs): ack each batch once xterm has *parsed* it, not
  // merely received it — that's what term.write's callback means, and it's the only signal that
  // tracks the parser rather than the IPC layer. Batches can arrive before create_session has
  // returned the id, so those acks are held and flushed once it does.
  let sid: number | undefined;
  let ackDebt = 0;
  const ack = (n: number) => {
    if (sid === undefined) {
      ackDebt += n;
      return;
    }
    void invoke("ack_pty", { id: sid, n }).catch(() => {
      /* session closed — the backend drops acks for unknown ids */
    });
  };

  const output = new Channel<ArrayBuffer>();
  output.onmessage = (buf) => {
    const n = buf.byteLength;
    term.write(new Uint8Array(buf), () => ack(n));
  };

  const sessionId = await invoke<number>("create_session", {
    cols: term.cols,
    rows: term.rows,
    channel: output,
    cwd: opts.cwd ?? null,
    shell: opts.shell ?? null,
    args: opts.args ?? null,
  });
  sid = sessionId;
  if (ackDebt > 0) {
    const n = ackDebt;
    ackDebt = 0;
    ack(n);
  }

  const dataSub = term.onData((data) => {
    void invoke("write_pty", { id: sessionId, data });
    opts.onInput?.(data);
  });

  const titleCbs: Array<(t: string) => void> = [];
  const titleSub = term.onTitleChange((t) => {
    for (const cb of titleCbs) cb(t);
  });

  const sync = () => {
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
    sessionId,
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
      void invoke("write_pty", { id: sessionId, data });
    },
    dispose: () => {
      ro.disconnect();
      dataSub.dispose();
      titleSub.dispose();
      pathLinkSub?.dispose();
      void invoke("close_session", { id: sessionId });
      term.dispose();
    },
  };
}
