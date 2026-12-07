import { For, Show, createEffect, createSignal } from "solid-js";
import { invoke } from "@tauri-apps/api/core";
import FileTypeIcon from "./fileIcons";
import "./explorer.css";

type DirEntry = { name: string; path: string; is_dir: boolean };
type GitMark = "modified" | "added" | "untracked" | "deleted" | "dir";
type StatusOf = (path: string, isDir: boolean) => GitMark | undefined;

const MARK_BADGE: Record<GitMark, string> = {
  modified: "M",
  added: "A",
  untracked: "U",
  deleted: "D",
  dir: "•",
};

const basename = (path: string): string => {
  if (path === "~") return "~";
  const trimmed = path.replace(/\/+$/, "");
  const name = trimmed.split("/").pop();
  return name && name.length > 0 ? name : trimmed || "/";
};

function ChevronIcon(props: { open: boolean }) {
  return (
    <svg
      class="ft-chevron"
      classList={{ open: props.open }}
      width="12"
      height="12"
      viewBox="0 0 12 12"
      fill="none"
      stroke="currentColor"
      stroke-width="1.2"
    >
      <path d="M4.5 3l3 3-3 3" />
    </svg>
  );
}

function FolderIcon() {
  return (
    <svg
      class="ft-icon"
      width="13"
      height="13"
      viewBox="0 0 14 14"
      fill="none"
      stroke="currentColor"
      stroke-width="1.1"
    >
      <path d="M1.5 3.5h4l1.2 1.5h5.8v6.5h-11z" />
    </svg>
  );
}

function TreeNode(props: {
  entry: DirEntry;
  depth: number;
  onOpenFile: (path: string) => void;
  statusOf?: StatusOf;
}) {
  const [expanded, setExpanded] = createSignal(false);
  const [loaded, setLoaded] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [failed, setFailed] = createSignal(false);
  const [children, setChildren] = createSignal<DirEntry[]>([]);

  const loadChildren = async () => {
    if (loaded() || loading()) return;
    setLoading(true);
    try {
      const entries = await invoke<DirEntry[]>("list_dir", {
        path: props.entry.path,
      });
      setChildren(entries);
      setLoaded(true);
    } catch {
      setFailed(true);
    } finally {
      setLoading(false);
    }
  };

  const onActivate = () => {
    if (!props.entry.is_dir) {
      props.onOpenFile(props.entry.path);
      return;
    }
    const next = !expanded();
    setExpanded(next);
    if (next) void loadChildren();
  };

  return (
    <>
      <button
        type="button"
        class="ft-row"
        style={{ "padding-left": `${6 + props.depth * 12}px` }}
        onClick={onActivate}
        title={props.entry.path}
      >
        <span class="ft-twist">
          <Show when={props.entry.is_dir}>
            <ChevronIcon open={expanded()} />
          </Show>
        </span>
        <Show when={props.entry.is_dir} fallback={<FileTypeIcon name={props.entry.name} />}>
          <FolderIcon />
        </Show>
        {(() => {
          const mark = props.statusOf?.(props.entry.path, props.entry.is_dir);
          return (
            <>
              <span class="ft-name" classList={{ [`git-${mark}`]: !!mark }}>
                {props.entry.name}
              </span>
              <Show when={mark}>
                <span class={`ft-git git-${mark}`}>{MARK_BADGE[mark!]}</span>
              </Show>
            </>
          );
        })()}
      </button>
      <Show when={props.entry.is_dir && expanded()}>
        <Show when={!failed()} fallback={<div class="ft-note" style={{ "padding-left": `${6 + (props.depth + 1) * 12}px` }}>—</div>}>
          <Show when={!loading() || loaded()} fallback={<div class="ft-note" style={{ "padding-left": `${6 + (props.depth + 1) * 12}px` }}>…</div>}>
            <For each={children()}>
              {(child) => (
                <TreeNode
                  entry={child}
                  depth={props.depth + 1}
                  onOpenFile={props.onOpenFile}
                  statusOf={props.statusOf}
                />
              )}
            </For>
          </Show>
        </Show>
      </Show>
    </>
  );
}

export default function FileTree(props: {
  root: string;
  onOpenFile: (path: string) => void;
  statusOf?: StatusOf;
}) {
  const [entries, setEntries] = createSignal<DirEntry[]>([]);
  const [loading, setLoading] = createSignal(false);
  const [failed, setFailed] = createSignal(false);

  const load = async (root: string) => {
    setLoading(true);
    setFailed(false);
    setEntries([]);
    try {
      const result = await invoke<DirEntry[]>("list_dir", { path: root });
      setEntries(result);
    } catch {
      setFailed(true);
    } finally {
      setLoading(false);
    }
  };

  let lastRoot: string | undefined;
  createEffect(() => {
    const root = props.root;
    if (root === lastRoot) return;
    lastRoot = root;
    void load(root);
  });

  return (
    <div class="filetree">
      <div class="ft-head">{basename(props.root)}</div>
      <div class="ft-body">
        <Show when={!loading()} fallback={<div class="ft-note">Loading…</div>}>
          <Show when={!failed()} fallback={<div class="ft-note">—</div>}>
            <For each={entries()}>
              {(entry) => (
                <TreeNode
                  entry={entry}
                  depth={0}
                  onOpenFile={props.onOpenFile}
                  statusOf={props.statusOf}
                />
              )}
            </For>
          </Show>
        </Show>
      </div>
    </div>
  );
}
