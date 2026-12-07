import { invoke } from "@tauri-apps/api/core";
import { Compartment, EditorState, Prec, StateEffect, StateField } from "@codemirror/state";
import { EditorView, GutterMarker, gutter, keymap } from "@codemirror/view";
import { basicSetup } from "codemirror";
import { HighlightStyle, LanguageDescription, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { tags as t } from "@lezer/highlight";
import type { Extension } from "@codemirror/state";
import type { ITheme } from "@xterm/xterm";
import { canOverwrite, isCrlf } from "./diskSync";

type FileContent = { content: string; truncated: boolean; binary: boolean };

export type EditorSession = {
  path: () => string;
  content: () => string;
  focus: () => void;
  isDirty: () => boolean;
  save: () => Promise<void>;
  setFile: (path: string) => Promise<void>;
  setFont: (family: string, size: number) => void;
  setTheme: (theme: ITheme) => void;
  reload: (poll?: boolean) => Promise<void>;
  language: () => string;
  cursor: () => { line: number; col: number };
  indent: () => string;
  dispose: () => void;
};

export type EditorOptions = {
  path: string;
  theme: ITheme;
  fontFamily: string;
  fontSize: number;
  onDirty: (dirty: boolean) => void;
  onFocus: () => void;
  onCursor?: (pos: { line: number; col: number }) => void;
  onMeta?: (meta: { language: string; indent: string }) => void;
  onExternalChange?: (info: { reloaded: boolean }) => void;
  onSaveError?: (message: string | null) => void;
};

function isDark(hex?: string): boolean {
  const m = /^#?([0-9a-f]{6})$/i.exec((hex ?? "").trim());
  if (!m) return true;
  const n = parseInt(m[1], 16);
  const r = (n >> 16) & 255, g = (n >> 8) & 255, b = n & 255;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b < 128;
}

function makeTheme(x: ITheme, family: string, size: number): Extension {
  const bg = x.background ?? "#1e1e1e";
  const fg = x.foreground ?? "#e6e6e6";
  const dim = x.brightBlack ?? "#6b6b6b";
  const view = EditorView.theme(
    {
      "&": { color: fg, backgroundColor: bg, height: "100%" },
      ".cm-scroller": { fontFamily: family, fontSize: `${size}px`, lineHeight: "1.5" },
      ".cm-content": { caretColor: x.cursor ?? fg },
      ".cm-cursor, .cm-dropCursor": { borderLeftColor: x.cursor ?? fg },
      "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection": {
        backgroundColor: x.selectionBackground ?? "#264f78",
      },
      ".cm-gutters": { backgroundColor: bg, color: dim, border: "none" },
      ".cm-activeLineGutter": { backgroundColor: "transparent", color: fg },
      ".cm-activeLine": { backgroundColor: "rgba(127,127,127,0.07)" },
      ".cm-selectionMatch": { backgroundColor: "rgba(127,127,127,0.18)" },
      "&.cm-focused": { outline: "none" },
    },
    { dark: isDark(bg) },
  );
  const hl = syntaxHighlighting(
    HighlightStyle.define([
      { tag: t.keyword, color: x.magenta },
      { tag: [t.function(t.variableName), t.function(t.propertyName), t.labelName], color: x.blue },
      { tag: [t.typeName, t.className, t.namespace, t.annotation, t.modifier, t.self], color: x.yellow },
      { tag: [t.number, t.bool, t.atom, t.constant(t.name), t.special(t.variableName)], color: x.cyan },
      { tag: [t.string, t.processingInstruction, t.inserted, t.character], color: x.green },
      { tag: [t.operator, t.operatorKeyword, t.escape, t.regexp, t.special(t.string)], color: x.cyan },
      { tag: [t.meta, t.comment], color: dim, fontStyle: "italic" },
      { tag: [t.propertyName, t.attributeName], color: x.red },
      { tag: t.tagName, color: x.blue },
      { tag: t.invalid, color: x.brightRed ?? x.red },
      { tag: t.strong, fontWeight: "bold" },
      { tag: t.emphasis, fontStyle: "italic" },
      { tag: t.strikethrough, textDecoration: "line-through" },
      { tag: t.heading, color: x.blue, fontWeight: "bold" },
      { tag: t.link, color: x.cyan, textDecoration: "underline" },
    ]),
  );
  return [view, hl];
}

type DiffKind = "add" | "mod" | "del";
const setDiff = StateEffect.define<Map<number, DiffKind>>();
const diffField = StateField.define<Map<number, DiffKind>>({
  create: () => new Map(),
  update(val, tr) {
    for (const e of tr.effects) if (e.is(setDiff)) return e.value;
    return val;
  },
});
class DiffMarker extends GutterMarker {
  constructor(readonly kind: DiffKind) {
    super();
  }
  toDOM() {
    const el = document.createElement("div");
    el.className = `cm-diffmark ${this.kind}`;
    return el;
  }
}
const MARKERS: Record<DiffKind, DiffMarker> = {
  add: new DiffMarker("add"),
  mod: new DiffMarker("mod"),
  del: new DiffMarker("del"),
};
const diffGutter = [
  diffField,
  gutter({
    class: "cm-diff-gutter",
    lineMarker(view, line) {
      const map = view.state.field(diffField);
      const n = view.state.doc.lineAt(line.from).number;
      const kind = map.get(n);
      return kind ? MARKERS[kind] : null;
    },
    lineMarkerChange: (u) => u.transactions.some((t) => t.effects.some((e) => e.is(setDiff))),
  }),
];

async function langFor(path: string): Promise<{ name: string; ext: Extension }> {
  const file = path.replace(/\/+$/, "").split("/").pop() ?? path;
  const desc = LanguageDescription.matchFilename(languages, file);
  if (!desc) return { name: "Plain Text", ext: [] };
  const name = desc.name;
  try {
    return { name, ext: await desc.load() };
  } catch {
    return { name, ext: [] };
  }
}

function detectIndent(doc: string): string {
  const lines = doc.split("\n");
  let checked = 0;
  for (const line of lines) {
    if (line[0] !== " " && line[0] !== "\t") continue;
    if (line[0] === "\t") return "Tabs";
    if (++checked >= 20) break;
  }
  return "Spaces 2";
}

export async function openEditor(parent: HTMLElement, opts: EditorOptions): Promise<EditorSession> {
  const themeC = new Compartment();
  const langC = new Compartment();
  const sepC = new Compartment();
  const sepFor = (text: string) => (isCrlf(text) ? EditorState.lineSeparator.of("\r\n") : []);
  const editC = new Compartment();

  let curPath = opts.path;
  let curTheme = opts.theme;
  let family = opts.fontFamily;
  let size = opts.fontSize;
  let dirty = false;
  let langName = "Plain Text";
  let curCursor = { line: 1, col: 1 };
  let curIndent = "Spaces 2";

  const setDirty = (d: boolean) => {
    if (d !== dirty) {
      dirty = d;
      opts.onDirty(d);
    }
  };

  const first = await invoke<FileContent>("read_file", { path: curPath });
  const readonly = (f: FileContent) => f.binary || f.truncated;
  const docOf = (f: FileContent) => (f.binary ? "Binary file — not shown" : f.content);

  let loaded = docOf(first);

  const refreshDiff = async () => {
    try {
      const lines = await invoke<{ line: number; kind: DiffKind }[]>("git_file_diff", {
        path: curPath,
      });
      const map = new Map<number, DiffKind>();
      for (const l of lines) map.set(l.line, l.kind);
      view.dispatch({ effects: setDiff.of(map) });
    } catch {
      view.dispatch({ effects: setDiff.of(new Map()) });
    }
  };

  let conflictSeen = false;
  const flagConflict = () => {
    conflictSeen = true;
    opts.onExternalChange?.({ reloaded: false });
  };
  const save = async () => {
    if (!editableNow) return;
    const disk = await invoke<FileContent>("read_file", { path: curPath }).then(docOf, () => null);
    if (!canOverwrite(disk, loaded, conflictSeen)) {
      flagConflict();
      throw new Error(`${curPath} changed on disk; save again to overwrite`);
    }
    const written = view.state.doc.toString();
    try {
      await invoke("write_file", { path: curPath, content: written });
    } catch (e) {
      opts.onSaveError?.(String(e));
      throw e;
    }
    opts.onSaveError?.(null);
    if (conflictSeen) opts.onExternalChange?.({ reloaded: true });
    conflictSeen = false;
    loaded = written;
    setDirty(view.state.doc.toString() !== written);
    void refreshDiff();
  };
  let editableNow = !readonly(first);

  const state = EditorState.create({
    doc: docOf(first),
    extensions: [
      basicSetup,
      diffGutter,
      themeC.of(makeTheme(curTheme, family, size)),
      langC.of([]),
      sepC.of(sepFor(docOf(first))),
      editC.of([EditorState.readOnly.of(!editableNow), EditorView.editable.of(editableNow)]),
      EditorView.updateListener.of((u) => {
        if (u.docChanged) setDirty(true);
        if (u.selectionSet || u.docChanged) {
          const head = u.state.selection.main.head;
          const line = u.state.doc.lineAt(head);
          curCursor = { line: line.number, col: head - line.from + 1 };
          opts.onCursor?.(curCursor);
        }
      }),
      Prec.highest(
        keymap.of([
          {
            key: "Mod-s",
            preventDefault: true,
            run: () => (save().catch((e) => console.error(`save failed: ${curPath}`, e)), true),
          },
        ]),
      ),
      EditorView.domEventHandlers({
        focusin: () => {
          opts.onFocus();
          return false;
        },
      }),
    ],
  });
  const view = new EditorView({ state, parent });

  curIndent = detectIndent(view.state.doc.toString());
  const emitMeta = () => opts.onMeta?.({ language: langName, indent: curIndent });
  emitMeta();
  opts.onCursor?.(curCursor);
  if (!first.binary) {
    void langFor(curPath).then((l) => {
      langName = l.name;
      view.dispatch({ effects: langC.reconfigure(l.ext) });
      emitMeta();
    });
  }
  view.focus();
  void refreshDiff();

  const rebuildTheme = () =>
    view.dispatch({ effects: themeC.reconfigure(makeTheme(curTheme, family, size)) });

  const reload = async (poll = false) => {
    if (poll && !editableNow) return;
    const f = await invoke<FileContent>("read_file", { path: curPath });
    const disk = docOf(f);
    if (disk === loaded) return;
    if (dirty) {
      opts.onExternalChange?.({ reloaded: false });
      return;
    }
    view.dispatch({ effects: sepC.reconfigure(sepFor(disk)) });
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: disk } });
    loaded = disk;
    setDirty(false);
    opts.onExternalChange?.({ reloaded: true });
    void refreshDiff();
  };

  const onWindowFocus = () => {
    void reload().catch(() => {});
  };
  window.addEventListener("focus", onWindowFocus);

  return {
    path: () => curPath,
    content: () => view.state.doc.toString(),
    focus: () => view.focus(),
    isDirty: () => dirty,
    save,
    setFile: async (path: string) => {
      const f = await invoke<FileContent>("read_file", { path });
      curPath = path;
      editableNow = !readonly(f);
      loaded = docOf(f);
      conflictSeen = false;
      view.dispatch({ effects: sepC.reconfigure(sepFor(loaded)) });
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: docOf(f) },
        effects: editC.reconfigure([
          EditorState.readOnly.of(!editableNow),
          EditorView.editable.of(editableNow),
        ]),
      });
      setDirty(false);
      curIndent = detectIndent(view.state.doc.toString());
      if (f.binary) {
        langName = "Plain Text";
        view.dispatch({ effects: langC.reconfigure([]) });
      } else {
        const l = await langFor(path);
        langName = l.name;
        view.dispatch({ effects: langC.reconfigure(l.ext) });
      }
      opts.onMeta?.({ language: langName, indent: curIndent });
      view.focus();
      void refreshDiff();
    },
    setFont: (f, s) => {
      family = f;
      size = s;
      rebuildTheme();
    },
    setTheme: (th) => {
      curTheme = th;
      rebuildTheme();
    },
    reload,
    language: () => langName,
    cursor: () => curCursor,
    indent: () => curIndent,
    dispose: () => {
      window.removeEventListener("focus", onWindowFocus);
      view.destroy();
    },
  };
}
