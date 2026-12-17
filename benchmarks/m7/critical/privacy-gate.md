# Contrôle de non-régression de confidentialité

**M7 · Campagne externe et Presidio** exécute deux étapes distinctes. La
campagne mesure les versions de base et candidate sur le même runner et
les mêmes 3 143 textes publics approuvés. Le job **Confidentialité ·
non-régression** lit les rapports archivés, vérifie les empreintes des
corpus, de l’ensemble exact des documents et des modèles, puis applique la
politique de confidentialité. Une campagne qui produit un rapport
valide n'est donc pas nécessairement verte du point de vue du risque.

Le corpus est préparé par l’adaptateur de la branche de référence. Sur les
PR ultérieures, la politique est lue dans cette même branche quand elle
existe. Pour faire appliquer le verdict par GitHub au bouton de fusion,
configurer séparément ce contrôle comme vérification requise ou dans un
ruleset ; le workflow ne modifie pas les paramètres du dépôt.

Échec si un export commun introduit ou aggrave un résidu critique, même
si une autre occurrence de la même catégorie est corrigée en même temps.
Le contrôle exige les intervalles annotés et leurs états (jamais les valeurs) :
un rapport manquant, partiel ou incomparable échoue.
Le contrôle échoue aussi si un
nouvel export laisse une fuite critique, si une restauration échoue, si le
dictionnaire perd son intégrité, si une revue explicitement requise par
une fixture est contournée, ou si une nouvelle erreur apparaît. Une
perte de couverture des exports existants, une fusion d'identités ou une
perte de texte métier annoté nouvellement introduites sont également
bloquantes. Les cas historiques inchangés restent comptés mais ne
bloquent pas. Une garde qui bloque l’export n’a pas échoué : un nouveau
blocage parmi les anciens exports est jugé au titre de la couverture.

Le rejeu des rapports GitHub Actions archivés de M7.0 et de la
première version M7.1 donne **17 échecs** (15 OpenPII et 2 Gretel) sur
3 143 paires, tous dans la catégorie « fuite critique dans un document
nouvellement exportable ». Les 11 erreurs historiques inchangées restent
visibles sans créer de faux échec. La politique de test n'affaiblit aucune
garde du moteur.

Pour reproduire hors CI :

```bash
python3 benchmarks/m7/critical/privacy_gate.py reference.json candidat.json \
  --expect-corpus-sha256 b39943b9630b5c0518bfbfa2076959809cd293c671bf6ddfa33f858617dd966f \
  --expect-document-set-sha256 ba7421557381db0159723f6a350f50c2595e668a5f3b091dc8b81401b4ecb027 \
  --require-occurrences --json verdict.json --markdown verdict.md
```

Le code de sortie est 1 pour une régression, 2 pour une preuve absente ou
incomparable. Seuls agrégats, catégories et identifiants techniques sont
archivés ; ni texte, ni valeurs sensibles. Ce contrôle ne prouve pas
l’absence de fuite hors des annotations. Le [lot indépendant v2](blind-v2/)
mesure séparément le texte métier à conserver, absent des corpus publics.
