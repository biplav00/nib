import { describe, expect, it } from "vitest";
import { createStore, unwrap } from "solid-js/store";
import { closeLeaf, leaf, leafIds, splitLeaf, type Node } from "./panes";

// Regression: the pure tree ops reuse node references for unchanged subtrees. Writing such
// a tree straight back into a Solid store makes setState MERGE it into the existing backing
// object in place, and a reused child ends up pointing at the object being written
// (root.a === root) → a self-cycle that makes layout recursion blow the stack. App guards
// this by snapshotting (structuredClone(unwrap(root))) before every tree op. These tests
// fail (cyclic-structure error / stack overflow) without that snapshot.
const snapshot = (root: Node): Node => structuredClone(unwrap(root));
const acyclic = (n: unknown) => expect(() => JSON.stringify(n)).not.toThrow();

describe("pane tree ↔ Solid store", () => {
  it("survives repeated splits without building a cyclic store", () => {
    const [s, set] = createStore<{ root: Node }>({ root: leaf(1) });

    set("root", splitLeaf(snapshot(s.root), 1, "row", 2, 3));
    acyclic(unwrap(s.root));
    expect(leafIds(s.root)).toEqual([1, 3]);

    // The split that previously threw "cannot serialize cyclic structures".
    set("root", splitLeaf(snapshot(s.root), 3, "col", 4, 5));
    acyclic(unwrap(s.root));
    expect(leafIds(s.root)).toEqual([1, 3, 5]);
  });

  it("survives close after split", () => {
    const [s, set] = createStore<{ root: Node }>({ root: leaf(1) });
    set("root", splitLeaf(snapshot(s.root), 1, "row", 2, 3));
    const next = closeLeaf(snapshot(s.root), 3);
    set("root", next as Node);
    acyclic(unwrap(s.root));
    expect(leafIds(s.root)).toEqual([1]);
  });
});
