# ADR 0005 — Split user-config (TOML) from app-state (JSON), versioned

## Status
Accepted — 2026-07-06

## Context
Layout restore (ADR-0004) needs persistence, and every later feature (settings, themes,
keybindings) will reuse it. One blob is simplest but mixes hand-edited prefs with
app-managed junk and has no migration story.

## Decision
Two files, located via Tauri's path resolver (OS-correct dirs), each with a `version`
field:

- **Config** (user-owned, hand-editable) → **TOML** in the OS **config** dir: font, theme,
  shell override, keybindings, coalescing caps, etc. Commented and documented.
- **State** (app-managed) → **JSON** in the OS **data/state** dir: window geometry,
  restored Tab layout + cwds/titles.

## Consequences
- Clean separation: you edit config; the app owns state. Corruption in state degrades
  gracefully (ignore → defaults) without touching your config.
- `version` fields enable format migrations instead of breakage as features land.
- Settings/themes/keybindings all persist onto this foundation with no rework.
