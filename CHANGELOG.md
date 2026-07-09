# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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

[Unreleased]: https://github.com/biplav00/nib/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/biplav00/nib/releases/tag/v0.1.0
