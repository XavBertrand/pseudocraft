# PseudoCraft 0.2.0 — à lire avant de commencer

PseudoCraft cache les noms et les informations personnelles d'un document avant
que vous le confiiez à une IA, puis remet les vrais noms dans la réponse. Tout
se passe sur votre ordinateur. Il faut Windows 11 (64 bits).

Relisez toujours la copie avant de la partager : PseudoCraft peut laisser
passer un nom.

## 1. Ouvrir l'application

Faites un clic droit sur le fichier ZIP, choisissez « Extraire tout… », puis,
dans le dossier extrait, ouvrez PseudoCraft.exe. Ne l'ouvrez pas depuis
l'intérieur du ZIP et ne déplacez pas ce fichier hors de son dossier.

Extrayez-le dans un dossier que vous pouvez modifier, par exemple dans
Documents : PseudoCraft en a besoin pour se mettre à jour.

## 2. Si Windows affiche un avertissement

L'application n'est pas signée. Windows peut afficher « Windows a protégé votre
ordinateur », avec un éditeur inconnu.

Vérifiez d'abord que votre ZIP est bien celui qui a été publié. Ouvrez
PowerShell dans le dossier du ZIP (clic droit, « Ouvrir dans le Terminal ») et
tapez :

    Get-FileHash .\PseudoCraft-0.2.0-Windows-x64.zip

La suite de lettres et de chiffres affichée (majuscules ou minuscules) doit
être exactement celle de la page de téléchargement. Si elle diffère, supprimez
le fichier. Si elle est identique, cliquez sur « Informations complémentaires »,
puis sur « Exécuter quand même ».

Si ce bouton n'existe pas, ou si l'ordinateur est géré par un service
informatique, demandez-lui. Ne désactivez aucune protection de Windows.

## 3. S'il manque un composant de Microsoft

Au démarrage, PseudoCraft le dit. Installez alors, depuis Microsoft :

- Visual C++, la version 64 bits (x64), pas x86 :
  https://aka.ms/vs/17/release/vc_redist.x64.exe
- WebView2 :
  https://developer.microsoft.com/fr-fr/microsoft-edge/webview2/

## 4. Installer les modèles (une seule fois)

Au premier démarrage, cliquez sur Tout installer. Environ 2 Go sont
téléchargés. Ces fichiers sont seulement reçus : aucun document n'est envoyé.
Sur un réseau filtré, il faut autoriser github.com, *.githubusercontent.com,
huggingface.co, *.huggingface.co et *.hf.co.

## 5. Les trois étapes

Créez un dossier par affaire.

1. Anonymiser un document : déposez-le, vérifiez ce qui est proposé, puis
   enregistrez la copie. Votre fichier d'origine n'est pas modifié.
2. Écrire à l'IA : rédigez votre question avec les vrais noms, ils sont
   remplacés avant que vous la copiiez.
3. Retrouver les vrais noms : collez la réponse de l'IA, ou ouvrez sa
   réponse au format Word.

Fichiers acceptés :

- TXT : encodé en UTF-8, 1 Mo au plus.
- Word (.docx) : 20 Mo au plus, sans macros ni mot de passe ; la copie est
  un fichier texte Markdown (.md), sans les images ni la mise en page.
- PDF : 32 pages et 16 Mo au plus ; la copie est en Markdown. Vérifiez les
  pages numérisées : leur lecture peut se tromper.
- Enregistrements (M4A, MP3, WAV, AAC) : 3 heures et 2 Go au plus. La
  transcription contient des erreurs, surtout sur les noms : relisez-la.

## 6. Où sont vos données

Vos dossiers et leurs correspondances sont sur ce PC, dans
%LOCALAPPDATA%\PseudoCraft, protégés par votre compte Windows. Les modèles sont
dans %USERPROFILE%\.pseudocraft. Une copie ne retrouve ses vrais noms que sur
cet ordinateur, avec ce compte. Supprimer un dossier dans l'application efface
ses correspondances pour de bon.

## 7. Mettre à jour

Au démarrage, PseudoCraft demande à GitHub s'il existe une version plus
récente. GitHub voit l'adresse de votre connexion ; aucun document, dossier ni
identifiant n'est envoyé. Vous pouvez couper cette recherche dans Réglages, et
la lancer vous-même avec « Vérifier maintenant ».

Quand une version est annoncée :

1. Cliquez sur Mettre à jour et attendez que PseudoCraft dise qu'elle est
   prête.
2. Fermez PseudoCraft, puis rouvrez PseudoCraft.exe.

Si la nouvelle version ne démarre pas, PseudoCraft revient à la précédente.
Le dossier de PseudoCraft doit être modifiable : s'il ne l'est pas,
déplacez-le, par exemple dans Documents.

Sur un réseau filtré, il faut autoriser api.github.com, github.com et
*.githubusercontent.com. La mise à jour reconnaît les certificats de Windows,
y compris ceux ajoutés par un service informatique, et les variables
d'environnement de proxy, mais pas le proxy système de Windows : si seul ce
réglage permet de sortir, mettez à jour à la main.

### À la main

À faire une fois si vous avez la version 0.1.0, ou si la mise à jour
automatique échoue : fermez PseudoCraft, téléchargez le nouveau ZIP, vérifiez-le
(section 2), extrayez-le dans un autre dossier et ouvrez-y PseudoCraft.exe.
Vos dossiers et les modèles sont retrouvés. Vous pouvez ensuite supprimer
l'ancien dossier.

Licences : `_application\licenses`.
