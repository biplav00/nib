# ADR 0004 — Session lifecycle: die-with-tab + layout restore, via a decoupled registry

## Status
Accepted — 2026-07-06

## Context
Does a Session outlive its Tab / the window? Options: die with tab (no persistence);
die with tab but restore layout; or true detachable sessions (tmux/herdr-style), which
forces a client/daemon split that colors the whole app.

The owner wants long-term-best decisions but also a terminal that opens a shell before a
daemon is built. The herdr/tmux detach feature is desirable *later*.

## Decision
- **Sessions die with their Tab / the window** (close tab → SIGHUP the shell; quit →
  all die).
- **Restore layout, not processes:** persist open Tabs + each one's cwd and title; on
  launch reopen the same Tabs in the same dirs with *fresh* shells.
- **Decouple the registry:** the **Session registry** is a standalone, id-keyed backend
  layer; the Tab UI only *views* it. Nothing about a Tab is required to own a Session.

## Consequences
- Real workspace-restore without the cost/complexity of keeping processes alive.
- Because the registry is id-keyed and UI-independent, a future **daemon** can host that
  same registry to deliver true detach/reattach (the deferred option C) without a rewrite
  of the session model — only a transport/hosting change.
- A running `vim` is *not* restored across restarts (only cwd/layout); accepted.
