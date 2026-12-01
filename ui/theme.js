// Theme and font, applied before the page draws (index.html loads this in <head>).
// The six TUI themes and the eight monospace faces match Ohmstead's (src/lib/themeScript.ts,
// fontScript.ts); "dark" and "light" are the legacy Cowpoke look. Saved on this device only.
"use strict";

const THEMES = {
  "ohm-dark": { label: "Ohmstead (dark)", tui: true, scheme: "dark", sw: ["#1b1c1e", "#e9e3d6", "#468a84", "#d4ae55"] },
  "ohm-light": { label: "Ohmstead (light)", tui: true, scheme: "light", sw: ["#f2ede3", "#26282a", "#2f6763", "#8f6f24"] },
  mocha: { label: "Catppuccin Mocha", tui: true, scheme: "dark", sw: ["#1e1e2e", "#cdd6f4", "#94e2d5", "#f9e2af"] },
  gruvbox: { label: "Gruvbox", tui: true, scheme: "dark", sw: ["#282828", "#ebdbb2", "#8ec07c", "#fabd2f"] },
  nord: { label: "Nord", tui: true, scheme: "dark", sw: ["#2e3440", "#eceff4", "#8fbcbb", "#ebcb8b"] },
  tokyo: { label: "Tokyo Night", tui: true, scheme: "dark", sw: ["#1a1b26", "#c0caf5", "#73daca", "#e0af68"] },
  dark: { label: "Legacy Cowpoke Dark", tui: false, scheme: "dark", sw: ["#1b1c1e", "#e9e3d6", "#468a84", "#d4ae55"] },
  light: { label: "Legacy Cowpoke Light", tui: false, scheme: "light", sw: ["#f2ede3", "#26282a", "#2f6763", "#8f6f24"] },
};
const DEFAULT_THEME = "ohm-dark";
const THEME_KEY = "cowpoke-ui-theme"; // not the old "cowpoke-theme", so everyone starts on the new default

const FONTS = {
  plex: "IBM Plex Mono",
  jetbrains: "JetBrains Mono",
  fira: "Fira Code",
  source: "Source Code Pro",
  geist: "Geist Mono",
  redhat: "Red Hat Mono",
  space: "Space Mono",
  inconsolata: "Inconsolata",
};
const DEFAULT_FONT = "plex";
const FONT_KEY = "cowpoke-font";

function stored(key, valid, fallback) {
  try { const v = localStorage.getItem(key); if (v && v in valid) return v; } catch (e) {}
  return fallback;
}
function save(key, v) { try { localStorage.setItem(key, v); } catch (e) {} }

function currentTheme() { return stored(THEME_KEY, THEMES, DEFAULT_THEME); }
function currentFont() { return stored(FONT_KEY, FONTS, DEFAULT_FONT); }

// The legacy themes draw in Archivo and Michroma from Google Fonts; the TUI themes need
// nothing from the network, so the link is only added when a legacy theme is picked.
function legacyFonts() {
  if (document.getElementById("legacy-fonts")) return;
  const l = document.createElement("link");
  l.id = "legacy-fonts";
  l.rel = "stylesheet";
  l.href = "https://fonts.googleapis.com/css2?family=Archivo:wdth,wght@100..125,400..800&family=Michroma&display=swap";
  document.head.appendChild(l);
}

function applyTheme(t) {
  const d = document.documentElement;
  const th = THEMES[t] || THEMES[DEFAULT_THEME];
  d.dataset.theme = t in THEMES ? t : DEFAULT_THEME;
  d.dataset.scheme = th.scheme;
  if (th.tui) d.dataset.tui = ""; else { delete d.dataset.tui; legacyFonts(); }
}
function applyFont(f) {
  document.documentElement.style.setProperty("--font-tui", `"${FONTS[f] || FONTS[DEFAULT_FONT]}"`);
}

function setTheme(t) { applyTheme(t); save(THEME_KEY, t); }
function setFont(f) { applyFont(f); save(FONT_KEY, f); }

// Other tabs follow a change.
window.addEventListener("storage", (e) => {
  if (e.key === THEME_KEY) applyTheme(currentTheme());
  if (e.key === FONT_KEY) applyFont(currentFont());
});

applyTheme(currentTheme());
applyFont(currentFont());
