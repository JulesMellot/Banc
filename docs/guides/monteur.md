# Banc au montage

Pour les monteurs et les étalonneurs. Un texte en gras est un bouton ou un message de l'écran.

Banc garde les projets de l'équipe au même endroit sur chaque poste, et envoie aux autres ce que vous y ajoutez. Il n'a pas encore servi avec DaVinci Resolve en conditions réelles : gardez vos habitudes de sauvegarde, et signalez ce qui vous étonne.

[Installer et rejoindre](#installer-et-rejoindre-léquipe) · [Bibliothèque](#relier-resolve-à-la-bibliothèque) · [Ouvrir un projet](#ouvrir-un-projet) · [Rushes](#ajouter-les-rushes-dune-carte) · [Ce qui part](#ce-qui-est-envoyé-à-léquipe-et-quand) · [Originaux](#récupérer-les-originaux) · [Faire de la place](#faire-de-la-place) · [Deux versions](#un-fichier-en-deux-versions) · [Revenir en arrière](#revenir-en-arrière) · [Rendus](#demander-un-rendu) · [Avant de partir](#avant-de-partir) · [Mises à jour](#mettre-banc-à-jour) · [Messages](#ce-que-disent-les-messages)

## Installer et rejoindre l'équipe

L'administrateur vous envoie une invitation. Elle sert une seule fois, pendant 7 jours. Il faut DaVinci Resolve Studio, et le mot de passe d'administrateur de l'ordinateur.

1. Téléchargez Banc sur la [page des versions](https://github.com/JulesMellot/Banc/releases/latest) : `.dmg` pour un Mac (`aarch64` pour une puce Apple, `x64` pour Intel), `.exe` pour Windows, `.deb` ou `.rpm` pour Linux. Sur Mac, glissez Banc dans le dossier Applications.
2. Ouvrez-le. L'installateur n'est pas encore signé : votre ordinateur vous avertit. Ne continuez que si le fichier vient bien de cette page.
   - Mac : fermez l'avertissement. Dans Réglages Système > « Confidentialité et sécurité », tout en bas, cliquez sur « Ouvrir quand même ». Le bouton reste là une heure environ.
   - Windows : cliquez sur « Informations complémentaires », puis « Exécuter quand même ».
3. Si Banc affiche **Installer Banc sur ce poste**, cliquez sur **Installer** et donnez le mot de passe de l'ordinateur.
4. Cliquez sur le lien d'invitation, puis sur **Rejoindre**. Si le lien n'ouvre rien, collez l'adresse et la clé reçues avec lui.

La fenêtre affiche alors **Relié au serveur**.

![La fenêtre de Banc, avec les cases où coller l'adresse et la clé](images/rejoindre.png)

L'icône de Banc doit rester présente, près de l'horloge ou dans la barre des menus. C'est elle qui travaille quand la fenêtre est fermée. Avec **Quitter**, plus rien ne part ni n'arrive tout seul jusqu'à votre prochaine ouverture de session. Sous GNOME (hors Ubuntu), l'icône demande l'extension « AppIndicator and KStatusNotifierItem Support ».

## Relier Resolve à la bibliothèque

À faire une fois par poste.

> [!WARNING]
> Banc ne voit que les projets de la bibliothèque partagée de l'équipe. Un projet de votre bibliothèque locale n'est ni envoyé, ni sauvegardé, ni suivi.

1. Dans Banc, cliquez sur **Synchroniser** sous un projet. Si Banc demande **Sur quel disque garder les fichiers des projets ?**, choisissez bien : il ne le demande qu'une fois, et ne sait pas encore déménager.
2. Si vous n'avez jamais ouvert Resolve sur ce poste, ouvrez-le, puis fermez-le. Banc complète ses préférences quand il est fermé. Sous Linux, suivez les consignes de la fenêtre.
3. Rouvrez Resolve. Banc affiche quatre valeurs et l'endroit où les coller.

C'est fini quand Banc affiche **Ce poste est relié à la bibliothèque de l'équipe.**

## Ouvrir un projet

Cliquez sur **Ouvrir dans Resolve**. Banc récupère les fichiers légers (proxies, sons, images), lance Resolve et ouvre le projet. Pour un nouveau projet, donnez un nom puis cliquez sur **Créer le projet**.

![Un projet dans la fenêtre de Banc](images/projet.png)

- Si un autre projet est ouvert, Banc ne le ferme pas sans vous.
- Pour travailler à plusieurs, activez une fois « Multiple User Collaboration », dans le menu Fichier de Resolve. Banc ne peut pas le faire.
- **Ouvert dans Resolve par…** est une information, pas un verrou.
- Sans Internet, la bibliothèque est inaccessible.

## Ajouter les rushes d'une carte

1. Sous le projet, cliquez sur **Ajouter des rushes**. Choisissez la carte, le jour et la caméra, puis **Copier et vérifier**.
2. Laissez la carte branchée. Vous pouvez fermer la fenêtre.
3. Attendez le message de Banc.

> [!CAUTION]
> Ne formatez la carte que lorsque Banc affiche **Deux copies vérifiées, vous pouvez formater la carte.**

![Une carte sauvegardée, une autre qui attend le dépôt](images/carte.png)

Il faut pour cela que le dépôt, le NAS de l'équipe, soit allumé. Tant qu'il n'a pas tout reçu, Banc écrit **Ne formatez pas la carte.** Regardez toujours la fenêtre avant de formater, même après une notification, et lisez la liste des fichiers cachés que Banc n'a pas copiés.

Chaque carte a son dossier : `Carte01`, puis `Carte02` pour la suivante de la même caméra. Banc choisit le numéro et vous le montre avant la copie. Il ne remplace jamais un fichier. Si vous remettez une carte déjà copiée, il la reconnaît et ne copie que ce qui manque.

Ensuite, avec le projet ouvert dans Resolve, **1. Importer les rushes dans Resolve** les range par jour, par caméra et par carte. **2. Préparer les proxies** fait les proxies manquants : Resolve est inutilisable pendant ce temps.

## Ce qui est envoyé à l'équipe, et quand

_Tant que Resolve est ouvert_, Banc regarde tous les projets déjà synchronisés sur votre poste au moins toutes les 5 minutes, puis une dernière fois quand Resolve se ferme. Resolve fermé, rien ne part tout seul : cliquez sur **Synchroniser**.

| Vous ajoutez | Les autres le reçoivent |
|---|---|
| Un son, une image, une vidéo dans `Audio`, `Graphics` ou `Media` | Tout seul. Vous pouvez le modifier : les anciennes révisions restent |
| Un proxy | Tout seul. Il ne change plus une fois envoyé |
| Un rush | Sur demande. Il ne change plus une fois envoyé |
| Un rendu fait dans Resolve | Banc le copie dans `Exports` et le publie. Les autres le récupèrent sur demande |
| Un fichier importé d'ailleurs, comme Téléchargements | Banc le copie dans le projet, puis fait pointer le plan vers la copie. Au-delà d'une certaine taille (5 Go d'habitude), il demande d'abord |

- _Banc laisse de côté_ les fichiers cachés, les raccourcis, les suites d'images importées d'ailleurs et les rendus en plusieurs fichiers. Il liste les derniers sous **Fichiers importés d'ailleurs** et **Exports** : copiez-les vous-même dans le dossier du projet.
- _Effacer un fichier du dossier ne l'enlève pas du projet_ : un son ou un proxy revient. Pour l'enlever, ouvrez **Fichiers et historique**, choisissez le fichier, puis **Retirer du projet**. Un étalonneur ne peut pas le faire.
- Pendant un rendu, votre poste n'envoie rien.

## Récupérer les originaux

Les rushes et les exports des autres n'arrivent pas tout seuls.

- _Ceux d'une timeline_ : affichez-la dans Resolve, puis cliquez sur **Récupérer les originaux de cette timeline**. Banc montre la taille avant de commencer.
- _Tous_ : cliquez sur **Récupérer les fichiers absents de ce poste…**

Après une coupure, **Reprendre** continue là où Banc s'est arrêté. Un fichier qui n'est ni au dépôt ni sur un poste allumé doit attendre.

## Faire de la place

1. Fermez le projet dans Resolve, attendez une minute, puis cliquez sur **Libérer de l'espace**.
2. Lisez la liste, puis cliquez sur **Supprimer de ce poste…**

Banc ne supprime que ce que le dépôt prouve avoir. Pour un rush, il exige aussi une autre machine. Les autres postes ne perdent rien, et vous pourrez tout récupérer. _Ne faites pas ce ménage à la main_ : Banc ne vérifierait rien.

## Un fichier en deux versions

Vous et un collègue avez modifié le même fichier. Banc garde les deux : la première publiée garde le nom, l'autre devient par exemple `logo (Paul, 11-11).png`. Ouvrez-les, gardez la bonne sous le nom d'origine, puis retirez l'autre avec **Retirer du projet**.

## Revenir en arrière

- _Un fichier_ : **Fichiers et historique**, choisissez-le, puis **Restaurer** devant la bonne révision.
- _Le montage_ : **Versions**, puis **Restaurer dans un nouveau projet**. Le projet actuel ne change pas. Banc fait une version quand vous fermez le projet, et au plus une par quart d'heure. Avant une étape importante, cliquez sur **Créer une version maintenant**.

## Demander un rendu

1. Ouvrez le projet dans Resolve, puis cliquez sur **Demander un rendu**.
2. Choisissez la timeline, le préréglage, le moment et le lieu, puis **Demander**. Vous pouvez continuer à monter.
3. Suivez-le dans **Rendus de l'équipe**. Le fichier arrive dans les exports.

La machine qui rend doit avoir _un préréglage du même nom_. Si rien ne démarre, cliquez sur **Quelle machine peut le faire ?**

Pour que votre poste fasse aussi les rendus des autres, cochez **Ce poste fait aussi les rendus des autres quand personne ne l'utilise**.

## Avant de partir

- _Votre poste doit rendre cette nuit_ : fermez Resolve, laissez votre session ouverte et empêchez la mise en veille. Vous pouvez verrouiller l'écran. Resolve resté ouvert, aucun rendu ne démarre.
- _Vous éteignez_ : cliquez sur **Publier avant d’éteindre**, puis attendez **Vous pouvez éteindre cet ordinateur.** Lisez la suite du message : des rushes peuvent encore n'être que chez vous.

## Mettre Banc à jour

Banc annonce chaque nouvelle version. Cliquez sur **Installer la mise à jour** et fermez Resolve. Cela prend environ une minute. Si la nouvelle version ne démarre pas, l'ancienne revient.

Pour Resolve, _attendez que Banc le demande_, puis cliquez sur **Installer cette version**. Une version plus récente peut rendre la bibliothèque illisible pour toute l'équipe. Le jour d'un changement, quittez Resolve : fermer le projet ne suffit pas.

## Les notifications

Banc vous prévient une fois quand un rendu se termine ou échoue, quand un fichier existe en deux versions et quand une carte est sauvegardée. Sur Mac, elles portent le nom de l'éditeur de script : autorisez-les sous ce nom dans Réglages Système > Notifications. Sinon, le texte reste sur l'icône de Banc.

## Ce que disent les messages

| Message | Que faire |
|---|---|
| **Le service Banc ne répond pas** | Attendez une minute. Sinon, **Redémarrer le service** |
| **Resolve n'atteint plus la bibliothèque de l'équipe…** | Laissez Resolve ouvert et vérifiez Internet. Vos derniers changements peuvent ne pas être enregistrés |
| **Le volume Banc est introuvable…** | Rebranchez son disque. Banc n'a rien supprimé |
| **Ce poste a Resolve…** | Installez la version demandée avec le bouton de Banc |
| **Il manque sur ce poste des paquets de l'équipe…** | Fermez Resolve et regardez **Paquets**, en bas de la fenêtre |
| **Resolve ne répond pas…** | Cherchez une question ouverte dans Resolve et répondez-y |
| **Un fichier en deux versions** | Voir [plus haut](#un-fichier-en-deux-versions) |
| Un fichier « est différent du fichier publié » | Un rush, un proxy ou un export a changé ici. Rangez votre fichier ailleurs, puis récupérez celui de l'équipe |
| **J'ai vérifié, reprendre** | Vérifiez d'abord dans Resolve ce que décrit le message |
| **Ce projet est archivé…** | Demandez à l'administrateur de le rouvrir |
| **Ce poste a été retiré de l'équipe par un administrateur.** | Demandez-lui une nouvelle invitation. Vos fichiers sont toujours là |

Pour tout autre message, faites une capture et envoyez-la à l'administrateur.
