export type Dir = "row" | "col";

export type Leaf = { kind: "leaf"; id: number };
export type Branch = {
  kind: "branch";
  id: number;
  dir: Dir;
  ratio: number;
  a: Node;
  b: Node;
};
export type Node = Leaf | Branch;

export const leaf = (id: number): Leaf => ({ kind: "leaf", id });

const clampRatio = (r: number) => Math.max(0.1, Math.min(0.9, r));

export function splitLeaf(
  node: Node,
  targetId: number,
  dir: Dir,
  newBranchId: number,
  newLeafId: number,
): Node {
  if (node.kind === "leaf") {
    if (node.id !== targetId) return node;
    return { kind: "branch", id: newBranchId, dir, ratio: 0.5, a: node, b: leaf(newLeafId) };
  }
  return {
    ...node,
    a: splitLeaf(node.a, targetId, dir, newBranchId, newLeafId),
    b: splitLeaf(node.b, targetId, dir, newBranchId, newLeafId),
  };
}

export function closeLeaf(node: Node, targetId: number): Node | null {
  if (node.kind === "leaf") return node.id === targetId ? null : node;
  const a = closeLeaf(node.a, targetId);
  const b = closeLeaf(node.b, targetId);
  if (a === null) return b;
  if (b === null) return a;
  if (a === node.a && b === node.b) return node;
  return { ...node, a, b };
}

export function setRatio(node: Node, branchId: number, ratio: number): Node {
  if (node.kind === "leaf") return node;
  if (node.id === branchId) return { ...node, ratio: clampRatio(ratio) };
  return {
    ...node,
    a: setRatio(node.a, branchId, ratio),
    b: setRatio(node.b, branchId, ratio),
  };
}

export function leafIds(node: Node): number[] {
  return node.kind === "leaf" ? [node.id] : [...leafIds(node.a), ...leafIds(node.b)];
}

export function nextLeaf(root: Node, current: number, dir: 1 | -1): number {
  const ids = leafIds(root);
  const i = ids.indexOf(current);
  if (i < 0) return ids[0];
  return ids[(i + dir + ids.length) % ids.length];
}

export type Rect = { x: number; y: number; w: number; h: number };
export type LeafRect = { id: number; rect: Rect };
export type DividerInfo = { branchId: number; dir: Dir; parent: Rect; ratio: number };
export type Layout = { leaves: LeafRect[]; dividers: DividerInfo[] };

const FULL: Rect = { x: 0, y: 0, w: 100, h: 100 };

export function layoutTree(node: Node, rect: Rect = FULL): Layout {
  const out: Layout = { leaves: [], dividers: [] };
  walk(node, rect, out);
  return out;
}

function walk(node: Node, rect: Rect, out: Layout): void {
  if (node.kind === "leaf") {
    out.leaves.push({ id: node.id, rect });
    return;
  }
  if (node.dir === "row") {
    const aw = rect.w * node.ratio;
    walk(node.a, { x: rect.x, y: rect.y, w: aw, h: rect.h }, out);
    walk(node.b, { x: rect.x + aw, y: rect.y, w: rect.w - aw, h: rect.h }, out);
  } else {
    const ah = rect.h * node.ratio;
    walk(node.a, { x: rect.x, y: rect.y, w: rect.w, h: ah }, out);
    walk(node.b, { x: rect.x, y: rect.y + ah, w: rect.w, h: rect.h - ah }, out);
  }
  out.dividers.push({ branchId: node.id, dir: node.dir, parent: rect, ratio: node.ratio });
}
