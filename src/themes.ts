//! Selectable color themes. Pure data: each theme carries both an xterm.js ITheme
//! (terminal palette) and a "chrome" palette (the app's CSS custom properties).
//! The only side effect here is `applyChrome`, which writes those CSS variables.

import type { ITheme } from "@xterm/xterm";

/** The six CSS custom properties that skin the app chrome (see App.css `:root`). */
export type Chrome = {
  bg: string;
  bar: string;
  border: string;
  fg: string;
  fgDim: string;
  accent: string;
};

export type Theme = {
  id: string;
  label: string;
  xterm: ITheme;
  chrome: Chrome;
};

export const THEMES: Theme[] = [
  {
    id: "dark",
    label: "Mission Control",
    // Thesis A: near-black cockpit ground, hairline structure, brand sky-blue accent. The
    // terminal ANSI palette stays standard (programs expect it); only the shell surfaces —
    // background / foreground / cursor / selection — align to the ink ground.
    chrome: {
      bg: "#0D0F14",
      bar: "#14171F",
      border: "#232833",
      fg: "#C9D1E0",
      fgDim: "#6B7488",
      accent: "#5AA0E0",
    },
    xterm: {
      background: "#0D0F14",
      foreground: "#C9D1E0",
      cursor: "#5AA0E0",
      cursorAccent: "#0D0F14",
      selectionBackground: "#24314a",
      black: "#000000",
      red: "#cd3131",
      green: "#0dbc79",
      yellow: "#e5e510",
      blue: "#2472c8",
      magenta: "#bc3fbc",
      cyan: "#11a8cd",
      white: "#e5e5e5",
      brightBlack: "#666666",
      brightRed: "#f14c4c",
      brightGreen: "#23d18b",
      brightYellow: "#f5f543",
      brightBlue: "#3b8eea",
      brightMagenta: "#d670d6",
      brightCyan: "#29b8db",
      brightWhite: "#ffffff",
    },
  },
  {
    id: "light",
    label: "Light",
    chrome: {
      bg: "#ffffff",
      bar: "#f3f3f3",
      border: "#d4d4d4",
      fg: "#333333",
      fgDim: "#767676",
      accent: "#0e639c",
    },
    xterm: {
      background: "#ffffff",
      foreground: "#333333",
      cursor: "#333333",
      cursorAccent: "#ffffff",
      selectionBackground: "#add6ff",
      black: "#000000",
      red: "#cd3131",
      green: "#00bc00",
      yellow: "#949800",
      blue: "#0451a5",
      magenta: "#bc05bc",
      cyan: "#0598bc",
      white: "#555555",
      brightBlack: "#666666",
      brightRed: "#cd3131",
      brightGreen: "#14ce14",
      brightYellow: "#b5ba00",
      brightBlue: "#0451a5",
      brightMagenta: "#bc05bc",
      brightCyan: "#0598bc",
      brightWhite: "#a5a5a5",
    },
  },
  {
    id: "dracula",
    label: "Dracula",
    chrome: {
      bg: "#282a36",
      bar: "#343746",
      border: "#44475a",
      fg: "#f8f8f2",
      fgDim: "#6272a4",
      accent: "#bd93f9",
    },
    xterm: {
      background: "#282a36",
      foreground: "#f8f8f2",
      cursor: "#f8f8f2",
      cursorAccent: "#282a36",
      selectionBackground: "#44475a",
      black: "#21222c",
      red: "#ff5555",
      green: "#50fa7b",
      yellow: "#f1fa8c",
      blue: "#bd93f9",
      magenta: "#ff79c6",
      cyan: "#8be9fd",
      white: "#f8f8f2",
      brightBlack: "#6272a4",
      brightRed: "#ff6e6e",
      brightGreen: "#69ff94",
      brightYellow: "#ffffa5",
      brightBlue: "#d6acff",
      brightMagenta: "#ff92df",
      brightCyan: "#a4ffff",
      brightWhite: "#ffffff",
    },
  },
  {
    id: "solarized-dark",
    label: "Solarized Dark",
    chrome: {
      bg: "#002b36",
      bar: "#073642",
      border: "#0a4b59",
      fg: "#839496",
      fgDim: "#586e75",
      accent: "#268bd2",
    },
    xterm: {
      background: "#002b36",
      foreground: "#839496",
      cursor: "#839496",
      cursorAccent: "#002b36",
      selectionBackground: "#073642",
      black: "#073642",
      red: "#dc322f",
      green: "#859900",
      yellow: "#b58900",
      blue: "#268bd2",
      magenta: "#d33682",
      cyan: "#2aa198",
      white: "#eee8d5",
      brightBlack: "#002b36",
      brightRed: "#cb4b16",
      brightGreen: "#586e75",
      brightYellow: "#657b83",
      brightBlue: "#839496",
      brightMagenta: "#6c71c4",
      brightCyan: "#93a1a1",
      brightWhite: "#fdf6e3",
    },
  },
  {
    id: "nord",
    label: "Nord",
    chrome: {
      bg: "#2e3440",
      bar: "#3b4252",
      border: "#434c5e",
      fg: "#d8dee9",
      fgDim: "#7b88a1",
      accent: "#88c0d0",
    },
    xterm: {
      background: "#2e3440",
      foreground: "#d8dee9",
      cursor: "#d8dee9",
      cursorAccent: "#2e3440",
      selectionBackground: "#434c5e",
      black: "#3b4252",
      red: "#bf616a",
      green: "#a3be8c",
      yellow: "#ebcb8b",
      blue: "#81a1c1",
      magenta: "#b48ead",
      cyan: "#88c0d0",
      white: "#e5e9f0",
      brightBlack: "#4c566a",
      brightRed: "#bf616a",
      brightGreen: "#a3be8c",
      brightYellow: "#ebcb8b",
      brightBlue: "#81a1c1",
      brightMagenta: "#b48ead",
      brightCyan: "#8fbcbb",
      brightWhite: "#eceff4",
    },
  },
];

export const themeById = (id: string): Theme =>
  THEMES.find((t) => t.id === id) ?? THEMES[0];

export const applyChrome = (c: Chrome): void => {
  const s = document.documentElement.style;
  s.setProperty("--bg", c.bg);
  s.setProperty("--bar", c.bar);
  s.setProperty("--border", c.border);
  s.setProperty("--fg", c.fg);
  s.setProperty("--fg-dim", c.fgDim);
  s.setProperty("--accent", c.accent);
};
