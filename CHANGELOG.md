# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed
- Markdown preview joined hard-wrapped paragraphs incorrectly: each source line became its
  own paragraph, so every wrapped paragraph rendered as fragments.
- Markdown preview applied emphasis inside inline code, so `` `nib_<version>_universal.dmg` ``
  lost its underscores and rendered as *nib&lt;version&gt;universal.dmg*.
- The editor header overlapped its own text in a narrow pane — the "Preview" button drew on
  top of the language label, because the left group could collapse while its buttons could
  not. The file metadata now yields instead of the controls.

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

[Unreleased]: https://github.com/biplav00/nib/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/biplav00/nib/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/biplav00/nib/releases/tag/v0.1.0
