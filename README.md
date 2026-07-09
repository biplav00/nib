# nib

A from-scratch, **blazingly fast and lightweight** GUI terminal, built as a personal
daily-driver. Tauri (Rust) shell + a SolidJS webview UI, with the terminal grid rendered
by xterm.js (WebGL) and a real PTY behind every tab.

Not a fork of anything — a lean codebase owned end-to-end. Every design decision is
optimized for the **long term**, not the minimal path.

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
Bump the version in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`
(all three must agree — CI enforces it), add a `CHANGELOG.md` entry, then:
```sh
git tag v0.2.0 && git push origin v0.2.0
```
The `Release` workflow builds the universal DMG and publishes the GitHub release.

## Docs
- [CHANGELOG.md](CHANGELOG.md) — release history.
- [CONTEXT.md](CONTEXT.md) — glossary / ubiquitous language.
- [docs/PLAN.md](docs/PLAN.md) — implementation plan, architecture, build order.
- [docs/adr/](docs/adr/) — architecture decisions:
  - [0001](docs/adr/0001-tauri-solid-xterm-stack.md) — stack: Tauri + Solid + xterm.js.
  - [0002](docs/adr/0002-pty-transport-channels-bytes.md) — PTY transport: Channels + raw bytes.
  - [0003](docs/adr/0003-output-coalescing.md) — coalesce output under floods.
  - [0004](docs/adr/0004-session-lifecycle-registry.md) — session lifecycle + decoupled registry.
  - [0005](docs/adr/0005-config-state-split.md) — split config (TOML) / state (JSON).

## Status
Scaffolded and shipping. [v0.1.0](https://github.com/biplav00/nib/releases/tag/v0.1.0) is
the first tagged release: PTY-backed terminal, tabs and splits, file tree, command palette,
editor and git status. See [docs/PLAN.md](docs/PLAN.md) for what's next.

## Stack
Tauri 2 · Rust · `portable-pty` · SolidJS · TypeScript · Vite · xterm.js (WebGL) ·
CodeMirror · vitest · clippy.

## License
[MIT](LICENSE) © Biplav Subedi
