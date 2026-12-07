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
  return "modified";
};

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
