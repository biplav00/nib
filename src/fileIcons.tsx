//! Colored per-filetype icons for the file tree (Seti/Material-style).
//!
//! Icons come from `simple-icons` (MIT) — tree-shaken to only the ones imported here, so
//! no runtime network and no full-pack bloat. This is the ONE place we intentionally break
//! the monochrome-chrome rule: file-type color genuinely helps scanning (as in VS Code).
//! Extension/filename → icon is a plain table; add a row when a new type shows up.

import {
  siJavascript, siReact, siTypescript, siRust, siPython, siGo, siRuby, siJson,
  siMarkdown, siHtml5, siCss, siSass, siToml, siYaml, siGnubash, siDocker, siGit,
  siVuedotjs, siSvelte, siPhp, siC, siCplusplus, siSwift, siKotlin, siNodedotjs,
} from "simple-icons";

type Icon = { path: string; color: string };

// simple-icons stores the official brand color, which is #000 for a few (invisible on our
// dark chrome). Override those with a legible tone; otherwise use the brand hex.
const ic = (si: { path: string; hex: string }, override?: string): Icon => ({
  path: si.path,
  color: override ? `#${override}` : `#${si.hex}`,
});

const JS = ic(siJavascript);
const RUST = ic(siRust, "DEA584");
const JSON_I = ic(siJson, "CBCB41");
const MD = ic(siMarkdown, "9DB4C0");

// Full-filename matches win over extension (checked first).
const BY_NAME: Record<string, Icon> = {
  dockerfile: ic(siDocker),
  ".gitignore": ic(siGit),
  ".gitattributes": ic(siGit),
  ".gitconfig": ic(siGit),
  ".gitmodules": ic(siGit),
  "package.json": ic(siNodedotjs),
  "cargo.toml": RUST,
  "tsconfig.json": ic(siTypescript),
};

const BY_EXT: Record<string, Icon> = {
  ts: ic(siTypescript), tsx: ic(siReact), mts: ic(siTypescript), cts: ic(siTypescript),
  js: JS, mjs: JS, cjs: JS, jsx: ic(siReact),
  rs: RUST, py: ic(siPython), go: ic(siGo), rb: ic(siRuby),
  json: JSON_I, jsonc: JSON_I,
  md: MD, markdown: MD, mdx: MD,
  html: ic(siHtml5), htm: ic(siHtml5),
  css: ic(siCss), scss: ic(siSass), sass: ic(siSass),
  toml: ic(siToml), yaml: ic(siYaml), yml: ic(siYaml),
  sh: ic(siGnubash), bash: ic(siGnubash), zsh: ic(siGnubash), fish: ic(siGnubash),
  vue: ic(siVuedotjs), svelte: ic(siSvelte), php: ic(siPhp),
  c: ic(siC), h: ic(siC),
  cpp: ic(siCplusplus), cc: ic(siCplusplus), cxx: ic(siCplusplus), hpp: ic(siCplusplus),
  swift: ic(siSwift), kt: ic(siKotlin), kts: ic(siKotlin),
};

const iconFor = (name: string): Icon | undefined => {
  const lower = name.toLowerCase();
  if (BY_NAME[lower]) return BY_NAME[lower];
  const dot = lower.lastIndexOf(".");
  if (dot <= 0) return undefined; // no ext, or a dotfile like ".env"
  return BY_EXT[lower.slice(dot + 1)];
};

/** Generic document glyph for unknown types — stays monochrome via currentColor. */
function GenericFile() {
  return (
    <svg class="ft-icon" width="13" height="13" viewBox="0 0 14 14" fill="none"
      stroke="currentColor" stroke-width="1.1">
      <path d="M3.5 1.5h5l3 3v8h-8z" />
      <path d="M8.5 1.5v3h3" />
    </svg>
  );
}

/** Colored file-type icon, falling back to the generic glyph for unrecognized files. */
export default function FileTypeIcon(props: { name: string }) {
  const icon = iconFor(props.name);
  if (!icon) return <GenericFile />;
  return (
    <svg class="ft-icon" width="13" height="13" viewBox="0 0 24 24" fill={icon.color}>
      <path d={icon.path} />
    </svg>
  );
}
