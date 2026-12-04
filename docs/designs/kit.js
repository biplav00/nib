// nib design mockups — shared building blocks. Each page calls Kit.page(title, lede, screens).
// A screen = { id, title, why, states: { name: () => html }, spec: [notes] }.
(() => {
  const root = document.documentElement;
  root.dataset.theme = localStorage.getItem("nib-theme") || "dark";

  const I = {
    files: '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><line x1="6" y1="2.5" x2="6" y2="13.5"/></svg>',
    agents: '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="2" y="2.5" width="12" height="11" rx="1.5"/><line x1="10" y1="2.5" x2="10" y2="13.5"/></svg>',
    search: '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><circle cx="7" cy="7" r="4.2"/><path d="M10.2 10.2L14 14"/></svg>',
    gear: '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2"><circle cx="8" cy="8" r="2.1"/><path d="M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M3.6 12.4l1.1-1.1M11.3 4.7l1.1-1.1"/></svg>',
    plus: '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg>',
    folder: '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2"><path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/></svg>',
    file: '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2"><path d="M4 1.8h5l3 3v9.4H4z"/><path d="M9 1.8v3h3"/></svg>',
    branch: '<svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><circle cx="4" cy="4" r="1.6"/><circle cx="4" cy="12" r="1.6"/><circle cx="12" cy="6" r="1.6"/><path d="M4 5.6v4.8M12 7.6c0 2.4-3.4 1.2-8 2.4"/></svg>',
    chev: '<svg width="10" height="10" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M6 4l4 4-4 4"/></svg>',
    chevd: '<svg width="10" height="10" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M4 6l4 4 4-4"/></svg>',
    warn: '<svg width="18" height="18" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><path d="M8 2l6.5 11.5h-13z"/><path d="M8 6.5v3.2M8 11.4v.1"/></svg>',
    term: '<svg width="18" height="18" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><path d="M3 4.5l3.5 3.5L3 11.5M8.5 11.5H13"/></svg>',
    bcast: '<svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="8" cy="8" r="1.6"/><path d="M4.8 4.8a4.5 4.5 0 0 0 0 6.4M11.2 4.8a4.5 4.5 0 0 1 0 6.4"/></svg>',
  };

  // Shared fake data: four projects, each with its own tabs.
  const P = [
    { id: "nib", name: "nib", root: "~/dev/nib", color: "#0e639c", branch: "main", ahead: 1, changed: 3, st: "block",
      tabs: [{ t: "zsh" }, { t: "claude", s: "block" }, { t: "editor.ts", file: true }] },
    { id: "api", name: "api", root: "~/dev/api", color: "#4f8a3a", branch: "feat/auth", changed: 1, st: "work",
      tabs: [{ t: "server", s: "work" }, { t: "psql" }] },
    { id: "web", name: "website", root: "~/dev/website", color: "#b0603a", branch: "main", st: "idle",
      tabs: [{ t: "codex", s: "idle" }] },
    { id: "dot", name: "dotfiles", root: "~/.dotfiles", color: "#7a5bb0", branch: "main", tabs: [{ t: "zsh" }] },
  ];

  const strip = (o = {}) => {
    const p = o.project ?? P[0];
    const tabs = (o.tabs ?? p.tabs).map((x, i) => {
      const on = i === (o.active ?? 0);
      if (x.edit) return `<span class="tab editing">${x.t}<span class="cur-b" style="height:13px;width:1px"></span></span>`;
      return `<button class="tab ${on ? "on" : ""}">${x.s ? `<span class="dot ${x.s} ${x.s === "block" ? "pulse" : ""}"></span>` : ""}${x.t}${x.dirty ? '<span class="ddot"></span>' : '<span class="x">×</span>'}</button>`;
    }).join("");
    return `<div class="strip"><div class="lights"><i></i><i></i><i></i></div>
      <button class="sbtn ${o.explorer ? "on" : ""}">${I.files}</button><span class="sep"></span>
      ${tabs}<button class="sbtn">${I.plus}</button><span class="grow"></span>
      <button class="sbtn">${I.search}</button>
      <button class="sbtn ${o.agents ? "on" : ""}">${I.agents}${!o.agents && o.needs ? `<span class="badge-n">${o.needs}</span>` : ""}</button>
      <button class="sbtn">${I.gear}</button></div>`;
  };

  const rail = (o = {}) => {
    const list = o.projects ?? P;
    const rows = list.map((p, i) => `<button class="proj ${i === (o.active ?? 0) ? "on" : ""}">
        <span class="pav" style="background:${p.color}">${p.name[0].toUpperCase()}${p.st ? `<span class="dot ${p.st}"></span>` : ""}</span>
        <span class="pinfo"><b>${p.name}</b><small>${p.missing ? '<span style="color:var(--block)">folder missing</span>' : p.root}</small></span>
        ${p.st && !o.mini ? `<span class="dot ${p.st}"></span>` : ""}</button>`).join("");
    return `<div class="rail ${o.mini ? "mini" : ""}"><div class="rail-h"><span>Projects</span><span class="kbd">⌘1–9</span></div>
      ${rows}<button class="rail-open">${I.plus}<span>Open project <span class="kbd">⌘O</span></span></button></div>`;
  };

  const FILES = [
    ["d", 0, "src", "", true], ["f", 1, "App.tsx", "m"], ["f", 1, "editor.ts", "m", false, true], ["f", 1, "terminal.ts"],
    ["d", 0, "src-tauri", ""], ["d", 0, "docs", "", true], ["f", 1, "ISSUES.md", "u"], ["f", 0, "package.json"], ["f", 0, "README.md"],
  ];
  const explorer = (o = {}) => {
    const p = o.project ?? P[0];
    const head = `<div class="stabs"><button class="${o.git ? "" : "on"}">Files</button><button class="${o.git ? "on" : ""}">Git ${p.changed ? `<span class="count">${p.changed}</span>` : ""}</button></div>`;
    if (o.body) return `<div class="side">${head}${o.body}</div>`;
    if (o.git) return `<div class="side">${head}<div class="side-h">${I.branch} ${p.branch} ${p.ahead ? `↑${p.ahead}` : ""}</div><div class="tree">
      <div class="row mod">${I.file} src/App.tsx<span class="g m">M</span></div>
      <div class="row mod on">${I.file} src/editor.ts<span class="g m">M</span></div>
      <div class="row new">${I.file} docs/ISSUES.md<span class="g u">U</span></div></div></div>`;
    const rows = FILES.map(([k, d, n, g, open, on]) => `<div class="row ${on ? "on" : ""} ${g === "m" ? "mod" : g === "u" ? "new" : ""}">
      ${"<span class='ind'></span>".repeat(d)}${k === "d" ? (open ? I.chevd : I.chev) + I.folder : "<span class='ind'></span>" + I.file} ${n}${g ? `<span class="g ${g}">${g === "u" ? "U" : g.toUpperCase()}</span>` : ""}</div>`).join("");
    return `<div class="side">${head}<div class="side-h">${p.name}</div><div class="tree">${rows}</div></div>`;
  };

  const AG = [
    { p: P[0], n: "claude", s: "block", tab: "claude", t: "0:42", line: "Edit src/editor.ts — proceed? (y/n)" },
    { p: P[2], n: "codex", s: "idle", tab: "codex", t: "3:10", line: "Done. Your move." },
    { p: P[1], n: "claude", s: "work", tab: "server", t: "1:05", line: "Running tests…" },
    { p: P[0], n: "aider", s: "done", tab: "zsh", t: "now", line: "exited" },
  ];
  const LABEL = { block: "Blocked", idle: "Idle", work: "Working", done: "Done" };
  const agentRow = (a) => `<div class="agent ${a.s === "block" ? "needs" : ""} ${a.s === "done" ? "done" : ""}">
      <span class="dot ${a.s} ${a.s === "block" ? "pulse" : ""}"></span>
      <div class="ai"><b>${a.n}</b> <span style="color:var(--faint)">· ${a.p.name} / ${a.tab}</span><small>${a.line}</small></div>
      <div class="st">${LABEL[a.s]}<em>${a.t}</em></div></div>`;
  const agentsPanel = (o = {}) => {
    const list = o.list ?? AG;
    const body = list.length ? `<div class="grp">Needs you</div>${list.filter((a) => a.s === "block" || a.s === "idle").map(agentRow).join("")}
        <div class="grp">Working</div>${list.filter((a) => a.s === "work").map(agentRow).join("")}
        ${list.some((a) => a.s === "done") ? `<div class="grp">Just finished</div>${list.filter((a) => a.s === "done").map(agentRow).join("")}` : ""}`
      : `<div class="empty"><div><div class="ic">${I.term}</div><h3>No agents running</h3><p>Start <code>claude</code>, <code>codex</code>, <code>aider</code>… in any pane. They show up here with their status, across all projects.</p></div></div>`;
    return `<div class="side right"><div class="side-h" style="padding-top:12px">Agents <span class="grow"></span><span style="letter-spacing:0;text-transform:none;font-weight:400">all projects</span></div>${body}</div>`;
  };

  const status = (o = {}) => {
    const p = o.project ?? P[0];
    return `<div class="sbar"><span class="proj-chip"><i style="background:${p.color}"></i>${p.name}</span><span>${o.path ?? p.root}</span><span class="grow"></span>
      ${o.broadcast ? `<span class="bcast">${I.bcast} broadcast · click to stop</span>` : ""}
      ${o.agents === false ? "" : `<span class="st"><span class="dot block"></span>1 blocked</span><span class="st"><span class="dot idle"></span>1 idle</span><span class="st"><span class="dot work"></span>1 working</span>`}
      ${p.branch ? `<span class="st">${I.branch} ${p.branch}${p.ahead ? ` ↑${p.ahead}` : ""}${p.changed ? ` ●${p.changed}` : ""}</span>` : ""}<span>14:32</span></div>`;
  };

  const term = (lines, o = {}) => `<div class="pane ${o.focus ? "focus" : ""}">${o.over ?? ""}<div class="term">${lines}</div>${o.banner ?? ""}</div>`;
  const prompt = (cwd, cmd = "") => `<span class="p">${cwd} ❯</span> <span class="c">${cmd}</span>`;
  const frame = (inner, cls = "") => `<div class="fit"><div class="frame ${cls}">${inner}</div></div>`;
  const win = (o = {}) => frame(`${strip(o.strip)}<div class="body">${o.rail === false ? "" : rail(o.railOpts)}${o.left ?? ""}<div class="panes ${o.col ? "col" : ""}">${o.panes}</div>${o.right ?? ""}</div>${status(o.status)}${o.overlay ?? ""}`, o.cls);

  // Zoom each frame down to the page width (phones), never up.
  const fitAll = () => document.querySelectorAll(".fit").forEach((f) => {
    const fr = f.firstElementChild; if (!fr) return;
    fr.style.zoom = 1;
    const z = Math.min(1, f.clientWidth / fr.offsetWidth);
    fr.style.zoom = z;
  });
  addEventListener("resize", fitAll);

  const PAGES = [["index.html", "Overview"], ["workspace.html", "Workspace"], ["projects-flow.html", "Projects"], ["terminal.html", "Terminal"],
    ["editor.html", "Editor"], ["agents.html", "Agents"], ["palette.html", "Palette & dialogs"], ["settings.html", "Settings"], ["projects.html", "A vs B"]];

  const page = (title, lede, screens) => {
    const here = location.pathname.split("/").pop() || "index.html";
    document.body.innerHTML = `<div class="page"><div class="nav">${PAGES.map(([h, n]) => `<a href="${h}" class="${h === here ? "on" : ""}">${n}</a>`).join("")}
      <button class="theme" id="theme">Theme</button></div><h1>${title}</h1><p class="lede">${lede}</p><div id="screens"></div></div>`;
    document.getElementById("theme").onclick = () => {
      root.dataset.theme = root.dataset.theme === "dark" ? "light" : "dark";
      localStorage.setItem("nib-theme", root.dataset.theme);
    };
    const host = document.getElementById("screens");
    for (const s of screens) {
      const names = Object.keys(s.states);
      const el = document.createElement("section");
      el.className = "screen";
      el.innerHTML = `<h2>${s.title}</h2><p class="why">${s.why}</p>
        ${names.length > 1 ? `<div class="states">${names.map((n, i) => `<button class="${i ? "" : "on"}" data-n="${n}">${n}</button>`).join("")}</div>` : ""}
        <div class="stage"></div>${s.spec ? `<ul class="spec">${s.spec.map((x) => `<li>${x}</li>`).join("")}</ul>` : ""}`;
      const stage = el.querySelector(".stage");
      const show = (n) => { stage.innerHTML = s.states[n](); fitAll(); };
      el.querySelectorAll(".states button").forEach((b) => b.onclick = () => {
        el.querySelectorAll(".states button").forEach((x) => x.classList.toggle("on", x === b));
        show(b.dataset.n);
      });
      host.append(el);
      show(names[0]);
      // Self-check: ?check renders every state and lists the ones that throw.
      if (location.search.includes("check")) for (const n of names) {
        try { s.states[n](); } catch (e) { document.body.insertAdjacentHTML("beforeend", `<p class="state-error">${s.title} / ${n}: ${e}</p>`); }
      }
    }
    if (location.search.includes("check")) {
      // Also list anything outside a frame that is wider than the screen (phone overflow).
      const W = root.clientWidth, wide = [];
      for (const el of document.querySelectorAll("body *")) {
        if (!el.closest(".fit") && el.getBoundingClientRect().right > W + 1) wide.push(`${el.tagName}.${el.className}`);
      }
      document.body.insertAdjacentHTML("beforeend", `<p class='check-done'>width=${W} overflow:${wide.slice(0, 8).join(",")}</p>`);
    }
  };

  window.Kit = { I, P, AG, strip, rail, explorer, agentsPanel, agentRow, status, term, prompt, frame, win, page };
})();
