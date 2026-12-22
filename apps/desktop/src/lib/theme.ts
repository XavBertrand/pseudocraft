export type Theme = "windows" | "clair" | "nuit";

/** The only value PseudoCraft keeps in browser storage. */
const KEY = "pc-theme";
export const themes: Theme[] = ["windows", "clair", "nuit"];

export function readTheme(): Theme {
  try {
    const stored = localStorage.getItem(KEY);
    return themes.find((theme) => theme === stored) ?? "windows";
  } catch {
    return "windows";
  }
}

/** Without data-theme, theme.css follows the Windows setting. */
export function applyTheme(theme: Theme) {
  if (theme === "windows") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
}

export function chooseTheme(theme: Theme) {
  applyTheme(theme);
  try {
    localStorage.setItem(KEY, theme);
  } catch {
    // The choice still applies until the application is closed.
  }
}
