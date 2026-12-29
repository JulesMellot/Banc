# Banc au montage

Pour les monteurs et les étalonneurs. Sur un tournage, voyez [le guide de l'assistant caméra](assistant-camera.md). Un texte en gras est un bouton ou un message de l'écran.

Dans **Ce poste**, choisissez votre langue sous **Langue**.

Banc garde les projets de l'équipe au même endroit sur chaque poste, et envoie aux autres ce que vous y ajoutez. Il n'a pas encore servi avec DaVinci Resolve en conditions réelles : gardez vos habitudes de sauvegarde, et signalez ce qui vous étonne.

[Installer et rejoindre](#installer-et-rejoindre-léquipe) · [Bibliothèque](#relier-resolve-à-la-bibliothèque) · [Ouvrir un projet](#ouvrir-un-projet) · [Fichiers](#ajouter-des-fichiers) · [Rushes](#ajouter-les-rushes-dune-carte) · [Dans Resolve](#retrouver-les-fichiers-dans-resolve) · [Ce qui part](#ce-qui-est-envoyé-à-léquipe-et-quand) · [Originaux](#récupérer-les-originaux) · [Faire de la place](#faire-de-la-place) · [Deux versions](#un-fichier-en-deux-versions) · [Revenir en arrière](#revenir-en-arrière) · [Rendus](#demander-un-rendu) · [Commentaires](#voir-les-commentaires-dun-export-dans-la-timeline) · [Avant de partir](#avant-de-partir) · [Mises à jour](#mettre-banc-à-jour) · [Messages](#ce-que-disent-les-messages)

## Installer et rejoindre l'équipe

L'administrateur vous envoie une invitation. Elle sert une seule fois, pendant 7 jours. Il faut DaVinci Resolve Studio, et le mot de passe d'administrateur de l'ordinateur.

1. Cliquez sur le lien, sur l'ordinateur où vous montez. La page qui s'ouvre reconnaît votre système : cliquez sur le bouton orange. Il télécharge Banc et copie votre invitation.
2. Ouvrez le fichier téléchargé. Sur Mac, glissez Banc dans le dossier Applications, puis ouvrez Banc. L'installateur n'est pas encore signé : votre ordinateur vous avertit. Ne continuez que si le fichier vient bien de cette page.
   - Mac : fermez l'avertissement. Dans Réglages Système > « Confidentialité et sécurité », tout en bas, cliquez sur « Ouvrir quand même ». Le bouton reste là une heure environ.
   - Windows : cliquez sur « Informations complémentaires », puis « Exécuter quand même ».
   - Windows ouvre Banc à la fin de l'installation, si vous laissez la dernière case cochée.
3. Dans Banc, cliquez sur **Commencer**, puis sur **Utiliser l'invitation copiée**. Si l'ordinateur demande si Banc a le droit de coller, acceptez. Vous pouvez aussi revenir à la page et cliquer sur **J'ai installé Banc**.
4. Donnez un nom à ce poste et vérifiez l'équipe affichée, puis cliquez sur **Installer et rejoindre l'équipe** et donnez le mot de passe de l'ordinateur.

![Le premier lancement de Banc : le nom du poste, l'équipe à rejoindre et le bouton qui fait tout](images/rejoindre.png)

Si une étape échoue, cliquez sur **Réessayer** : l'invitation reste valable tant qu'elle n'a pas servi. Si rien ne s'ouvre, cliquez sur **Coller l'invitation à la main**.

Une fois dans l'équipe, Banc vous fait essayer la copie d'une carte. C'est une fausse : rien n'est copié. Retenez la phrase à attendre avant de formater, **Vous pouvez la formater**, puis cliquez sur **Entrer dans Banc**.

Ensuite, **Ce poste** montre **Il reste à faire** : le disque des projets, Resolve, la bibliothèque. Chaque ligne disparaît une fois faite. À la fin, Banc affiche **Ce poste est prêt.**

L'icône de Banc doit rester présente, près de l'horloge ou dans la barre des menus. C'est elle qui travaille quand la fenêtre est fermée : vous pouvez donc fermer la fenêtre avec la croix. Sous Windows, un clic sur l'icône rouvre Banc. Si vous ne la voyez pas, cliquez sur la flèche ^ près de l'horloge, puis glissez l'icône dans la barre. Avec **Quitter**, plus rien ne part ni n'arrive tout seul jusqu'à votre prochaine ouverture de session. Sous GNOME (hors Ubuntu), l'icône demande l'extension « AppIndicator and KStatusNotifierItem Support ».

## Relier Resolve à la bibliothèque

À faire une fois par poste.

> [!WARNING]
> Banc ne voit que les projets de la bibliothèque partagée de l'équipe. Un projet de votre bibliothèque locale n'est ni envoyé, ni sauvegardé, ni suivi.

1. Dans **Ce poste**, si Banc demande **Sur quel disque garder les fichiers des projets ?**, choisissez bien : il ne le demande qu'une fois, et ne sait pas encore déménager.
2. Si vous n'avez jamais ouvert Resolve sur ce poste, ouvrez-le, puis fermez-le. Banc complète ses préférences quand il est fermé. Sous Linux, suivez les consignes de la fenêtre.
3. Rouvrez Resolve. Dans **Ce poste**, sous **Bibliothèque de l'équipe**, Banc affiche quatre valeurs et l'endroit où les coller.

C'est fini quand **Bibliothèque de l'équipe** indique **Resolve est relié**.

## Ouvrir un projet

Choisissez-le à gauche, puis cliquez sur **Ouvrir dans Resolve**. Banc récupère les fichiers légers (proxys, sons, images), lance Resolve et ouvre le projet. Pour en créer un : **Nouveau projet**, un nom, puis **Créer le projet**.

![Un projet dans la fenêtre de Banc](images/projet.png)

Sous **Médias**, une barre pleine est sur votre poste, une barre vide est seulement au NAS.

- Si un autre projet est ouvert, Banc ne le ferme pas sans vous.
- Pour travailler à plusieurs, activez une fois « Multiple User Collaboration », dans le menu Fichier de Resolve. Banc ne peut pas le faire.
- Si Banc vous demande de ne pas ouvrir un projet en même temps que quelqu'un, faites d'abord ce qu'il indique. Sinon, Resolve ferme le projet.
- Si Banc signale deux versions de Resolve, installez la même sur les deux postes. Le projet s'ouvre quand même, mais chacun ne voit pas tout le travail de l'autre.
- Le nom à côté d'un projet dit qui l'a ouvert dans Resolve. C'est une information, pas un verrou.
- Sans Internet, la bibliothèque est inaccessible.

## Ajouter un projet déjà commencé

Pour un projet commencé sans Banc, où que soient ses fichiers. Banc travaille sur une copie : votre projet et ses fichiers de départ ne changent pas.

1. Dans le gestionnaire de projets de Resolve, faites un clic droit sur le projet, puis « Export Project ».
2. Dans Banc, cliquez sur **Ajouter un projet existant**. Choisissez le fichier `.drp`, donnez un nom, puis **Préparer la copie**.
3. Banc ouvre sa copie dans Resolve et montre ce qu'il va copier. Pour des **Fichiers introuvables**, cliquez sur **Chercher dans un dossier**. Si Banc hésite, c'est vous qui choisissez.
4. Sous **Dossiers de vidéos**, cochez ceux qui contiennent des rushes.
5. Cliquez sur **Copier 263 fichiers**. Laissez Resolve ouvert sur ce projet jusqu'à la fin. Vous pouvez fermer la fenêtre de Banc.

Ensuite, travaillez dans la copie, pas dans l'ancien projet. S'il reste quelque chose, la page du projet propose **Voir ce qui reste** ou **Reprendre**. Sous **À faire dans Resolve**, Banc nomme les plans qu'il ne peut pas terminer seul.

## Ajouter des fichiers

Déposez tout sur le projet, dans la fenêtre de Banc : cartes, rushes, sons, images, dossiers entiers. Vous pouvez aussi cliquer sur **Choisir des dossiers** ou **Choisir des fichiers**, sous **Médias**.

1. Banc montre **Où iront ces fichiers**. Rien n'est encore copié.
2. Lisez les lignes en couleur : ce sont celles où Banc devine. Corrigez le jour, la caméra ou la destination.
3. Cliquez sur **Copier ces fichiers**.

Vos sous-dossiers sont gardés, dans le projet comme dans les chutiers. Banc ne touche pas aux fichiers d'origine et n'en remplace aucun : si un nom est déjà pris, il ajoute un numéro. Après une coupure, rebranchez le disque et cliquez sur **Reprendre la copie**.

Des rushes en vrac ne sont pas une carte entière : Banc écrit **Copié, et sur le NAS**, jamais que vous pouvez formater.

### Les dossiers d'un projet

| Dossier | Ce qu'on y trouve |
|---|---|
| `01_RUSHES` | Les rushes, par jour, par caméra et par carte |
| `02_AUDIO` | Les sons. `MUSIC` pour les musiques, `VOICE` pour les voix, `SFX` pour les bruitages |
| `03_GRAPHICS` | Les images |
| `04_VIDEOS` | Les autres vidéos : stock, archives |
| `05_EXPORTS` | Les exports |

Banc les crée tous, et Resolve a les mêmes chutiers. Un son va dans `MUSIC`, `VOICE` ou `SFX` si le nom de son dossier le dit, par exemple « Musiques ». Sinon, il reste dans `02_AUDIO`.

- _Les projets plus anciens_ gardent leurs dossiers : `Rushes`, `Audio`, `Graphics`, `Media` et `Exports`.
- _Un collègue ne voit pas un nouveau projet ?_ Son Banc est trop ancien : le vôtre donne le nom de son poste. Il doit installer la mise à jour.
- _Des fichiers à côté du dossier des exports_, dans `Export` par exemple, ne comptent pas comme des exports. Sous **Exports**, cliquez sur **Ranger dans « Exports »**.

## Ajouter les rushes d'une carte

Ce poste n'a pas besoin de Resolve : l'ordinateur de l'assistant caméra suffit.

1. Dans le projet, sous **Médias**, cliquez sur **Copier une carte** et choisissez la carte. Banc trouve le jour et la caméra, et vous dit où il l'a rangée. Beaucoup de caméras ne disent pas laquelle elles sont : dès la deuxième carte, Banc vous le demande alors, avec la dernière caméra déjà remplie. Vérifiez-la : deux caméras du même modèle donnent les mêmes noms à leurs plans.
2. Laissez la carte branchée. Vous pouvez fermer la fenêtre.
3. Attendez la réponse de Banc, en face de la carte.

> [!CAUTION]
> Ne formatez une carte que lorsque Banc affiche **Vous pouvez la formater** en face d'elle.

![Une carte sauvegardée, une autre qui attend le NAS](images/carte.png)

Il faut pour cela que le NAS de l'équipe soit allumé. Tant qu'il n'a pas tout reçu, Banc écrit **Ne formatez pas, le NAS n'a pas encore tout**. Regardez toujours la fenêtre avant de formater, même après une notification, et lisez la liste des fichiers cachés que Banc n'a pas copiés. Cliquez sur le nom d'une carte pour voir où elle est rangée.

Chaque carte a son dossier : `CARD_01`, puis `CARD_02` pour la suivante de la même caméra. Banc choisit le numéro. Il ne remplace jamais un fichier. Si vous remettez une carte déjà copiée, il la reconnaît et ne copie que ce qui manque.

### Sur un tournage

Chaque plan part dès qu'il est copié et vérifié. Si la caméra fait ses propres proxys, ils partent avant les rushes : le monteur peut commencer tout de suite.

- _La connexion est mauvaise ?_ Avant de copier, cochez **N'envoyer que les proxys pour l'instant**. Banc compte les rushes qui ne sont pas partis. Une fois sur une bonne connexion, cliquez sur **Envoyer les rushes**. D'ici là, ne formatez pas la carte.
- _Banc s'est trompé de jour ou de caméra ?_ Cliquez sur le nom de la carte, puis sur **Changer le jour ou la caméra**. C'est possible tant que l'équipe n'a rien reçu de cette carte, donc surtout sans connexion.
- _Votre caméra n'est pas reconnue ?_ La carte est copiée en entier et vérifiée. Seuls ses proxys ne sont pas reliés aux rushes.

## Retrouver les fichiers dans Resolve

Vous n'avez rien à importer. Quand le projet est ouvert dans Resolve, Banc range ses fichiers dans des chutiers : les rushes par jour, par caméra et par carte, le reste comme vos dossiers. Ceux qui arrivent ensuite, copiés ici ou envoyés par un collègue, y viennent aussi, en quelques minutes.

- _Un plan que vous supprimez, déplacez ou renommez_ reste comme vous l'avez laissé, chez toute l'équipe.
- _Pour un gros projet_, cela peut durer. Continuez à travailler : Resolve se fige parfois quelques secondes. Sous **Dans Resolve**, vous voyez où il en est et vous pouvez l'**Arrêter**, puis **Reprendre le rangement**.
- _Des rushes manquent ?_ S'ils ne sont pas sur votre poste et n'ont pas de proxy, Banc nomme leurs dossiers. Un poste qui les a les range quand il ouvre le projet.

### Monter avant d'avoir les originaux

Certaines caméras font leurs propres proxys, qui arrivent souvent bien avant les rushes. Banc les range aussitôt dans Resolve, et vous montez dessus. Quand un poste qui a les originaux ouvre le projet, Banc les met sous les mêmes plans, sans toucher à vos timelines.

- _Combien il en reste_ : c'est écrit sous **Dans Resolve**. Avant une version finale, cliquez sur **Récupérer ceux de la timeline**, en face des rushes, puis laissez le projet ouvert.
- _Cadre ou son différent_ : une caméra peut filmer plus large que son proxy. Si vous utilisez déjà ces plans, Banc les nomme et attend. **Relier quand même** le fait pour tous : regardez ensuite vos cadrages.
- _Étalonné sur un proxy_ : Banc nomme ces plans une fois l'original en place. Vérifiez leur couleur.
- _Un rendu fait sur des proxys_ a leur qualité. Banc vous prévient quand il commence, le marque dans **Exports**, et ne l'accepte pas dans la file de rendus.

**Faire les proxys** fait ceux qui manquent. Cette fois, Resolve est inutilisable pendant ce temps.

## Retrouver un rush

Dans le projet, sous **Médias**, écrivez ce dont vous vous souvenez dans **Retrouver un rush** : un nom, un jour (`D03` ou `15/08`), une caméra, une carte, un timecode, ou un réglage comme `iso800` ou `35mm`. Avec plusieurs mots, Banc montre les plans qui les ont tous.

Cliquez sur un plan pour le voir et le lire, avec ce que la caméra a écrit dedans : optique, diaphragme, sensibilité, scène et prise.

- _Le plan n'est pas sur votre poste ?_ Cliquez sur **Récupérer le proxy**.
- _La fenêtre ne sait pas le lire ?_ C'est le cas de beaucoup de rushes sans proxy. **Montrer le fichier** ouvre son dossier.
- _Et dans Resolve ?_ Quand un plan arrive dans le Media Pool, Banc remplit les métadonnées que Resolve n'a pas lues seul. Il ne touche jamais à ce que vous avez écrit.
- _Une prise à garder, une remarque ?_ Cliquez sur **Bonne prise** et écrivez dans **Note pour le montage**. Toute l'équipe les voit. Dans Resolve, le plan reçoit un drapeau vert et la note va dans ses commentaires. Un drapeau ou un commentaire que vous y avez mis vous-même n'est jamais remplacé.
- _Un réglage manque ?_ Toutes les caméras ne l'écrivent pas. Banc ne montre que ce qu'il a lu.

## Ce qui est envoyé à l'équipe, et quand

_Tant que Resolve est ouvert_, Banc met à jour tous les projets présents sur votre poste au moins toutes les 5 minutes, puis quand Resolve se ferme. _Resolve fermé_, ce que les autres envoient arrive quand même. Ce que vous ajoutez à la main dans le dossier attend la prochaine mise à jour : le projet le dit et propose **Mettre à jour maintenant**.

| Vous ajoutez | Les autres le reçoivent |
|---|---|
| Un son, une image, une vidéo dans `02_AUDIO`, `03_GRAPHICS` ou `04_VIDEOS` | Tout seul. Vous pouvez le modifier : les anciennes versions restent |
| Un proxy | Tout seul. Il ne change plus une fois envoyé |
| Un rush | Sur demande. Il ne change plus une fois envoyé |
| Un rendu fait dans Resolve | Banc le copie dans `05_EXPORTS` et le publie. Les autres le récupèrent sur demande |
| Un fichier importé d'ailleurs, comme Téléchargements | Banc le copie dans le projet, puis fait pointer le plan vers la copie. Au-delà d'une certaine taille (5 Go d'habitude), il demande d'abord |

- _Banc laisse de côté_ les fichiers cachés, les raccourcis, les suites d'images importées d'ailleurs et les rendus en plusieurs fichiers. Il le dit sous **Fichiers importés d'ailleurs** et **Exports** : copiez-les vous-même dans le dossier du projet.
- _Effacer un fichier du dossier ne l'enlève pas du projet_ : un son ou un proxy revient. Pour l'enlever, ouvrez **Fichiers**, puis **Tous les fichiers**, choisissez-le, et cliquez sur **Retirer du projet**. Un étalonneur ne peut pas le faire.
- Pendant un rendu, votre poste n'envoie rien.

## Récupérer les originaux

Les rushes et les exports des autres n'arrivent pas tout seuls.

- _Ceux d'une timeline_ : affichez-la dans Resolve, puis cliquez sur **Récupérer ceux de la timeline**, en face des rushes. Banc montre la taille avant de commencer.
- _Tous, et ceux qui viendront_ : sous le nom du projet, en face de **Sur ce poste**, choisissez **Tout**. Banc montre la taille avant de commencer, et s'arrête avant de remplir le disque.

Après une coupure, **Reprendre** continue là où Banc s'est arrêté. Un fichier qui n'est ni au NAS ni sur un poste allumé doit attendre.

## Faire de la place

Sous le nom de chaque projet, **Sur ce poste** dit ce que Banc garde ici. Le choix ne vaut que pour ce projet et ce poste.

| Vous choisissez | Ce qu'il y a sur votre poste |
|---|---|
| **Tout** | Rushes, proxys, sons, images et exports, avec ceux que l'équipe ajoute |
| **Proxys seulement** | Les proxys, les sons et les images. C'est le réglage de départ. Les rushes que vous copiez ici restent jusqu'à ce que vous cliquiez sur **Les supprimer d'ici** |
| **Rien** | Plus rien, et Banc n'y récupère plus rien |

1. Fermez le projet dans Resolve.
2. Choisissez, puis cliquez sur le bouton qui dit combien Banc va supprimer. Vous pouvez fermer la fenêtre : il continue seul. Pour un gros projet, cela prend quelques minutes.

- _Avant chaque suppression_, le NAS prouve qu'il a le fichier. Ce qu'il n'a pas reste ici, et Banc le nomme. Les autres postes ne perdent rien.
- _Attention_ : le NAS peut devenir la seule copie de ces fichiers.
- _Pour revenir_, choisissez **Tout** ou **Proxys seulement**, ou cliquez sur **Ouvrir dans Resolve** : Banc demande quoi récupérer. Le projet dans Resolve n'a pas bougé.
- _Une carte pas encore à l'abri_ garde ses fichiers ici. Une fois ses fichiers supprimés de ce poste, Banc ne dit plus **Vous pouvez la formater**, puisqu'il n'y a plus deux copies.
- _Un projet archivé_ peut quitter votre poste tout seul, si l'administrateur l'a choisi. Sinon, le projet propose de **Libérer cette place**.
- _Ne faites pas ce ménage à la main_ : Banc ne vérifierait rien.

## Un fichier en deux versions

Vous et un collègue avez modifié le même fichier. Banc garde les deux : la première publiée garde le nom, l'autre devient par exemple `logo (Paul, 11-11).png`. Ouvrez-les, gardez la bonne sous le nom d'origine, puis retirez l'autre avec **Retirer du projet**.

## Revenir en arrière

- _Un fichier_ : **Fichiers**, puis **Tous les fichiers**. Choisissez-le, puis **Reprendre** devant la bonne version.
- _Le montage_ : **Versions**, puis **Reprendre** devant la bonne. Banc en fait un nouveau projet, et le projet actuel ne change pas. Banc fait une version quand vous fermez le projet, et au plus une par quart d'heure. Avant une étape importante, cliquez sur **Garder une version maintenant**.

## Demander un rendu

1. Ouvrez le projet dans Resolve. Dans Banc, sous **Exports**, cliquez sur **Demander un rendu**.
2. Choisissez la timeline, le préréglage, le moment et le lieu, puis **Demander**. Vous pouvez continuer à monter.
3. Suivez-le dans **Rendus**, en bas à gauche. Le fichier arrive dans les exports.

La machine qui rend doit avoir _un préréglage du même nom_. Si rien ne démarre, cliquez sur **Qui peut le faire ?**

Pour que votre poste fasse aussi les rendus des autres, cochez **Faire aussi les rendus des autres quand personne n'utilise ce poste**, dans **Rendus**.

## Voir les commentaires d'un export dans la timeline

Quand quelqu'un a commenté un export dans son navigateur, Banc peut poser ses remarques dans votre timeline : un marqueur par commentaire, et ses dessins sur une piste à part.

1. Dans Resolve, ouvrez le projet et affichez la timeline.
2. Dans Banc, sous **Exports**, cliquez sur **Voir ce qu'il y a à ajouter**. Rien ne change encore.
3. Lisez les avertissements : si le montage a bougé depuis l'export, les marqueurs peuvent être décalés. Si Banc demande le **Début de l'export**, répondez, puis cliquez sur **Utiliser ce début**.
4. Cliquez sur **Ajouter à la timeline**, et ne touchez pas à Resolve pendant ce temps.

- Un marqueur rouge est à faire, un vert est fait. Les réponses sont dans sa note.
- De nouveaux commentaires ? Recommencez : Banc n'ajoute que ce qui manque. Un marqueur que vous avez modifié reste comme vous l'avez laissé.
- _Avant un rendu fait à la main_, désactivez la piste « Banc review », sinon les dessins seront dans le fichier. Les rendus demandés à Banc ne les montrent pas.
- **Retirer ce que Banc a ajouté** enlève ces marqueurs et ces dessins, et rien d'autre.
- Vos collègues voient les dessins après quelques minutes.

## Avant de partir

- _Votre poste doit rendre cette nuit_ : fermez Resolve, laissez votre session ouverte et empêchez la mise en veille. Vous pouvez verrouiller l'écran. Resolve resté ouvert, aucun rendu ne démarre.
- _Vous éteignez_ : dans **Ce poste**, cliquez sur **Vérifier avant d'éteindre**, puis attendez **Vous pouvez éteindre cet ordinateur.** Lisez la suite du message : des rushes peuvent encore n'être que chez vous.

## Mettre Banc à jour

Banc annonce chaque nouvelle version. Cliquez sur **Installer la mise à jour** et fermez Resolve. Cela prend environ une minute. Si la nouvelle version ne démarre pas, l'ancienne revient.

Pour Resolve, _attendez que Banc le demande_, puis cliquez sur **Installer cette version**. Une version plus récente peut rendre la bibliothèque illisible pour toute l'équipe. Le jour d'un changement, quittez Resolve : fermer le projet ne suffit pas.

## Les notifications

Banc vous prévient une fois quand un rendu se termine ou échoue, quand un fichier existe en deux versions, quand une carte est sauvegardée et quand un export d'un de vos projets reçoit des commentaires. Il vous prévient aussi si des dessins du client apparaissent dans un rendu que vous venez de lancer. Sur Mac, elles portent le nom de l'éditeur de script : autorisez-les sous ce nom dans Réglages Système > Notifications. Sinon, le texte reste sur l'icône de Banc.

## Ce que disent les messages

| Message | Que faire |
|---|---|
| **Banc ne répond pas** | Attendez une minute. Sinon, **Redémarrer Banc** |
| **Resolve n'atteint plus la bibliothèque de l'équipe…** | Laissez Resolve ouvert et vérifiez Internet. Vos derniers changements peuvent ne pas être enregistrés |
| **Le disque des projets n'est pas branché…** | Rebranchez-le. Banc n'a rien supprimé |
| **Ce poste a Resolve…** | Installez la version demandée avec le bouton de Banc |
| **Il manque des logiciels de l'équipe sur ce poste…** | Fermez Resolve et regardez **Plugins et polices**, dans **Ce poste** |
| **Resolve ne répond pas…** | Cherchez une question ouverte dans Resolve et répondez-y |
| **Un fichier en deux versions** | Voir [plus haut](#un-fichier-en-deux-versions) |
| Un fichier « est différent du fichier publié » | Un rush, un proxy ou un export a changé ici. Rangez votre fichier ailleurs, puis récupérez celui de l'équipe |
| **J'ai vérifié, reprendre** | Vérifiez d'abord dans Resolve ce que décrit le message |
| **Ce projet est archivé…** | Demandez à l'administrateur de le rouvrir |
| **Ce poste a été retiré de l'équipe par un administrateur.** | Demandez-lui une nouvelle invitation. Vos fichiers sont toujours là |

Pour tout autre message, faites une capture et envoyez-la à l'administrateur.
