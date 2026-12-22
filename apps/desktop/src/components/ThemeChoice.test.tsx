// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const native = vi.hoisted(() => ({ invoke: vi.fn(), isTauri: vi.fn(() => true) }));
vi.mock("@tauri-apps/api/core", () => native);

async function load() {
  const theme = await import("../lib/theme");
  const { ThemeChoice } = await import("./ThemeChoice");
  return { ...theme, ThemeChoice };
}

beforeEach(() => {
  vi.resetModules();
  native.invoke.mockReset().mockResolvedValue("windows");
  native.isTauri.mockReturnValue(true);
});
afterEach(() => {
  cleanup();
  delete document.documentElement.dataset.theme;
});

const pressed = () => screen.getAllByRole("button", { pressed: true }).map((button) => button.textContent);
const chosen = () => document.documentElement.dataset.theme;

test("follows Windows until a theme is chosen, then sends only that choice to the native side", async () => {
  const { ThemeChoice } = await load();
  render(<ThemeChoice />);
  expect(pressed()).toEqual(["Comme Windows"]);
  expect(chosen()).toBeUndefined();

  fireEvent.click(screen.getByRole("button", { name: "Nuit" }));
  expect(pressed()).toEqual(["Nuit"]);
  expect(chosen()).toBe("nuit");
  expect(native.invoke.mock.calls).toEqual([["set_theme", { theme: "nuit" }]]);
  expect(localStorage.length).toBe(0);

  fireEvent.click(screen.getByRole("button", { name: "Comme Windows" }));
  expect(chosen()).toBeUndefined();
});

test("shows the saved choice and ignores an unknown or failed reading", async () => {
  const { ThemeChoice, loadTheme } = await load();
  render(<ThemeChoice />);
  native.invoke.mockResolvedValueOnce("rose").mockRejectedValueOnce("model_cache").mockResolvedValueOnce("clair");
  await act(() => loadTheme());
  await act(() => loadTheme());
  expect(chosen()).toBeUndefined();
  await act(() => loadTheme());
  expect(chosen()).toBe("clair");
  expect(pressed()).toEqual(["Clair"]);
});

test("a choice made while the saved one is read wins, even when it cannot be saved", async () => {
  const { ThemeChoice, loadTheme } = await load();
  let saved!: (theme: string) => void;
  native.invoke.mockReturnValueOnce(new Promise((resolve) => { saved = resolve; })).mockRejectedValue("model_cache");
  const reading = loadTheme();
  render(<ThemeChoice language="en" />);
  fireEvent.click(screen.getByRole("button", { name: "Dark" }));
  await act(async () => { saved("clair"); await reading; });
  expect(chosen()).toBe("nuit");
});

test("outside the desktop application nothing is read or saved", async () => {
  native.isTauri.mockReturnValue(false);
  const { ThemeChoice, loadTheme } = await load();
  await loadTheme();
  render(<ThemeChoice />);
  fireEvent.click(screen.getByRole("button", { name: "Nuit" }));
  expect(chosen()).toBe("nuit");
  expect(native.invoke).not.toHaveBeenCalled();
});
