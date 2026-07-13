# nib — Implementation Plan

Read [CONTEXT.md](../CONTEXT.md) for terms and [docs/adr/](adr/) for the heavy
architecture decisions. This is the build plan.

**Governing principle (owner directive):** every decision optimizes for the long-term,
robust choice over the minimal one.

## Decisions (from grilling)

| # | Decision | Where |
|---|----------|-------|
| Stack | Tauri 2 + system webview + **SolidJS** + **xterm.js (WebGL)** + `portable-pty` | ADR-0001 |
| Transport | `ipc::Channel` per Session (output, raw bytes) + `invoke` (input) | ADR-0002 |
| Output | Coalesce reads with size (~64KB) + time (~4–8ms) cap | ADR-0003 |
| Lifecycle | Sessions die with Tab; restore **layout** (cwd/title); registry decoupled so a detach **daemon** stays reachable | ADR-0004 |
| Persistence | Split **config (TOML)** / **state (JSON)**, OS dirs, versioned | ADR-0005 |
| Shell | Interactive **login** shell; env `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=nib`, fix `LANG` | this doc |
| Tabs | **Keep-alive** xterm instances; hide inactive; background tabs keep rendering | this doc |
| Actions | Central **command registry + keymap** (config-driven); dispatch everything through it | this doc |
| Testing | Rust unit/integration + **vitest** + GitHub Actions CI now; **tauri-driver E2E** once there's UI flow (macOS WKWebView has no WebDriver → E2E runs in Linux CI) | this doc |

## Architecture

### Backend — `src-tauri/` (Rust)
- **Session registry**: `RwLock<HashMap<SessionId, Session>>` in Tauri state; `SessionId`
  = incrementing `u32`. Id-keyed, UI-independent (ADR-0004).
- **Commands** (`invoke`): `create_session(cols, rows, cwd?, shell?) -> SessionId`,
  `write_pty(id, bytes)`, `resize_pty(id, cols, rows)`, `close_session(id)`,
  `restore_layout() -> [TabState]`.
- **Per Session**: `portable-pty` `CommandBuilder` launches the detected login+interactive
  shell with the env above; a dedicated **reader thread** reads into the coalescing buffer
  (ADR-0003) and flushes byte batches over the Session's `ipc::Channel`; EOF → emit exit;
  `close_session` → SIGHUP/kill.
- **Shell detection**: `$SHELL` / passwd on unix; Windows `pwsh` → `powershell` → `cmd`.
- **config/state modules**: load/save TOML + JSON via Tauri path resolver; each carries a
  `version`; corrupt state → ignore → defaults (ADR-0005).

### Frontend — `src/` (Solid + TS)
- Per Session: subscribe to its `Channel`, `term.write(Uint8Array)` straight in.
- One **xterm.js Terminal per Tab**, kept alive (hidden when inactive). Addons: `fit`,
  `webgl` (canvas fallback), `web-links`, `unicode11`, `clipboard`, `search`, `serialize`.
- **Solid store**: `{ tabs: [{ id, sessionId, title, cwd }], activeTabId }`, mirrors the
  backend registry.
- **Command registry** `{ id -> handler }` + **keymap** (from config) → dispatch. Initial
  commands: `tab.new|close|next|prev`, `terminal.copy|paste|clear`, `view.search`.
- **Resize**: `ResizeObserver` on the terminal container → `FitAddon.fit()` (debounced
  ~50ms) → `invoke("resize_pty")`.
- **Layout restore**: on boot read state JSON, recreate Tabs at their cwds with fresh
  Sessions.

### Tooling
pnpm · Vite · Tauri 2 · TypeScript · **Biome** (fast lint+format) · **vitest** +
`@solidjs/testing-library` · **cargo nextest** · GitHub Actions CI (cargo test + vitest on
push).

## Build order
1. ~~**Scaffold** Tauri + Solid + Vite; empty window renders.~~ ✅ done
2. ~~**Walking skeleton**: `create_session` + reader (immediate) + `write_pty` + Channel;
   one xterm bound to one Session — type in a real shell.~~ ✅ done — `src-tauri/src/pty.rs`
   (registry + PTY commands), `src/App.tsx` (xterm + WebGL + fit + I/O). cargo check / tsc /
   vite build all green. Login shell + env + debounced resize already wired.
3. ~~Add **coalescing** buffer + **resize** flow + raw-byte output.~~ ✅ done —
   `pty.rs` reader→flusher threads coalesce (SIZE_CAP 64KB / TIME_CAP 6ms) and send raw
   `tauri::ipc::Response`; `App.tsx` reads `ArrayBuffer`. clippy clean.
4. ~~**Multi-tab**: Solid store + command registry + keymap + keep-alive terminals.~~
   ✅ done — `src/tabs.ts` (pure nav, tested), `src/terminal.ts` (reusable session +
   custom key handler), `App.tsx` (tab bar, store, keymap Cmd+T/W/Alt+←→, keep-alive
   panes). tsc/vitest(13)/build green.
5. ~~**Persistence**: config/state load+save; **layout restore** on launch.~~ ✅ done —
   `config.rs` (TOML) + `state.rs` (JSON) versioned; `cwd.rs` OSC-7 scanner tracks each
   session's cwd; tabs persist (title+cwd) + restore on launch. Verified: config.toml +
   state.json written, cwd captured via OSC 7. 10 Rust tests + 13 vitest, clippy clean.
6. ~~Polish: copy/paste, links, unicode, search.~~ ✅ done — Cmd+C copy-selection /
   Cmd+V paste via Tauri clipboard plugin; `web-links` (opens in system browser via
   opener); `unicode11` width; `search` addon + Cmd+F search bar (Enter/Shift+Enter/Esc).
   Capabilities updated. tsc/vitest(13)/build/clippy green.
7. Tests + CI grown alongside from step 2. ✅ **harness up** — `src/commands.ts` +
   `commands.test.ts` (vitest, 7 tests), `pty.rs` `shell_from_env` unit tests (cargo, 2),
   `.github/workflows/ci.yml` (frontend: tsc+vitest+build; rust: cargo test+clippy -D
   warnings). Extend as features land.

Then increments (owner-driven):
- ~~**splits/panes**~~ ✅ done — `src/panes.ts` (pure tree: split/close/ratio/nextLeaf/
  layoutTree, 10 tests) + flat keyed leaf rendering in `App.tsx` (keep-alive across splits),
  draggable dividers, Cmd+D/Shift+D split, Cmd+[ /] focus, Cmd+W close pane→tab. The full
  split tree + per-leaf cwd persist across restarts (`version: 2` state; editor leaves
  restore as terminals, since open files are transient).
- ~~**agents panel**~~ ✅ done — `src-tauri/src/agents.rs` (per-pane agent/tool detection off
  the PTY output tail).
- ~~**settings UI**~~ ✅ done — `src/Settings.tsx`, backed by the TOML config.
- ~~**themes**~~ ✅ done — `src/themes.ts`.
- Also shipped beyond the original plan: file tree explorer (`FileTree.tsx`), command palette
  (`CommandPalette.tsx`), CodeMirror editor + Markdown render (`editor.ts`, `markdown.ts`),
  git status/diff (`src-tauri/src/git.rs`), and the CI + auto-release pipeline (v0.1.0 ships a
  universal macOS DMG).

Remaining: nothing outstanding — the plan is fully built and released (v0.1.0).

Not doing:
- **Code-signing / notarization** — single-user app; Gatekeeper's first-launch prompt is
  acceptable. (The README/CHANGELOG "known issue" only matters for other people installing.)

## Verification (end-to-end)
- `cargo nextest run` (registry, coalescing, config migration, shell-detect) + `pnpm test`
  (command registry, keymap, stores with IPC mocked) — green in CI.
- `pnpm tauri dev` smoke: shell spawns with correct `PATH` (login shell), `echo`/keys work,
  `cat` a big file stays smooth (coalescing), resize reflows, open/close/switch tabs is
  instant (keep-alive), a background `ping` keeps rendering, quit+relaunch restores the tab
  layout + cwds.
