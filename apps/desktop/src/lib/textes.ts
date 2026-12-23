/** Every text added by the new interface, in French and English. */
export const textes = {
  fr: {
    appearance: "Apparence", themes: { windows: "Comme Windows", clair: "Clair", nuit: "Nuit" },
    newCase: "Nouveau dossier", settings: "Réglages", back: "Retour au dossier",
    anonymize: "Anonymiser un document",
    drop: "Déposez un document ici",
    dropNote: "PseudoCraft cache les noms et les informations personnelles. Votre fichier d’origine n’est jamais modifié.",
    choose: "Choisir un document",
    answerTitle: "Vous avez la réponse de l’IA ?", answerNote: "Collez-la pour retrouver les vrais noms.",
    realNames: "Retrouver les vrais noms",
    restoreNote: "Collez une réponse qui reprend les noms remplacés de ce dossier.",
    reading: "Lecture du document", loading: "Chargement du document…", cancellingLoad: "Annulation en cours…",
    percent: (value: number) => `${value}\u00a0%`, local: "Tout se passe sur votre ordinateur.", cancel: "Annuler",
    welcome: "Bienvenue dans PseudoCraft",
    welcomeNote: "Il reste à installer ce qui permet de lire vos documents. Ensuite, tout fonctionne sans Internet et vos documents ne quittent pas cet ordinateur.",
    later: "Continuer sans installer",
    functions: "Fonctions installées", technical: "Afficher les détails techniques",
  },
  en: {
    appearance: "Appearance", themes: { windows: "Match Windows", clair: "Light", nuit: "Dark" },
    newCase: "New case", settings: "Settings", back: "Back to the case",
    anonymize: "Anonymize a document",
    drop: "Drop a document here",
    dropNote: "PseudoCraft hides names and personal information. Your original file is never changed.",
    choose: "Choose a document",
    answerTitle: "Do you have the AI’s answer?", answerNote: "Paste it to bring back the real names.",
    realNames: "Bring back the real names",
    restoreNote: "Paste an answer which uses the replaced names of this case.",
    reading: "Reading the document", loading: "Loading the document…", cancellingLoad: "Cancelling…",
    percent: (value: number) => `${value}%`, local: "Everything happens on your computer.", cancel: "Cancel",
    welcome: "Welcome to PseudoCraft",
    welcomeNote: "What reads your documents still has to be installed. Everything then works without the Internet and your documents stay on this computer.",
    later: "Continue without installing",
    functions: "Installed features", technical: "Show technical details",
  },
};

export type Language = keyof typeof textes;
