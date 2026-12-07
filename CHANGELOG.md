# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.1](https://github.com/biplav00/nib/compare/v0.2.0...v0.2.1) (2026-12-07)


### Bug Fixes

* **deps:** align tauri js packages and run tauri build in ci ([15a69e1](https://github.com/biplav00/nib/commit/15a69e1175996c7140550b366f2e41ab7d243053))
* **deps:** bump tauri js packages to 2.13 to match the rust crate ([e9d83f2](https://github.com/biplav00/nib/commit/e9d83f2c97d40389d0230ac9526eb5266bafa998))

## [0.2.0](https://github.com/biplav00/nib/compare/v0.1.5...v0.2.0) (2026-12-07)


### Features

* **updater:** check github releases for updates and install in-app ([8eafc84](https://github.com/biplav00/nib/commit/8eafc847862e522027bc8e0ef8624e3ca1ef953c))
* **updater:** check github releases for updates and install in-app ([b9306cb](https://github.com/biplav00/nib/commit/b9306cbbbaba529efa23840a8be24c8ffb44b67a))

## [0.1.5](https://github.com/biplav00/nib/compare/v0.1.4...v0.1.5) (2026-12-06)


### Bug Fixes

* **app:** explain failed panes, persist profiles, split out app modules ([9b27a7a](https://github.com/biplav00/nib/commit/9b27a7a3c5d67002da2931939f191798cd19d274))
* **editor:** refuse to overwrite files changed on disk, keep crlf ([3016f82](https://github.com/biplav00/nib/commit/3016f826f9c46b9d7d4a5b1e0faa66173f485150))
* **git:** ignore diff.external in the gutter and reuse fs path helpers ([48feb11](https://github.com/biplav00/nib/commit/48feb1128c3d867f734b95c747de07796341cd40))
* let the pdf viewer open files outside the home folder ([03b320b](https://github.com/biplav00/nib/commit/03b320b34d7dd4000a01400669c49bcc75c801ae))
* **pty:** signal shell exit to the frontend and accept raw input bytes ([a16468e](https://github.com/biplav00/nib/commit/a16468e59d21a7c276bb817c10c2940ab7c3a641))
* resolve the 16 audit issues and add multi-project mockups ([0c5ccf3](https://github.com/biplav00/nib/commit/0c5ccf3f2a3ad6c6ee16e2cbd27fc518b75f3bf2))
* **state:** write state.json atomically so a crash can't lose tabs ([7a03bfc](https://github.com/biplav00/nib/commit/7a03bfc9158ac29cbfd4ad6e8ea03482951d9d4d))
* **terminal:** show shell exit, restart on enter, clean up failed starts ([bf08eea](https://github.com/biplav00/nib/commit/bf08eeabd491c3cc08003d783d418d5e342ba51d))

## [0.1.4] - 2026-07-16

**0.1.3's terminal "fix" was wrong and is reverted.** It claimed to fix garbled TUI output; it
fixed nothing and broke emoji instead. Take this update if you took 0.1.3.

### Fixed
- **Reverted 0.1.3's Unicode 11 removal.** 0.1.3 claimed nib's Unicode 11 character widths
  disagreed with the `wcwidth` used by the programs nib runs, drifting ambiguous-width glyphs
  (`›`, `•`, box-drawing) and smearing TUI output. That mechanism does not exist. Measured
  against xterm's default (V6) tables, the two agree on **every** non-emoji codepoint — `›`,
  `•`, box-drawing and braille are width 1 in both — and differ only on emoji presentation
  (`😀` is 1 under V6, 2 under V11). So 0.1.3 fixed nothing and regressed emoji: they advanced
  one column where the program that printed them advanced two. Unicode 11 is restored, and
  **the garbled-output bug it claimed to fix is still open** — see Known issues.
- **A pane that lost its GPU context never got it back.** The webview caps live WebGL contexts
  (~16) and force-loses the oldest when a new terminal pushes past it — and "oldest" is the tab
  you live in, not the throwaway you just opened. nib dropped that pane to the (slower) DOM
  renderer permanently, even once it was on screen again, with no sign anything had changed.
  A pane now takes a GPU context back when it's next shown, so the cap behaves like an LRU over
  the panes you're actually looking at.

### Removed
- Dead code in terminal startup that re-assigned the font "to force a cell remeasure". xterm
  only fires an option-change when the value actually changes, so writing back the value it
  already had did nothing.

### Known issues
- **Garbled output in some full-screen TUI programs is still unfixed** (seen with Playwright's
  reporter: text spread across the pane with letters dropped, surviving a resize). 0.1.3's
  diagnosis was wrong; the cause is not yet established.
- The app is **not code-signed or notarized**. macOS Gatekeeper blocks it on first
  launch; open it once via right-click → Open. See [README](README.md#install).

## [0.1.3] - 2026-07-16

**Terminal output stopped garbling itself.** TUI programs — test reporters especially — drew
their text smeared across the pane with letters missing. Also: nib has an icon of its own, and
agent statuses stop lying to you.

### Fixed
- **TUI output smeared and dropped letters.** nib measured character widths with Unicode 11
  tables, while the shell, prompts, and CLIs it runs measure with the OS's `wcwidth` (older
  tables). The two disagreed about ambiguous-width glyphs (`›`, `•`, box-drawing), so every
  character after one drifted, and each in-place redraw overwrote the wrong cells — a
  Playwright reporter rendered `HOME_LOAN` as `HOM_L N`. nib now uses the same width tables
  the programs it runs assume. Emoji and CJK may shift a column as a result; that trade
  favours the output you actually read.
- **An agent whose spinner animates only in the window title read as "idle".** Claude Code
  advertises a running turn in the OSC title while printing nothing to the buffer, and nib
  discarded the title — so a long, silent turn looked like your move, and (with notifications
  on) nudged you about an agent that never wanted you. The title is now read as a working
  signal.
- **A working agent could flash to "idle" and back.** One poll where the agent's working
  signal fell outside the sampled output window was enough to flip its row. A Working→Idle
  change now has to persist for a second poll before the panel shows it.

### Changed
- nib has its own icon — a fountain-pen nib — instead of the default Tauri placeholder.
- The agents panel drops each agent's last output line, and shows how long it has held its
  status beside the working directory instead.

### Known issues
- The app is **not code-signed or notarized**. macOS Gatekeeper blocks it on first
  launch; open it once via right-click → Open. See [README](README.md#install).

## [0.1.2] - 2026-07-14

**Your files are safe now.** A whole-codebase review found four ways nib could silently lose
or corrupt work you were editing. If you use the editor at all, take this update.

### Fixed — data loss
- **A failed save destroyed the file it was saving.** Writes truncated the target *before*
  writing, so a save interrupted by a full disk, a crash, or power loss left the file empty
  or half-written with the old content gone — and silently, with no error shown. Saves are
  now atomic: written to a temp file, flushed to disk, then renamed over the target, so the
  file always holds either the old bytes or the new ones. `settings.json` is written the
  same way.
- **Editing a non-UTF-8 file corrupted it.** A Latin-1/CP1252 file — an exported CSV, older
  source with accented comments — opened as ordinary editable text, but every non-ASCII byte
  had already been replaced with `�`. Saving wrote that back over the original, mangling the
  whole file, not just the line you touched (a bare Cmd+S with no edits at all was enough).
  Such files now open read-only, so a save cannot reach them.
- **Cmd+Q threw away unsaved changes without asking.** The unsaved-changes prompt guarded
  closing a pane or a tab, but nothing guarded quitting the app or clicking the window's
  close button. Both now prompt.
- **A keystroke typed while a save was in flight was silently discarded.** The editor marked
  the buffer clean as soon as the write finished, so a character landing during the write
  looked saved, and closing the pane dropped it with no prompt.

### Fixed — other
- A typo in a hand-edited `settings.json` silently reset the running app to defaults, and
  saving from the Settings dialog then overwrote your file — losing your keybindings and
  profiles. A parse error now leaves the running config alone, and a corrupt file is backed
  up to `settings.json.bak` before the app falls back to defaults.
- Renaming a tab no longer lets shortcuts through to the app underneath: Cmd+V pasted the
  clipboard into the shell, and Cmd+W closed the pane out from under the rename box.
- Opening a second file while an editor pane was still loading left the previous file's
  contents on screen under the new file's name.
- Markdown preview rendered each source line as its own paragraph, so hard-wrapped
  paragraphs came out as fragments.
- Markdown preview applied emphasis inside inline code, so `` `nib_<version>_universal.dmg` ``
  lost its underscores.
- The command palette took the keyboard and never gave it back — after closing it, typing did
  nothing until you clicked a pane.
- The editor header overlapped its own text in a narrow pane, drawing the "Preview" button on
  top of the language label.

## [0.1.1] - 2026-07-14

Correctness and performance. One feature in the app had never worked at all, and the
output path could be made to exhaust memory by `cat`ting a large file.

### Fixed
- **The editor's change gutter never rendered a marker.** The per-file diff passed a *file*
  path to `git -C`, which requires a directory, so git failed and every call returned an
  empty result. It has been broken since the gutter was written.
- **`cat`ting a large file grew memory without limit.** Nothing bounded how much output
  could be queued to the UI, and xterm.js silently discards anything past its own 50MB
  watermark, so the screen corrupted too. Output is now acked as it is parsed, and a
  backlog stops the terminal draining the PTY — which lets the kernel throttle the writing
  process, as it does for any other terminal.
- **Keystrokes could reach the shell out of order.** Input is now queued to one writer
  thread per session, so it is delivered in the order it was typed and a paste into a busy
  process can no longer block the app.
- **A blocking `git status` froze every pane** while it ran, along with file reads, writes
  and directory listings. They no longer run on the UI thread.
- **The agents panel showed mangled text** (`Entertoconfirm·Esctocancel`, box-drawing
  fragments). Agent CLIs position text with cursor movement rather than printing spaces or
  newlines; that motion is now rendered as the whitespace it stands for, and non-ASCII is
  decoded as UTF-8 instead of Latin-1.
- **An agent stayed `blocked` after you answered it.** Confirmation prompts were matched
  against the whole output buffer, so an answered prompt kept matching until it scrolled
  away. Matching is now scoped to what is currently on screen.
- **An agent thinking silently was reported as idle.** Silence is not evidence that a turn
  has finished — an agent waiting on a slow API call prints nothing. Its own "esc to
  interrupt" now outranks quiet time.

### Added
- The WebGL renderer can be turned off (Settings → Terminal) for GPU/driver combinations
  where it flickers or renders wrong; the DOM renderer is slower but works everywhere. An
  evicted WebGL context now falls back automatically instead of leaving a pane blank.

### Changed
- Releases are now cut automatically on merge to `main` when the manifest version is
  bumped, instead of by pushing a tag by hand. The `## [<version>]` section of this file
  is used as the release notes.

## [0.1.0] - 2026-07-09

First tagged release. Universal macOS DMG, built and published from CI.

### Added
- Terminal sessions on a real PTY, rendered by xterm.js with the WebGL renderer.
- Tabs and split panes.
- File tree explorer with per-filetype icons.
- Command palette.
- Settings UI, backed by a TOML config file.
- Editor for opening files, using CodeMirror, with Markdown rendering.
- Git integration: working-tree status and per-file diffs.
- Persisted window/session state across restarts.
- Release workflow producing a universal (arm64 + x86_64) `.dmg` and `.app.tar.gz`.

### Known issues
- The app is **not code-signed or notarized**. macOS Gatekeeper blocks it on first
  launch; open it once via right-click → Open. See [README](README.md#install).

[0.1.4]: https://github.com/biplav00/nib/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/biplav00/nib/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/biplav00/nib/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/biplav00/nib/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/biplav00/nib/releases/tag/v0.1.0
