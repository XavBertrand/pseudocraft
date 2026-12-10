# M8 · Comparaison A/B/C sous Windows

Ce banc reste hors CI des PR. Il n'est pas activé dans la branche
d'outillage. Après qualification Windows native du candidat exact, préparer
la branche dédiée `bench/m8-abc-windows` et y copier
`tools/m8/m8-abc-windows.workflow.yml.example` dans
`.github/workflows/m8-abc-windows.yml`. Copier
`tools/m8/windows-abc-plan.example.json` vers
`tools/m8/windows-abc-plan.json` et renseigner le SHA de 40 caractères
et l'identifiant du run Windows véritablement vert. Le push de cette seule
branche démarre le banc. Aucun autre événement n'est abonné.

Le job recontrôle via l'API GitHub le succès des contrôles WebView2 et des
deux rôles Qwen. S'agissant d'un run de PR, il vérifie les parents du
commit de fusion, puis exige un arbre identique au candidat ; sinon, une
qualification native sur le SHA direct est nécessaire. Le modèle GLiNER,
ses fichiers, la roue et les DLL ORT et le Qwen publié sont des actifs
publics épinglés et vérifiés. A, B et C tournent sur le même Windows hôte.

- A : moteur historique `f34323d0a75c843199358a713adf39986d695202`.
- B : moteur M8 sur le SHA validé, sans LLM.
- C : même SHA, les deux APIs progressives M8.10 avec le vrai Qwen.

L'évaluateur est le seul fichier superposé à chaque moteur isolé. Il
rejoue analyse, préparation, garde, réécriture, écriture/lecture du
vrai TXT et restauration avec le dictionnaire restauré. Aucune décision
de revue n'est fabriquée. Les suggestions C ne mutent aucun rapport.
L'égalité des exports B/C est contrôlée par empreinte, et les blocages
restent distincts des protections observées. Les mesures d'identité
prennent les groupes du plan reliés à des plages réellement remplacées ;
les masques neutres et absences d'export sont des abstentions. La
couverture des fenêtres mesure les octets examinés, pas une promesse
d'exhaustivité des données sensibles. Ce banc ne requalifie ni DPAPI,
ni la publication native, ni WebView2.

Ordre attendu : `development-smoke` (deux premiers documents figés),
puis `validation-after-smoke` si nécessaire. Pour l'évaluation finale du
même candidat gelé, l'option explicite
`independent-qualification-after-smoke` ouvre le lot indépendant
**après** preuve native et smoke ; elle n'est jamais utilisée pour
ajuster les règles. Aucun plan actif ni source privée n'est livré.

Les artefacts autorisés (90 jours) contiennent uniquement des statistiques,
des intervalles publics et des empreintes. Ni documents, ni TXT écrits,
ni prompts, ni sorties brutes du modèle, ni poids ni paquet natif.

Vérification locale sans moteur ni accès au lot indépendant :

```sh
python3 -m unittest discover -s benchmarks/legal-fr-synth -p test_run_m8_abc.py
python3 benchmarks/legal-fr-synth/run_m8_abc.py prepare --partition development --out /tmp/abc-dev.json
```
