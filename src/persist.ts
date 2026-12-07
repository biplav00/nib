import type { Node } from "./panes";

export type PersistLeaf = { id: number; cwd: string | null; shell?: string; args?: string[] };
export type PersistTab = { title: string; name?: string; root: Node; active: number; leaves: PersistLeaf[] };
export type PersistState = { version: number; tabs: PersistTab[] };

export const maxNodeId = (n: Node): number =>
  n.kind === "leaf" ? n.id : Math.max(n.id, maxNodeId(n.a), maxNodeId(n.b));
