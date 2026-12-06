# nib

A from-scratch, **blazingly fast and lightweight** GUI terminal, built as a personal
daily-driver. Tauri (Rust) shell + a SolidJS webview UI, with the terminal grid rendered
by xterm.js (WebGL) and a real PTY behind every tab.

Not a fork of anything — a lean codebase owned end-to-end. Every design decision is
optimized for the **long term**, not the minimal path.

## Features

Full details in the **[handbook](docs/HANDBOOK.md)**.

**Terminal** — a real PTY behind every pane running an interactive login shell, rendered by
xterm.js on the GPU. Output is coalesced and flow-controlled, so `cat`ting a huge file stays
smooth instead of eating memory. URLs are clickable, and so are **file paths in output** —
click `src/App.tsx` in a stack trace and it opens in the editor. Proper Unicode widths,
copy/paste, and find-in-scrollback. The WebGL renderer can be turned off (Settings → Terminal)
if a GPU/driver combination misbehaves; the DOM renderer is slower but works everywhere.

**Tabs and splits** — `Cmd+T` for a tab, `Cmd+D` / `Cmd+Shift+D` to split right or down,
`Cmd+[` / `Cmd+]` to move between panes, draggable dividers. The full split tree and each
pane's working directory are restored on launch.

**Broadcast** (`Cmd+Shift+B`) — mirror your keystrokes into every pane of the current tab.
Type a command once and all the splits run it: the same command against three checkouts,
`cd` four panes at once, Ctrl-C a row of stuck processes. The status bar shows
`((•)) broadcast` while it's on — it's a foot-gun if you forget, since one `rm -rf` becomes
one per pane.

**Agents panel** (`Cmd+B`) — nib watches each pane's foreground process, recognises agent
CLIs (`claude`, `codex`, `aider`, `gemini`, …) and reports each as **working**, **idle**,
**blocked** (sitting on a confirmation prompt) or **done**, with a "needs you" count. The
point is to park long-running agents in panes and see at a glance which one is waiting on
you.

**File explorer** (`Cmd+E`) — tree rooted at the active pane's cwd, with git status badges.

**Editor** — open a file from the explorer or by clicking a path in terminal output; it opens
as a pane beside your terminal, not a modal. CodeMirror with syntax highlighting, `Cmd+S` to
save, a dirty guard, external-change detection (reloads silently when clean, warns when you'd
overwrite), read-only for binary/oversized files, and a **git change gutter** marking
added/modified/deleted lines against `HEAD`.

**Markdown preview** — a Preview toggle on `.md` files, rendering the live buffer. No
dependencies; escapes-first, so a hostile `.md` can't inject anything into the app.

**PDF viewer** — open a `.pdf` and it renders in a pane via the webview's native engine.

**Git** — branch, ahead/behind and the changed-file list in the status bar, per-file badges in
the explorer, and the editor gutter. Refreshes when files change from inside a pane too.

**Command palette** (`Cmd+K`), **find** (`Cmd+F`), and **settings** (`Cmd+,`) — theme (5
built in), font, shell override, and named shell profiles. Everything is also editable in
`settings.json`, which nib watches and **hot-reloads** — no restart. Keybindings are
remappable there too.

### Shortcuts

| | | | |
|---|---|---|---|
| `Cmd+T` | New tab | `Cmd+D` | Split right |
| `Cmd+Shift+W` | Close tab | `Cmd+Shift+D` | Split down |
| `Cmd+Alt+←/→` | Prev / next tab | `Cmd+W` | Close pane |
| `Cmd+K` | Command palette | `Cmd+[` / `Cmd+]` | Prev / next pane |
| `Cmd+F` | Find | `Cmd+Shift+B` | Broadcast to panes |
| `Cmd+E` | File explorer | `Cmd+B` | Agents panel |
| `Cmd+S` | Save file | `Cmd+,` | Settings |

## Install
Grab `nib_<version>_universal.dmg` from the [latest release](https://github.com/biplav00/nib/releases/latest),
open it, drag **nib** to Applications.

The app is not code-signed or notarized, so Gatekeeper blocks it the first time. Open it
once with **right-click → Open** and confirm; macOS remembers the choice afterwards.

## Develop
```sh
pnpm install
pnpm tauri dev     # run the app
pnpm test          # frontend tests (vitest)
pnpm exec tsc --noEmit
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
```

## Releasing
Versions are worked out from [Conventional Commits](https://www.conventionalcommits.org/) by
[release-please](https://github.com/googleapis/release-please) — you never bump a version or
push a tag by hand.

1. Merge PRs to `main` with conventional titles: `fix:` bumps the patch version, `feat:` the
   minor; before 1.0 a breaking change (`feat!:`) also bumps the minor.
2. release-please keeps a `chore(main): release X.Y.Z` PR open that bumps `package.json`,
   `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `Cargo.lock`, and adds the
   [CHANGELOG.md](CHANGELOG.md) entry. Edit the changelog in that PR if you want prose.
3. Merge it. The `Release` workflow tags `vX.Y.Z`, publishes the GitHub release, runs the
   checks and attaches the universal DMG.

## Docs
- [docs/HANDBOOK.md](docs/HANDBOOK.md) — the user guide: every feature, settings.json reference, troubleshooting.
- [CHANGELOG.md](CHANGELOG.md) — release history.
- [CONTEXT.md](CONTEXT.md) — glossary / ubiquitous language.
- [docs/PLAN.md](docs/PLAN.md) — implementation plan, architecture, build order.
- [docs/adr/](docs/adr/) — architecture decisions:
  - [0001](docs/adr/0001-tauri-solid-xterm-stack.md) — stack: Tauri + Solid + xterm.js.
  - [0002](docs/adr/0002-pty-transport-channels-bytes.md) — PTY transport: Channels + raw bytes.
  - [0003](docs/adr/0003-output-coalescing.md) — coalesce output under floods.
  - [0004](docs/adr/0004-session-lifecycle-registry.md) — session lifecycle + decoupled registry.
  - [0005](docs/adr/0005-config-state-split.md) — split config / state (`settings.json` + `state.json`).

## Status
Shipping and in daily use. [v0.1.1](https://github.com/biplav00/nib/releases/latest) is the
current release. Everything in the original plan is built; see
[docs/PLAN.md](docs/PLAN.md).

Known limits, deliberately: the app isn't code-signed (see Install), the Markdown preview
covers the common 90% but not tables or nested lists, and agent detection reads each tool's
own output — the working/blocked patterns are validated against Claude Code, so other agent
CLIs fall back to a quiet-time heuristic until their prompts are added to the tables in
`src-tauri/src/agents.rs`.

## Stack
Tauri 2 · Rust · `portable-pty` · SolidJS · TypeScript · Vite · xterm.js (WebGL) ·
CodeMirror · vitest · clippy.

## License
[MIT](LICENSE) © Biplav Subedi
