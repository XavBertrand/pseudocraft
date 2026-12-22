import { invoke, isTauri } from "@tauri-apps/api/core";

export type Theme = "windows" | "clair" | "nuit";
export const themes: Theme[] = ["windows", "clair", "nuit"];

/** The native side remembers the choice; nothing goes to browser storage. */
let current: Theme = "windows";
let chosen = false;
const listeners = new Set<() => void>();

export const currentTheme = () => current;

export function onTheme(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

/** Without data-theme, theme.css follows the Windows setting. */
export function applyTheme(theme: Theme) {
  current = theme;
  if (theme === "windows") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  listeners.forEach((listener) => listener());
}

/** Read the saved choice without delaying the first screen. */
export async function loadTheme() {
  if (!isTauri()) return;
  try {
    const saved = await invoke<string>("get_theme");
    // A choice made while this was being read wins.
    const theme = themes.find((entry) => entry === saved);
    if (theme && !chosen) applyTheme(theme);
  } catch {
    // Like Windows.
  }
}

export function chooseTheme(theme: Theme) {
  chosen = true;
  applyTheme(theme);
  if (isTauri()) void invoke("set_theme", { theme }).catch(() => {
    // The choice still applies until the application is closed.
  });
}
