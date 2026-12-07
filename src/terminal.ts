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
  fitAndSync: () => void;
  setFont: (family: string, size: number) => void;
  setTheme: (theme: ITheme) => void;
  focus: () => void;
  onTitle: (cb: (title: string) => void) => void;
  getSelection: () => string;
  paste: (text: string) => void;
  findNext: (query: string) => void;
  findPrevious: (query: string) => void;
  clearSearch: () => void;
  sendInput: (data: string) => void;
  dispose: () => void;
};

export type OpenOptions = {
  fontFamily: string;
  fontSize: number;
  cwd?: string;
  shell?: string;
  theme: ITheme;
  webgl: boolean;
  onKey: (e: KeyboardEvent) => boolean;
  args?: string[];
  onOpenPath?: (path: string) => void;
  onInput?: (data: string) => void;
};

const KNOWN_PATH_EXT =
  /\.(ts|tsx|js|jsx|mjs|cjs|json|rs|py|go|rb|java|kt|kts|c|h|cc|cpp|hpp|cs|php|swift|vue|svelte|css|scss|sass|less|html|htm|xml|yaml|yml|toml|md|mdx|txt|sh|bash|zsh|fish|sql|lock|cfg|ini|conf|env|log|csv|tsv)$/i;
const PATH_TOKEN_SRC = "[A-Za-z0-9._~@+\\-/]+";

function makeSearchOptions(theme: ITheme) {
  const active = theme.cursor ?? theme.brightYellow ?? "#ff9e3b";
  return {
    caseSensitive: false,
    decorations: {
      matchBackground: "rgba(255, 214, 0, 0.30)",
      matchBorder: "rgba(255, 214, 0, 0.55)",
      matchOverviewRuler: theme.brightYellow ?? "#ffd600",
      activeMatchBackground: active,
      activeMatchBorder: active,
      activeMatchColorOverviewRuler: active,
    },
  };
}

function isPathToken(t: string): boolean {
  if (t.length < 2) return false;
  if (t.includes("://")) return false;
  if (t.startsWith("/")) return true;
  if (t.startsWith("~/")) return true;
  if (t.startsWith("./") || t.startsWith("../")) return true;
  if (t.includes("/")) return true;
  return KNOWN_PATH_EXT.test(t);
}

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
  term.loadAddon(new WebLinksAddon((_e, uri) => void openUrl(uri)));
  const unicode11 = new Unicode11Addon();
  term.loadAddon(unicode11);
  term.unicode.activeVersion = "11";

  let webgl: WebglAddon | undefined;
  let wantWebgl = opts.webgl;
  const loadWebgl = () => {
    try {
      const addon = new WebglAddon();
      addon.onContextLoss(() => {
        addon.dispose();
        webgl = undefined;
      });
      term.loadAddon(addon);
      webgl = addon;
    } catch {
      wantWebgl = false;
    }
  };

  term.open(container);
  if (wantWebgl) loadWebgl();

  container.style.visibility = "hidden";
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  fit.fit();
  container.style.visibility = "";

  term.attachCustomKeyEventHandler((e) => {
    if (e.type !== "keydown") return true;
    return !opts.onKey(e);
  });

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
          if (start > 0 && text[start - 1] === ":") continue;
          let end = start + token.length;
          while (end > start && ".,:;!?)]}>'\"".includes(text[end - 1])) end--;
          token = text.slice(start, end);
          if (!isPathToken(token)) continue;
          const link = {
            text: token,
            range: {
              start: { x: start + 1, y: bufferLineNumber },
              end: { x: end, y: bufferLineNumber },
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

  let sessionId = -1;
  let exited = false;
  let restartCwd: string | undefined;
  const start = async (cwd: string | undefined): Promise<void> => {
    let id: number | undefined;
    let ackDebt = 0;
    let earlyExit = false;
    const ack = (n: number) => {
      if (id === undefined) {
        ackDebt += n;
        return;
      }
      void invoke("ack_pty", { id, n }).catch(() => {
      });
    };
    const output = new Channel<ArrayBuffer>();
    output.onmessage = (buf) => {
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
    restartCwd = (await invoke<string | null>("session_cwd", { id }).catch(() => null)) ?? opts.cwd;
    void invoke("close_session", { id });
    term.write("\r\n\x1b[2m[Process exited — press Enter to restart, ⌘W to close]\x1b[0m\r\n");
  };
  const restart = () => {
    exited = false;
    term.write("\r\n");
    start(restartCwd).catch((e) => {
      exited = true;
      term.write(`\x1b[31m[Couldn't restart: ${e}]\x1b[0m\r\n`);
    });
  };

  try {
    await start(opts.cwd);
  } catch (e) {
    pathLinkSub?.dispose();
    term.dispose();
    throw e;
  }

  const dataSub = term.onData((data) => {
    if (exited) {
      if (data === "\r") restart();
      return;
    }
    void invoke("write_pty", { id: sessionId, data });
    opts.onInput?.(data);
  });
  const binarySub = term.onBinary((data) => {
    if (exited) return;
    void invoke("write_pty_bytes", { id: sessionId, data: Array.from(data, (c) => c.charCodeAt(0) & 0xff) });
  });

  const titleCbs: Array<(t: string) => void> = [];
  const titleSub = term.onTitleChange((t) => {
    for (const cb of titleCbs) cb(t);
  });

  const sync = () => {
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
