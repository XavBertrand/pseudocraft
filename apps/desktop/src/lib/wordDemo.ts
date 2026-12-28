import type { WordResult } from "../types/workspace";

/** An invented document, for the browser preview only. */
export const wordDemo: WordResult = {
  token: 1,
  name: "démonstration.docx",
  values: [{ value: "Camille Exemple", count: 3 }, { value: "12 mai 1984", count: 1 }],
  doubts: [{ id: 0, before: "Lu et approuvé, ", written: "G. Bastin", after: ".", choices: ["S. Exemple", "Y. Exemple"],
    links: [["Gaspard Bastin", "Simon Exemple"], ["Gisèle Bastin", "Yvonne Exemple"]] }],
  untreated: [{ kind: "image", count: 1 }],
  remaining: [],
  conflicts: 0,
};
