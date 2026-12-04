# Known issues

**Status (2026-12-04): all 16 fixed in the working tree, not yet committed.** Checked by
`cargo test` (58), `cargo clippy -D warnings`, `tsc --noEmit`, `pnpm test` (43, including new
`diskSync` and `gitMarks` tests) and `pnpm build`. Not yet checked in the running app:
- 4: the "shell exited" signal is an empty message on the output channel; confirm Tauri delivers
  a zero-byte `ArrayBuffer` (type `exit` in a pane, expect the "[Process exited…]" line, ↵ restarts).
- 1: open a file, let an agent edit it, Cmd+S: first press refuses and shows "changed on disk",
  a second press overwrites.
- 10: the split moved config/keymap (`appConfig.ts`), git marks (`gitMarks.ts`) and the layout
  shape (`persist.ts`) out of `App.tsx`; `mountLeaf`'s editor/PDF DOM is still inline.

From a repo audit on 2026-12-04 (v0.1.4). Numbered so they can be referenced ("fix 2 and 5").
Not audited: the JSX render half of `src/App.tsx` (L1140+), `Settings.tsx`, `CommandPalette.tsx`,
`themes.ts`, CSS, `release.yml`. Tests and the app were not run; 2 and 8 come from documented
CodeMirror/git behaviour, not a reproduction.

## Must fix

### 1. Saving can overwrite an agent's edits — `src/editor.ts` (`save()`, `onWindowFocus`)
- **What:** The editor checks whether the file changed on disk only when the window regains focus.
- **Problem:** An agent editing the file in the next pane never makes the window lose focus, so the
  editor keeps stale text and Cmd+S silently overwrites the agent's changes.
- **Fix:** In `save()`, `read_file` first and compare with `loaded`; if different, call
  `onExternalChange({ reloaded: false })` and refuse; a second Cmd+S overwrites on purpose. Also run
  `reload()` for clean editors on the existing 1.2s poll.
- **If skipped:** Silent data loss in the app's core workflow.

### 2. CRLF files are converted to LF on save — `src/editor.ts` (`EditorState.create`, `setFile`)
- **What:** CodeMirror splits on `\r\n` but joins lines with `\n` by default.
- **Problem:** Editing one character in a CRLF file rewrites every line.
- **Fix:** When the content contains `\r\n`, add `EditorState.lineSeparator.of("\r\n")` (via a
  compartment so `setFile` can change it).
- **If skipped:** Whole-file diffs in CRLF repos.

### 3. A pane that fails to open stays blank with no error — `src/App.tsx` `mountLeaf` (L1005, L1073; called from L1365)
- **What:** `mountLeaf`'s promise is never caught.
- **Problem:** A typo in `shell` (settings or a profile) makes `create_session` fail; clicking a
  directory path makes `read_file` fail. Either way the pane is blank, and the xterm instance and
  mount token leak.
- **Fix:** try/catch around both awaits; on failure clear the token and write the error into `el`.
- **If skipped:** One settings typo makes every new tab blank with no clue why.

## Should fix

### 4. When the shell exits, the pane stays dead — `src-tauri/src/pty.rs` (L285–341), `src/terminal.ts`
- **What:** The backend's reader and flusher threads stop when the shell exits.
- **Problem:** The frontend is never told. After `exit` the pane is frozen and the session stays in
  the registry until Cmd+W.
- **Fix:** Emit a `session-exited` event (or a final empty message) when the flusher ends; the
  frontend closes the pane or prints `[process exited]`.
- **If skipped:** Every `exit` leaves a pane to clean up by hand.

### 5. Quitting drops the last seconds of layout changes — `src/App.tsx` `requestAppClose` (L364–370)
- **What:** Layout is saved every 5s, or 400ms after a change.
- **Problem:** Close a tab and Cmd+Q right away → the tab is back on next launch; recent `cd`s too.
- **Fix:** `async () => { await persist(); await getCurrentWindow().destroy(); }`.
- **If skipped:** Restored layouts are sometimes stale.

### 6. Profile tabs and renamed tabs aren't restored — `src/App.tsx` (`PersistLeaf`/`PersistTab`, `persist`, `restoreTab`)
- **What:** Each saved pane stores only `{ id, cwd }`.
- **Problem:** A profile tab reopens with the default shell under the profile's title; manual tab
  names are lost.
- **Fix:** Persist `shell`/`args` per leaf and `renamed` per tab; restore into `leafShell`,
  `leafArgs`, `setRenamed`.
- **If skipped:** Profiles only last one session.

### 7. `state.json` is written non-atomically — `src-tauri/src/state.rs:39`
- **What:** The layout is saved with `fs::write` (truncate, then write).
- **Problem:** A crash mid-write leaves broken JSON; next launch loads null and all tabs are gone.
- **Fix:** `let _ = crate::fs::write_atomic(&path, text.as_bytes());`
- **If skipped:** Rarely, the whole workspace layout is lost.

### 8. Git gutter is blank when `diff.external` is set — `src-tauri/src/git.rs:771`
- **What:** The gutter parses hunk headers from `git diff -U0`.
- **Problem:** With an external diff tool configured (common difftastic setup) git prints that
  tool's output instead, so the gutter is empty.
- **Fix:** Add `"--no-ext-diff"` to the args.
- **If skipped:** The gutter silently does nothing for those users.

### 9. A failed file swap leaves the wrong name on the editor — `src/App.tsx` `swapEditorFile` (L536–542)
- **What:** The header name and `leafKind` are updated before `setFile` runs.
- **Problem:** If `read_file` fails (directory, deleted file), the header shows the new name over
  the old file's text.
- **Fix:** Await `setFile` first; update name/kind/preview only on success.
- **If skipped:** Misleading header; easy to edit the wrong file.

### 10. `App.tsx` is 1,726 lines doing about six jobs — `src/App.tsx`
- **What:** Tabs/panes, persistence, cwd and git polling, agents panel, pane mounting (hand-built
  editor/PDF DOM), keybindings and all JSX in one component.
- **Problem:** Issues 3, 5, 6 and 9 sit where these jobs meet, and none of it is testable alone.
- **Fix:** Move persistence (`persist`/`restoreTab`), polling (`pollCwds`/`pollGit`) and the
  editor/PDF mount DOM into their own modules, following the `panes.ts` pattern. No stack change.
- **If skipped:** Each new feature gets riskier to add.

### 11. Three copies of path/home helpers — `fs.rs:33–51`, `git.rs:575–592`, `pty.rs:158`
- **What:** `expand_path` and `home_dir` are duplicated.
- **Problem:** The copies already differ (`git.rs` falls back to the raw path without HOME, `fs.rs`
  returns an error).
- **Fix:** Make the `fs.rs` versions `pub(crate)` and delete the others (~25 lines).
- **If skipped:** A fix to one copy misses the rest.

### 12. No test for editor save/reload rules — `src/editor.ts`
- **What:** Dirty tracking, conflict detection and read-only handling protect user files.
- **Problem:** Nothing fails if they break (issue 1 shows they can).
- **Fix:** After 1, one vitest with `invoke` mocked: "disk changed since load → first save refuses".
- **If skipped:** The data-loss bug can return unnoticed.

## Nice to have

13. **Binary input from xterm is dropped** — `src/terminal.ts`: `term.onBinary` isn't wired and
    `write_pty` takes a `String`, so legacy-encoded mouse reports past column 95 are lost. Wire
    `onBinary` and send bytes.
14. **PDFs outside `$HOME` don't render** — `tauri.conf.json` `assetProtocol.scope` is `$HOME/**`.
    Widening it costs no security, since `read_file` already reads any path.
15. **Git badges get slow in big repos** — `src/App.tsx` `gitMark` (L317–332) scans the whole file
    list per explorer row. Build a `Map` path → status once per git update.
16. **Stale module comments** — `pty.rs:5–6` says coalescing "lands in the next build step";
    `agents.rs:4` says status heuristics "come in a later slice". Both already exist; delete them.
