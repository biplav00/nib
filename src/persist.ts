//! Shape of the saved session layout (state.json) and helpers for restoring it.
import type { Node } from "./panes";

// Persisted per-tab layout: the whole pane split-tree + per-leaf cwd, so splits survive
// a restart (editor leaves restore as terminals — open files are transient).
// `shell`/`args` restore a profile's command; `name` is a manual tab rename.
export type PersistLeaf = { id: number; cwd: string | null; shell?: string; args?: string[] };
export type PersistTab = { title: string; name?: string; root: Node; active: number; leaves: PersistLeaf[] };
export type PersistState = { version: number; tabs: PersistTab[] };

// Largest node id in a tree (leaf or branch), so restore can bump the id counter past it.
export const maxNodeId = (n: Node): number =>
  n.kind === "leaf" ? n.id : Math.max(n.id, maxNodeId(n.a), maxNodeId(n.b));
