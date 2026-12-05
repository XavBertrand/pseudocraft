# Vérifier le parcours PDFium de PseudoCraft sous Windows 11 x64

Utiliser le ZIP portable ou le Setup du workflow **PseudoCraft Windows TXT
experimental** de la PR #18. Le kit **Synthetic Boundary Attestation** est
différent : il ne peut pas ouvrir de document utilisateur.

1. Dézipper l’archive dans un dossier local (ne pas lancer directement depuis
   le ZIP), ou installer le Setup pour le compte courant. Ne pas exécuter
   en administrateur et ne modifier aucune protection Windows.
2. Lancer PseudoCraft et ouvrir **Options → Modèles locaux** si un modèle
   manque. Les modèles déjà installés sont réutilisés sans réseau. Le
   téléchargement est explicite ; l’[import hors ligne](../../docs/models-hors-ligne.md)
   est disponible sur un poste aux accès restreints. PDFium et son worker sont
   inclus dans le sous-dossier `assets`.
3. Dans un dossier de test, déposer un PDF fictif ou utiliser **le même bouton
   de sélection que pour un TXT**. Vérifier la revue de texte pour un PDF natif
   admis, puis le passage automatique à la lecture seule pour un scan et un PDF
   mixte. La notice PDFium identifie le rendu confiné. Contrôler la première
   et la dernière page, le changement de page et la rotation manuelle.
4. Si ça passe, tester les dix documents localement, sans les joindre à un
   ticket ni les téléverser. Noter seulement un identifiant D01…D10, les pages
   en échec et les libellés, sans recopier de texte confidentiel.
5. Pour vérifier le démarrage hors ligne, provisionner les modèles d’abord,
   puis relancer avec la connectivité habituellement indisponible sur le
   poste de test, sans éditer le pare-feu, les capacités ni les exemptions.
   L’aperçu ne doit pas proposer d’export pseudonymisé.

Le nouveau chemin ne change pas l’extraction PDF native déjà utilisée par le
parcours de pseudonymisation. Il affiche et analyse un raster dans l’aperçu,
conserve des positions relatives à ce raster et ne certifie pas la couverture
ni les coordonnées PDF d’origine. La fusion native/OCR et la qualité sur le
corpus privé restent à qualifier. Les PDF chiffrés et les documents hors
budgets (16 Mio, 32 pages, 512 Mio de mémoire du worker, 4 s CPU par requête,
8 s de délai mural et 6 Mpx) sont refusés ou signalés non traités.

## Contrat à vérifier en CI avant distribution

Le test d’intégration de l’application doit refuser le worker lancé hors
confinement, puis réussir inventaire et rendu sous LPAC d’un document
synthétique distinct de la liste de recherche, plus grand que le tampon de
pipe. Il exerce l’IPC du service consommé par l’interface, sans modèles, et
vérifie des pixels attendus, une page hors limites et un PDF invalide.
L’échec de ce test bloque l’assemblage. Il ne valide pas à lui seul le parcours
de l’interface sur un poste Windows 11 standard.

Le broker vérifie BFE, exemptions, règles ALE visibles pour son SID, jeton
LPAC réel, Job et identité des trois pipes. Les seules commandes sont
`inspect` et `render`, émises par le broker. L’entrée est le flux PDF
borné en mémoire, et la sortie est une liste de pages JSON à schéma fermé
ou un unique raster P5 à longueur exacte. Aucun droit n’est ajouté au worker
pour les dossiers utilisateur ou le réseau. Une exception, un refus de
confinement, une empreinte erronée, un délai ou un protocole invalide ne
déclenche ni analyse hors sandbox ni repli automatique de ce parcours.


## Import et modèles : essais de non-régression

- Annuler la boîte de fichiers, puis annuler en cours d’analyse. Aucun
  brouillon ne doit être publié et les actions redeviennent disponibles
  après la fin de l’étape native en cours. L’annulation est coopérative,
  pas un arrêt forcé du modèle en cours d’inférence.
- Sans modèles OCR, ouvrir un TXT puis un PDF textuel admis avec GLiNER.
  Le scan doit indiquer le modèle manquant et rester non exportable.
- Sans GLiNER mais avec les deux modèles OCR, ouvrir le scan dans l’aperçu.
  Sans orientation mais avec OCR, vérifier la rotation manuelle.
- Déconnecter le réseau, importer les fichiers épinglés depuis une source
  locale approuvée puis refaire l’essai. Un fichier altéré doit être refusé.
