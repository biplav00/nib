import { describe, expect, it } from "vitest";
import { createStore, unwrap } from "solid-js/store";
import { closeLeaf, leaf, leafIds, splitLeaf, type Node } from "./panes";

const snapshot = (root: Node): Node => structuredClone(unwrap(root));
const acyclic = (n: unknown) => expect(() => JSON.stringify(n)).not.toThrow();

describe("pane tree ↔ Solid store", () => {
  it("survives repeated splits without building a cyclic store", () => {
    const [s, set] = createStore<{ root: Node }>({ root: leaf(1) });

    set("root", splitLeaf(snapshot(s.root), 1, "row", 2, 3));
    acyclic(unwrap(s.root));
    expect(leafIds(s.root)).toEqual([1, 3]);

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
