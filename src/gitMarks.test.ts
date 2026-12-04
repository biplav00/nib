import { describe, expect, it } from "vitest";
import { indexGitMarks, type GitFile } from "./gitMarks";

const f = (rel: string, x: string, y: string): GitFile => ({ path: `/repo/${rel}`, rel, x, y });
const status = (files: GitFile[]) => ({ branch: "main", detached: false, ahead: 0, behind: 0, root: "/repo", files });

describe("indexGitMarks", () => {
  const mark = indexGitMarks(
    status([f("src/a.ts", "M", " "), f("src/new.ts", "?", "?"), f("docs/x.md", "A", " "), f("old.txt", " ", "D")]),
  );

  it("marks files by their status", () => {
    expect(mark("/repo/src/a.ts", false)).toBe("modified");
    expect(mark("/repo/src/new.ts", false)).toBe("untracked");
    expect(mark("/repo/docs/x.md", false)).toBe("added");
    expect(mark("/repo/old.txt", false)).toBe("deleted");
    expect(mark("/repo/clean.ts", false)).toBeUndefined();
  });

  it("marks every ancestor folder of a change, and only those", () => {
    expect(mark("/repo/src", true)).toBe("dir");
    expect(mark("/repo/src/", true)).toBe("dir"); // trailing slash tolerated
    expect(mark("/repo", true)).toBe("dir");
    expect(mark("/repo/lib", true)).toBeUndefined();
    expect(mark("/repo/sr", true)).toBeUndefined(); // a name prefix is not an ancestor
  });

  it("returns nothing for no repo", () => {
    expect(indexGitMarks(null)("/repo/src/a.ts", false)).toBeUndefined();
  });
});
