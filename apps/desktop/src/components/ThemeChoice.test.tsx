// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { applyTheme, readTheme } from "../lib/theme";
import { ThemeChoice } from "./ThemeChoice";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
  delete document.documentElement.dataset.theme;
});

const pressed = () => screen.getAllByRole("button", { pressed: true }).map((button) => button.textContent);

test("follows Windows until a theme is chosen, then keeps only that choice", () => {
  render(<ThemeChoice />);
  expect(pressed()).toEqual(["Comme Windows"]);
  expect(document.documentElement.dataset.theme).toBeUndefined();

  fireEvent.click(screen.getByRole("button", { name: "Nuit" }));
  expect(pressed()).toEqual(["Nuit"]);
  expect(document.documentElement.dataset.theme).toBe("nuit");
  expect({ ...localStorage }).toEqual({ "pc-theme": "nuit" });

  fireEvent.click(screen.getByRole("button", { name: "Comme Windows" }));
  expect(document.documentElement.dataset.theme).toBeUndefined();
});

test("restores a stored choice and ignores an unknown one", () => {
  localStorage.setItem("pc-theme", "clair");
  applyTheme(readTheme());
  expect(document.documentElement.dataset.theme).toBe("clair");
  localStorage.setItem("pc-theme", "rose");
  expect(readTheme()).toBe("windows");
});

test("still changes the theme when storage is refused", () => {
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => { throw new Error("denied"); });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("denied"); });
  render(<ThemeChoice language="en" />);
  fireEvent.click(screen.getByRole("button", { name: "Dark" }));
  expect(document.documentElement.dataset.theme).toBe("nuit");
});
