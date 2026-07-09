import { describe, expect, it } from "vitest";
import {
  closeLeaf,
  layoutTree,
  leaf,
  leafIds,
  nextLeaf,
  setRatio,
  splitLeaf,
  type Node,
} from "./panes";

describe("splitLeaf", () => {
  it("turns a leaf into a branch with the original + a new leaf", () => {
    const tree = splitLeaf(leaf(1), 1, "row", 100, 2);
    expect(tree).toEqual({
      kind: "branch",
      id: 100,
      dir: "row",
      ratio: 0.5,
      a: { kind: "leaf", id: 1 },
      b: { kind: "leaf", id: 2 },
    });
  });

  it("splits a nested leaf, leaving siblings intact", () => {
    const tree = splitLeaf(leaf(1), 1, "row", 100, 2);
    const nested = splitLeaf(tree, 2, "col", 101, 3);
    expect(leafIds(nested)).toEqual([1, 2, 3]);
  });
});

describe("closeLeaf", () => {
  it("collapses the parent branch to the sibling", () => {
    const tree = splitLeaf(leaf(1), 1, "row", 100, 2);
    expect(closeLeaf(tree, 2)).toEqual(leaf(1));
  });

  it("returns null when the last leaf is closed", () => {
    expect(closeLeaf(leaf(1), 1)).toBeNull();
  });

  it("keeps the tree shape when closing a deep leaf", () => {
    let tree: Node = splitLeaf(leaf(1), 1, "row", 100, 2);
    tree = splitLeaf(tree, 2, "col", 101, 3);
    expect(leafIds(closeLeaf(tree, 3)!)).toEqual([1, 2]);
  });
});

describe("nextLeaf", () => {
  it("cycles through leaf ids in both directions", () => {
    let tree: Node = splitLeaf(leaf(1), 1, "row", 100, 2);
    tree = splitLeaf(tree, 2, "row", 101, 3); // ids [1,2,3]
    expect(nextLeaf(tree, 1, 1)).toBe(2);
    expect(nextLeaf(tree, 3, 1)).toBe(1); // wrap
    expect(nextLeaf(tree, 1, -1)).toBe(3); // wrap back
  });
});

describe("setRatio", () => {
  it("updates and clamps a branch ratio", () => {
    const tree = splitLeaf(leaf(1), 1, "row", 100, 2);
    expect((setRatio(tree, 100, 0.75) as any).ratio).toBe(0.75);
    expect((setRatio(tree, 100, 2) as any).ratio).toBe(0.9); // clamped
    expect((setRatio(tree, 100, -1) as any).ratio).toBe(0.1);
  });
});

describe("layoutTree", () => {
  it("places a single leaf full-screen", () => {
    expect(layoutTree(leaf(1)).leaves).toEqual([
      { id: 1, rect: { x: 0, y: 0, w: 100, h: 100 } },
    ]);
  });

  it("splits a row into left/right halves with a divider", () => {
    const tree = splitLeaf(leaf(1), 1, "row", 100, 2);
    const { leaves, dividers } = layoutTree(tree);
    expect(leaves).toEqual([
      { id: 1, rect: { x: 0, y: 0, w: 50, h: 100 } },
      { id: 2, rect: { x: 50, y: 0, w: 50, h: 100 } },
    ]);
    expect(dividers).toHaveLength(1);
    expect(dividers[0]).toMatchObject({ branchId: 100, dir: "row", ratio: 0.5 });
  });

  it("splits a col into top/bottom halves", () => {
    const tree = splitLeaf(leaf(1), 1, "col", 100, 2);
    const rects = layoutTree(tree).leaves.map((l) => l.rect);
    expect(rects).toEqual([
      { x: 0, y: 0, w: 100, h: 50 },
      { x: 0, y: 50, w: 100, h: 50 },
    ]);
  });
});
