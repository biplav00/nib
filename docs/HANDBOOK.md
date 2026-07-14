# nib handbook

Everything nib does, and how to drive it. If you want the short version, the
[README](../README.md) has a feature summary and a shortcut table.

- [Getting started](#getting-started)
- [The window](#the-window)
- [Terminal](#terminal)
- [Tabs](#tabs)
- [Panes and splits](#panes-and-splits)
- [Broadcast](#broadcast)
- [Agents panel](#agents-panel)
- [File explorer](#file-explorer)
- [Editor](#editor)
- [Markdown preview](#markdown-preview)
- [PDF viewer](#pdf-viewer)
- [Git](#git)
- [Command palette](#command-palette)
- [Find](#find)
- [Settings](#settings)
- [settings.json reference](#settingsjson-reference)
- [Keybindings](#keybindings)
- [Profiles](#profiles)
- [What survives a restart](#what-survives-a-restart)
- [Troubleshooting](#troubleshooting)
- [Known limits](#known-limits)

## Getting started

Download `nib_<version>_universal.dmg` from the
[latest release](https://github.com/biplav00/nib/releases/latest), open it, drag **nib** to
Applications.

The app is not code-signed or notarized, so on first launch macOS refuses to open it.
**Right-click the app → Open**, then confirm. macOS remembers the choice; you only do this
once.

On first launch nib opens a single tab running your login shell in your home directory.

## The window

- **Tab bar** (top) — one entry per tab, showing its number and the folder name of the
  active pane. A red triangle appears on a tab when an agent in it needs you.
- **Panes** — the terminal grid, split however you like.
- **File explorer** (left, `Cmd+E`) — file tree and git changes, in two tabs.
- **Agents panel** (right, `Cmd+B`) — recognised agent CLIs and their status. When it's closed,
  its toolbar button carries a badge with the number of agents waiting on you.
- **Status bar** (bottom) — current directory, git branch with ahead/behind and dirty count,
  a broadcast indicator when it's on, an agent summary, and a clock.

## Terminal

Every pane is a real PTY running an interactive **login** shell, so your `PATH`, aliases and
profile files all load exactly as they would in any other terminal. The shell is taken from
`$SHELL` (override it in Settings), and the environment is set up with `TERM=xterm-256color`,
`COLORTERM=truecolor` and `TERM_PROGRAM=nib`.

Rendering is xterm.js on the GPU (WebGL). Output is batched in the backend and flow-controlled:
`cat`ting a 500MB file stays responsive and bounded in memory, because nib stops draining the
PTY when the UI falls behind and lets the kernel throttle the writing process — the same thing
a normal terminal does.

- **Copy / paste** — `Cmd+C` copies the selection, `Cmd+V` pastes.
- **URLs** are clickable and open in your browser.
- **File paths in output are clickable too** — click `src/App.tsx` in a stack trace or `ls`
  output and it opens in the editor, in a split beside the terminal.
- **Unicode** widths are handled properly (emoji, CJK, box-drawing).
- **Scrollback** is xterm's default (1000 lines).

## Tabs

| | |
|---|---|
| `Cmd+T` | New tab |
| `Cmd+Shift+W` | Close tab |
| `Cmd+Alt+←` / `Cmd+Alt+→` | Previous / next tab |

A tab is titled after the working directory of its active pane, and follows you as you `cd`
(nib tracks the shell's cwd via OSC 7 and the foreground process, so it works without any
shell configuration).

Closing a tab with unsaved editor changes asks first.

## Panes and splits

| | |
|---|---|
| `Cmd+D` | Split right |
| `Cmd+Shift+D` | Split down |
| `Cmd+[` / `Cmd+]` | Focus previous / next pane |
| `Cmd+W` | Close pane (closes the tab when it's the last one) |

Splits nest arbitrarily — split a split. Drag the divider between two panes to resize them.
Panes are kept alive when you switch tabs, so a build keeps running and the scrollback is
still there when you come back.

## Broadcast

**`Cmd+Shift+B`** — mirror your keystrokes into *every pane of the current tab*. Type a
command once and all the splits run it.

Useful for: running the same command against several checkouts, `cd`-ing four panes to the
same place, or sending Ctrl-C to a row of stuck processes.

While it's on the status bar shows `((•)) broadcast`. That indicator matters — broadcast is a
foot-gun if you forget it's on, because one `rm -rf` becomes one `rm -rf` per pane. It only
affects panes in the *current* tab; other tabs are untouched.

## Agents panel

**`Cmd+B`.** This is the feature nib exists for: park long-running agent CLIs in panes and
see at a glance which one is waiting on you.

nib watches the foreground process of every pane. When it recognises an agent CLI it lists it
with a status:

| Status | Meaning |
|---|---|
| **working** | A turn is in flight. The agent says so ("esc to interrupt", a spinner), or it printed something in the last few seconds. |
| **blocked** | A confirmation prompt is on screen — it's waiting for your yes/no. |
| **idle** | Quiet, and claiming nothing. Its turn is done; your move. |
| **done** | The agent process just exited. The row lingers a few seconds, then drops. |

**blocked** and **idle** both count as "needs you"; the panel header and the tab bar show that
count, so you can tell from another tab that something wants you.

Each row shows the agent's name, the folder it's running in, its most recent line of output,
and how long it's been in its current state.

Recognised out of the box: `claude`, `codex`, `aider`, `gemini`, `cursor`, `ollama`, `goose`,
`opencode`, `crush`.

**How detection works, and where it's soft.** nib reads each agent's own output — there's no
API. Silence is *not* treated as idleness (an agent waiting on a slow API call prints nothing
for a long time), so nib believes a working-claim in the agent's own footer over a lack of
output. The patterns live in `src-tauri/src/agents.rs`: `AGENTS` (process names),
`WORK_PATTERNS` / `SPINNER_FRAMES` (busy), `BLOCK_PATTERNS` (waiting on you). They're
validated against Claude Code; other CLIs fall back to a quiet-time heuristic until you add
their prompts. Adding one is a one-line change to a table.

## File explorer

**`Cmd+E`.** Two tabs:

- **Files** — a tree rooted at the active pane's working directory, with per-filetype icons.
  Modified files are highlighted and badged with their git status; click any file to open it.
- **Git** — the changed-file list for the repo.

## Editor

Open a file from the explorer, or by clicking a path in terminal output. It opens in a pane
beside your terminal, not in a modal — it's just another leaf in the split tree.

- CodeMirror with syntax highlighting; the grammar loads lazily per language.
- The theme follows your terminal palette.
- **`Cmd+S`** saves.
- A dot in the header marks unsaved changes. Closing a dirty pane or tab asks first.
- **External changes** are detected: if the file changes on disk and you have no local edits,
  it reloads silently. If you *do* have edits, a "changed on disk" pill warns you that saving
  will overwrite.
- **Binary or very large files open read-only**, so a save can't truncate them.
- The header shows the language, cursor position and indentation.

### Change gutter

Lines added, modified or deleted relative to `HEAD` are marked in the gutter. It refreshes on
open and after each save or reload; between those it can drift as you type, which is fine.

## Markdown preview

Open a `.md` file and a **Preview** button appears in the editor header. It renders the *live
buffer*, so unsaved edits show up. Click **Edit** to go back.

The renderer is ~80 lines with no dependencies, and it's safe by construction: every line is
HTML-escaped first, then a fixed set of tags is re-introduced. Raw HTML in a `.md` file is
shown as text, and `javascript:` links are neutered — a hostile Markdown file cannot inject
anything into the app.

It covers headings, bold/italic, inline and fenced code, links, images, lists, blockquotes and
horizontal rules. **No tables, nested lists or footnotes.**

## PDF viewer

Open a `.pdf` and it renders in a pane using the webview's native PDF engine — no library, no
converter. Same as any other leaf: split it, put it beside a terminal, close it with `Cmd+W`.

## Git

nib reads the repo of the active pane's directory and surfaces it in three places:

- **Status bar** — branch, ahead/behind counts, number of changed files.
- **Explorer** — per-file status badges on the tree, plus a changed-files list.
- **Editor** — the per-line change gutter.

It refreshes as you `cd`, and after every save — including changes made *inside* a pane, so
committing or checking out from the shell updates the UI.

## Command palette

**`Cmd+K`.** Every command, grouped, with its shortcut. Type to filter, `Enter` to run, `Esc`
to dismiss. It's the discoverable path to everything in the [keybindings](#keybindings) table.

## Find

**`Cmd+F`** opens a search bar over the active terminal. `Enter` for the next match,
`Shift+Enter` for the previous, `Esc` to close. Matches are highlighted, and the search wraps
around the scrollback.

## Settings

**`Cmd+,`**, or the gear in the top right. Four sections:

- **Appearance** — theme (`dark`, `light`, `dracula`, `solarized-dark`, `nord`), font family,
  font size.
- **Terminal** — shell override, and the WebGL renderer toggle.
- **Profiles** — the named shells you've defined (read-only view; add them in `settings.json`).
- **Keybindings** — a reference list of every command and its shortcut.

**Edit settings.json** at the bottom left opens the config file in your editor. nib watches
that file and hot-reloads it — save it and the app updates without a restart.

## settings.json reference

Lives in the OS config dir (`~/Library/Application Support/…/settings.json` on macOS). Every
field is optional; missing fields take their default.

```json
{
  "version": 1,
  "font_family": "ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
  "font_size": 13,
  "theme": "dark",
  "shell": null,
  "webgl": true,
  "keybindings": {
    "Cmd+Shift+P": "view.palette"
  },
  "profiles": [
    { "name": "ssh box", "shell": "/usr/bin/ssh", "args": ["myhost"] },
    { "name": "python", "shell": "/usr/bin/python3", "cwd": "~/src" }
  ]
}
```

| Field | Meaning |
|---|---|
| `font_family` / `font_size` | Terminal and editor font. |
| `theme` | `dark`, `light`, `dracula`, `solarized-dark`, `nord`. |
| `shell` | Absolute path to a login shell. `null` = auto-detect from `$SHELL`. |
| `webgl` | `false` falls back to the DOM renderer (slower, but works everywhere). |
| `keybindings` | Combo → command id. Merged over the defaults, so you only list overrides. |
| `profiles` | Named shells. `name` and `shell` are required; `args` and `cwd` optional. |

## Keybindings

| | | | |
|---|---|---|---|
| `Cmd+T` | New tab | `Cmd+D` | Split right |
| `Cmd+Shift+W` | Close tab | `Cmd+Shift+D` | Split down |
| `Cmd+Alt+←` / `→` | Prev / next tab | `Cmd+W` | Close pane |
| `Cmd+K` | Command palette | `Cmd+[` / `Cmd+]` | Prev / next pane |
| `Cmd+F` | Find | `Cmd+Shift+B` | Broadcast to panes |
| `Cmd+E` | File explorer | `Cmd+B` | Agents panel |
| `Cmd+C` / `Cmd+V` | Copy / paste | `Cmd+,` | Settings |
| `Cmd+S` | Save file | | |

To remap, add to `keybindings` in `settings.json`. The key is a combo string
(`Cmd`, `Ctrl`, `Alt`, `Shift`, joined with `+`, modifiers first) and the value is a command
id — the ids are listed in Settings → Keybindings. Your overrides merge over the defaults.

Shortcuts work everywhere, including while you're typing in the editor or the explorer.

## Profiles

A profile is a named shell you can launch instead of the auto-detected login shell — an SSH
session, a REPL, a shell that starts in a particular directory.

Define them in `settings.json`:

```json
"profiles": [
  { "name": "ssh box", "shell": "/usr/bin/ssh", "args": ["myhost"] },
  { "name": "python",  "shell": "/usr/bin/python3" },
  { "name": "work",    "shell": "/bin/zsh", "cwd": "~/src/work" }
]
```

Launch one from the **caret next to the `+`** in the tab bar ("New tab from profile"). It
opens in a new tab. Settings → Profiles lists what you've defined.

## What survives a restart

**Restored:** your tabs, the full split tree of each tab, and each pane's working directory.

**Not restored:** running processes (the shells are new), scrollback, and open editor panes —
an editor leaf comes back as a terminal, since an open file is transient.

## Troubleshooting

**Gatekeeper blocks the app on first launch.** Right-click → Open, confirm. Once only.

**The terminal flickers or renders wrong.** Turn off **Settings → Terminal → WebGL renderer**.
That drops to xterm's DOM renderer: slower on heavy output, but immune to GPU/driver quirks.
Applies to panes opened after saving.

**A pane went blank but still accepts input.** Same fix — that's a lost WebGL context. nib now
falls back automatically, but the toggle is the belt-and-braces escape hatch.

**An agent isn't showing in the panel.** nib matches the *foreground process name* against the
`AGENTS` table in `src-tauri/src/agents.rs`. If your tool isn't in the list, add it. Note a
shell script won't match — the process name is the interpreter.

**An agent shows as idle while it's thinking.** Its footer doesn't say anything nib recognises
as busy. Add its phrasing to `WORK_PATTERNS` in `agents.rs`.

**The git gutter is empty.** The file must be tracked and inside a repo; untracked and
unchanged files have no markers.

## Known limits

- Not code-signed or notarized.
- Markdown preview covers the common 90% — no tables, nested lists or footnotes.
- Agent detection is screen-scraping. It's validated against Claude Code; other CLIs fall back
  to a quiet-time heuristic until their patterns are added.
- Split arrangements restore, but open editor panes come back as terminals.
