/** Every text added by the new interface, in French and English. */
export const textes = {
  fr: { appearance: "Apparence", themes: { windows: "Comme Windows", clair: "Clair", nuit: "Nuit" } },
  en: { appearance: "Appearance", themes: { windows: "Match Windows", clair: "Light", nuit: "Dark" } },
};

export type Language = keyof typeof textes;
