# Context — nib glossary

Ubiquitous language for nib. Glossary only — no implementation details.
(Building; terms are added as they crystallize during design.)

## Terms

- **nib** — a from-scratch, lightweight, fast GUI terminal emulator built as a
  personal daily-driver. Tauri (Rust) shell + a webview UI; the terminal grid is
  rendered by xterm.js; the OS shell runs behind a real PTY.

- **Terminal** — the xterm.js-rendered view of one running shell. What the user sees and
  types into.

- **Session** — one running shell process behind a PTY, owned by the Rust backend and
  identified by a stable id. A Terminal is the frontend view of a Session.

- **PTY** (pseudo-terminal) — the OS device pair that connects the shell process to
  nib, carrying the shell's output out and the user's keystrokes in. Provided by the
  `portable-pty` Rust crate.

- **Tab** — one Terminal + its Session, shown as a switchable tab in the UI. v1 has many
  tabs; each tab *views* exactly one Session. (Splits/panes come later.)

- **Session registry** — the backend layer that owns all live Sessions, keyed by a stable
  Session id, independent of the Tab UI. The UI is a viewer of the registry, not its
  owner — this decoupling is what keeps a future detach/reattach daemon possible.

- **Layout** — the persisted set of open Tabs with each one's cwd and title. Restored on
  next launch by reopening the same Tabs (with fresh Sessions), not by keeping processes
  alive. Distinct from **detach/reattach** (keeping Sessions running without the UI),
  which is deferred.
