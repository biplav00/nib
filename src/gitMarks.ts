//! Git status shapes (mirror git::GitStatus in Rust) and the explorer's per-row decoration lookup.

// Git state (backend git::GitStatus). `x`/`y` are porcelain index/worktree status codes.
export type GitFile = { path: string; rel: string; x: string; y: string };
export type GitStatus = {
  branch: string | null;
  detached: boolean;
  ahead: number;
  behind: number;
  root: string | null;
  files: GitFile[];
};
export type GitMark = "modified" | "added" | "untracked" | "deleted" | "dir";

const markOf = (f: GitFile): GitMark => {
  const c = f.x === " " ? f.y : f.x;
  if (c === "?" || f.y === "?") return "untracked";
  if (c === "A") return "added";
  if (c === "D" || f.y === "D") return "deleted";
  return "modified"; // M, R, C, U, …
};

/**
 * Index a git status once, for O(1) lookups per explorer row: a file's own mark, or "dir" for a
 * folder that contains changes. Scanning the file list per row was rows × files on every render,
 * which crawls in a repo with thousands of untracked files. Exact absolute-path match.
 * shortcut: misses under symlinked repo roots; canonicalize paths if that ever bites.
 */
export function indexGitMarks(g: GitStatus | null): (path: string, isDir: boolean) => GitMark | undefined {
  const files = new Map<string, GitMark>();
  const dirs = new Set<string>();
  for (const f of g?.files ?? []) {
    const p = f.path.replace(/\/+$/, "");
    files.set(p, markOf(f));
    for (let i = p.lastIndexOf("/"); i > 0; i = p.lastIndexOf("/", i - 1)) dirs.add(p.slice(0, i));
  }
  return (path, isDir) => {
    const clean = path.replace(/\/+$/, "");
    return isDir ? (dirs.has(clean) ? "dir" : undefined) : files.get(clean);
  };
}
