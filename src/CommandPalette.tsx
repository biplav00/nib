//! ⌘K-style command palette overlay. A blurred backdrop hosts a rounded card with an
//! autofocused fuzzy-search input and a keyboard-navigable results list. The caller owns
//! the command actions: on Enter/click the palette closes itself first, then invokes onRun.
//! Purely presentational + local UI state — no app wiring lives here.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import type { JSXElement } from "solid-js";
import "./commandPalette.css";

export type PaletteCommand = { id: string; label: string; keys?: string[]; group?: string };

// Case-insensitive subsequence test: every char of `q` appears in `text` in order.
function subsequenceMatch(text: string, q: string): boolean {
  if (!q) return true;
  const t = text.toLowerCase();
  const query = q.toLowerCase();
  let i = 0;
  for (let j = 0; j < t.length && i < query.length; j++) {
    if (t[j] === query[i]) i++;
  }
  return i === query.length;
}

export default function CommandPalette(props: {
  commands: PaletteCommand[];
  onRun: (id: string) => void; // caller runs the command; palette should close itself first
  onClose: () => void;
}): JSXElement {
  const [query, setQuery] = createSignal("");
  const [selected, setSelected] = createSignal(0);
  let inputEl: HTMLInputElement | undefined;
  let listEl: HTMLDivElement | undefined;

  const filtered = createMemo<PaletteCommand[]>(() => {
    const q = query().trim();
    if (!q) return props.commands;
    return props.commands.filter(
      (c) => subsequenceMatch(c.label, q) || (c.group ? subsequenceMatch(c.group, q) : false),
    );
  });

  // Reset highlight to the first item whenever the query (hence the filtered list) changes.
  createEffect(() => {
    query();
    setSelected(0);
  });

  // Keep the highlighted row scrolled into view as selection moves.
  createEffect(() => {
    const idx = selected();
    const row = listEl?.querySelector<HTMLElement>(`[data-idx="${idx}"]`);
    row?.scrollIntoView({ block: "nearest" });
  });

  const runAt = (idx: number) => {
    const cmd = filtered()[idx];
    if (!cmd) return;
    props.onClose();
    props.onRun(cmd.id);
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const list = filtered();
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (list.length === 0) return;
      setSelected((s) => (s + 1) % list.length);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (list.length === 0) return;
      setSelected((s) => (s - 1 + list.length) % list.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      runAt(selected());
    } else if (e.key === "Escape") {
      e.preventDefault();
      props.onClose();
    }
  };

  onMount(() => {
    // Autofocus the input; defer a tick so the overlay is mounted before focusing.
    queueMicrotask(() => inputEl?.focus());
  });
  onCleanup(() => {});

  return (
    <div class="cmd-backdrop" onMouseDown={() => props.onClose()}>
      <div class="cmd-palette" onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-modal="true">
        <input
          ref={inputEl}
          class="cmd-input"
          type="text"
          spellcheck={false}
          autocomplete="off"
          placeholder="Type a command…"
          value={query()}
          onInput={(e) => setQuery(e.currentTarget.value)}
          onKeyDown={onKeyDown}
        />
        <div class="cmd-list" ref={listEl} role="listbox">
          <Show
            when={filtered().length > 0}
            fallback={<div class="cmd-empty">No matching commands</div>}
          >
            <For each={filtered()}>
              {(cmd, i) => (
                <div
                  class="cmd-row"
                  classList={{ selected: selected() === i() }}
                  data-idx={i()}
                  role="option"
                  aria-selected={selected() === i()}
                  onMouseEnter={() => setSelected(i())}
                  onMouseDown={(e) => {
                    e.preventDefault();
                    runAt(i());
                  }}
                >
                  <span class="cmd-label">
                    <Show when={cmd.group}>
                      <span class="cmd-group">{cmd.group}</span>
                    </Show>
                    {cmd.label}
                  </span>
                  <Show when={cmd.keys && cmd.keys.length > 0}>
                    <span class="cmd-keys">
                      <For each={cmd.keys}>{(cap) => <kbd class="kcap">{cap}</kbd>}</For>
                    </span>
                  </Show>
                </div>
              )}
            </For>
          </Show>
        </div>
      </div>
    </div>
  );
}
