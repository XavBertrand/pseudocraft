import { expect, test } from "vitest";
import desk from "./desk.css?raw";
import style from "./style.css?raw";
import theme from "./theme.css?raw";

const colors = Object.fromEntries([...theme.matchAll(/--([\w-]+): (?:light-dark\((#\w+), (#\w+)\)|(#\w+));/g)]
  .map(([, name, light, dark, both]) => [name, [light ?? both, dark ?? both]]));

function luminance(hex: string) {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const channel = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
    return channel <= .04045 ? channel / 12.92 : ((channel + .055) / 1.055) ** 2.4;
  });
  return .2126 * r + .7152 * g + .0722 * b;
}

function contrast(a: string, b: string, mode: number) {
  const [high, low] = [colors[a][mode], colors[b][mode]].map(luminance).sort((x, y) => y - x);
  return (high + .05) / (low + .05);
}

const texts: [string, string[]][] = [
  ["encre", ["papier", "carte", "champ", "actif", "survol", "gris", "gris-2", "cache", "marque"]],
  ["doux", ["papier", "carte", "champ", "survol", "gris", "gris-2"]],
  ["lien", ["papier", "carte", "survol", "gris-2"]],
  ["sur-accent", ["accent", "accent-survol", "danger-fond"]],
  ["barre-encre", ["barre", "barre-ici", "barre-survol"]],
  ["barre-doux", ["barre", "barre-ici", "barre-survol"]],
  ["ambre-encre", ["ambre"]],
  ["danger", ["papier", "carte", "danger-doux"]],
  ["ok", ["papier", "carte", "ok-fond", "survol"]],
];

test.each([["Clair", 0], ["Nuit", 1]] as const)("%s: text reaches AA and the focus ring 3:1", (_, mode) => {
  const weak = texts.flatMap(([text, backgrounds]) => backgrounds
    .filter((background) => contrast(text, background, mode) < 4.5)
    .map((background) => `${text} on ${background}: ${contrast(text, background, mode).toFixed(2)}`));
  expect(weak).toEqual([]);
  for (const background of ["papier", "carte", "barre", "champ"]) {
    expect(contrast("focus", background, mode)).toBeGreaterThanOrEqual(3);
  }
});

test("colors are only declared in theme.css", () => {
  for (const sheet of [style, desk]) {
    expect(sheet.length).toBeGreaterThan(1000);
    expect(sheet.match(/#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?)\(/gi) ?? []).toEqual([]);
  }
});
