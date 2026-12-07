import { For, Show, createEffect, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import type { JSXElement } from "solid-js";
import "./commandPalette.css";

export type PaletteCommand = { id: string; label: string; keys?: string[]; group?: string };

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
  onRun: (id: string) => void;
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

  createEffect(() => {
    query();
    setSelected(0);
  });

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
