# Administrer Banc

Pour la personne qui installe Banc et s'occupe de l'équipe. Un texte en gras est un bouton ou un message de l'écran. Donnez aux autres le [guide du monteur](monteur.md).

Pour changer de langue, utilisez le menu en haut de la page, dès la connexion.

Banc n'a pas encore servi avec DaVinci Resolve en conditions réelles. Commencez par des projets sans importance, et gardez vos sauvegardes habituelles.

[Mettre en place](#mettre-en-place) · [Inviter](#inviter-quelquun) · [Logiciels](#installer-des-plugins-et-des-polices) · [Version de Resolve](#changer-la-version-de-resolve) · [Ne rien perdre](#savoir-si-on-peut-perdre-quelque-chose) · [Sauvegardes](#les-sauvegardes-du-serveur) · [Archiver, supprimer](#archiver-ou-supprimer-un-projet) · [Départs et pertes](#une-machine-est-perdue-ou-quelquun-part) · [Mises à jour](#mettre-à-jour) · [Problèmes](#en-cas-de-problème)

## Mettre en place

Dans cet ordre. Il vous faut un serveur, un nom de domaine et un NAS qui fait tourner Docker. Une fois votre compte créé, l'accueil de l'administration web rappelle les étapes 3 à 5.

1. _Le serveur._ Suivez [son guide d'installation](../../packaging/server/README.md). Activez aussi [la bibliothèque partagée](../../packaging/server/README.md#the-shared-resolve-library) : sans elle, personne ne peut ouvrir un projet depuis Banc.
2. _Votre compte._ Ouvrez l'adresse du serveur en `https://`, saisissez le code d'installation, votre nom et un mot de passe. C'est le seul compte de l'administration web. Dans **Réglages**, puis **Connexion**, vous pouvez activer la **Double authentification** et **Changer le mot de passe**.
3. _La clé d'administration._ Installez Banc sur votre poste ([les avertissements à passer](monteur.md#installer-et-rejoindre-léquipe)). Dans **Ce poste** (ou en bas de la fenêtre, avant de rejoindre l'équipe), cliquez sur **Clé d'administration**, puis **Créer la clé**. Recopiez le code de secours. Enregistrez ensuite la clé sur le serveur, avec votre compte web.
4. _Le NAS._ Cliquez sur **Inviter le NAS**, puis suivez [le guide du NAS](../../packaging/depot/README.md). Prévoyez de la place pour tous les fichiers de l'équipe.
5. _Votre poste._ Invitez-vous, avec le rôle **Administrateur**, et rejoignez l'équipe.
6. _Les modèles._ Dans **Projets**, puis **Modèles de projet**, préparez le format d'image, la cadence, les couleurs et le format des proxys des nouveaux projets. Ce qui reste sur **Réglage de Resolve** n'est pas touché.

> [!CAUTION]
> Gardez le code de secours hors de ce poste, du serveur et du NAS, sur papier ou dans un gestionnaire de mots de passe. Lui seul ouvre les sauvegardes du serveur et remplace une clé perdue. Personne ne peut le retrouver pour vous. Quiconque le possède peut installer des logiciels sur les postes.

## Inviter quelqu'un

Dans **Équipe**, cliquez sur **Inviter quelqu'un**. Donnez le nom, le rôle et la machine, puis cliquez sur **Créer l'invitation**. Copiez le lien tout de suite : il ne s'affiche qu'une fois. Il sert à une seule machine, pendant 7 jours. Il ouvre une page qui aide la personne à installer Banc puis à rejoindre l'équipe. Il doit commencer par `https://julesmellot.github.io/Banc/`. S'il commence par `banc://`, la page ne répondait pas : la personne doit installer Banc avant de cliquer.

Pour voir ce que cette personne verra, ouvrez **Ce poste** dans Banc : sur la ligne **Premier lancement**, cliquez sur **Revoir**. C'est une démonstration, rien ne change sur votre poste. **Passer** la quitte à tout moment.

- **Monteur** et **Étalonneur** ont presque les mêmes droits. L'étalonneur ne peut pas retirer un fichier d'un projet.
- **Assistant caméra** est fait pour la personne qui dépose les rushes d'un tournage. Resolve ne lui est pas demandé, et Banc s'ouvre chez elle sur les cartes du jour. Envoyez-lui [son guide](assistant-camera.md). Elle ne peut ni retirer un fichier, ni demander un rendu.
- **Administrateur** permet en plus d'annuler les rendus des autres. Ce rôle ne donne ni accès à l'administration web, ni la clé.
- Une **Machine de rendu** passe avant les autres postes pour les rendus. Il faut aussi y cocher **Faire aussi les rendus des autres quand personne n'utilise ce poste**, dans **Rendus**, fermer Resolve et laisser une session ouverte.
- Pour changer le rôle plus tard, ouvrez la machine dans **Équipe** et choisissez-le à côté du nom de la personne. Son poste le sait aussitôt.
- Toute l'équipe voit tous les projets.

## Installer des plugins et des polices

1. Dans **Logiciels**, déposez les fichiers. Banc regarde leur nom et leur contenu pour savoir ce que c'est. S'il n'est pas sûr, il pose la question, et rien ne se publie avant votre réponse.
2. Ouvrez un logiciel pour changer sa version, ses systèmes, ou s'il est obligatoire. Cliquez sur **Enregistrer**.
3. De retour dans **Logiciels**, cliquez sur **Publier**. Banc s'ouvre sur votre poste.
4. _Lisez la liste_, puis cliquez sur **Signer et publier**. Rien ne s'installe sans cette signature.

![La liste à relire avant de signer](images/signer.png)

- Un logiciel **Obligatoire sur chaque poste** bloque l'ouverture des projets tant qu'il manque.
- Banc installe quand Resolve est fermé. Il ne remplace pas ce que quelqu'un a installé à la main : dites comment le reconnaître sous **Déjà installé sans Banc ?**
- Retirer un logiciel de la liste supprime les fichiers copiés par Banc. Un logiciel posé par son propre installateur reste.
- Banc a besoin de Python 3 sur chaque poste pour parler à Resolve. Ajoutez-le aux logiciels s'il manque.

Pour imposer une version de Resolve, ouvrez **DaVinci Resolve** dans la liste et remplissez **Version demandée**. Banc ne fournit pas Resolve : téléchargez chaque installateur chez Blackmagic Design, puis déposez-le ici. Les postes le reçoivent d'avance, et chacun lance l'installation. Essayez d'abord sur un poste sans importance.

## Changer la version de Resolve

Une nouvelle version peut transformer la bibliothèque pour de bon. Toute l'équipe change donc le même jour, et jamais sans sauvegarde confirmée par le NAS.

1. Essayez la nouvelle version sur un poste à part, avec une copie d'un projet.
2. Dans **Logiciels**, cliquez sur **Prévoir un changement de version de Resolve** et donnez la version, la date et les installateurs. Ne touchez pas à la version actuelle. Publiez et signez.
3. Le jour venu, gardez le NAS allumé et la page ouverte. Banc demande à chacun de quitter Resolve, mais ne ferme rien : appelez les retardataires.
4. Une personne met la bibliothèque à jour, les autres attendent. Suivez ensuite les étapes affichées sous **À faire maintenant**.

Pour revenir en arrière, suivez [ces étapes](../../packaging/server/README.md#going-back). Le travail fait depuis le changement est perdu.

## Savoir si on peut perdre quelque chose

L'**Accueil** commence par la réponse : ce qui n'existe qu'à un seul endroit, ou **Tout est à l'abri**. Quand Banc ne peut pas le savoir, il le dit.

![L'accueil de l'administration web](images/vue-d-ensemble.png)

- Pour mettre un fichier à l'abri, laissez allumés le NAS et le poste qui l'a. Un rush demande deux machines.
- Un rush supprimé des postes pour faire de la place reste **Seulement au NAS, par choix**. Ce n'est pas une alerte, et l'Accueil dit alors **Tout est à sa place**. _Si le NAS tombe en panne, ce rush est perdu_ : un second NAS protège mieux. L'alerte revient si le NAS ne répond plus ou si sa copie s'abîme.
- _Banc ne connaît pas ce qui n'est pas publié_, ni les projets des bibliothèques locales de Resolve.
- Le NAS garde tout, sans limite : surveillez sa place. Il n'est pas lui-même sauvegardé par Banc.

## Voir ce que le NAS contient

La page **NAS** montre la place qui reste, ce qui la prend, et les dossiers de chaque projet.

- **Chercher dans tout le NAS** trouve un fichier par son nom ou son dossier. Un clic sur un fichier dit qui l'a envoyé, quelles machines l'ont, et quand le NAS l'a relu.
- S'il manque quelque chose, la page le dit en premier. **En route** : il arrive. **Attend un poste** : rallumez une machine qui l'a. **Introuvable** : aucune machine de l'équipe ne l'a.
- Si le NAS est éteint, la page montre ce qu'il avait la dernière fois qu'il a été vu.

On ne peut rien supprimer ni déplacer depuis cette page.

## Les sauvegardes du serveur

Chaque nuit, le NAS reçoit une sauvegarde chiffrée du serveur et de la bibliothèque. Il n'y a rien à régler, mais il faut une clé d'administration et un NAS. Dans **Réglages**, regardez **Sauvegardes** de temps en temps, et cliquez sur **Sauvegarder maintenant** avant une opération délicate.

Elle ne contient pas les fichiers des projets, qui sont au NAS, ni ceux des logiciels. Gardez donc vos installateurs. Notez aussi les réglages de votre hébergement.

### Le serveur est perdu

Suivez [Restaurer un serveur perdu](../../packaging/server/README.md#restoring-a-lost-server). Il faut le NAS, le code de secours et le même nom de domaine. Juste après :

- _Révoquez de nouveau les machines révoquées depuis la sauvegarde_ : elles sont redevenues actives.
- Invitez de nouveau celles qui sont arrivées depuis.
- Déposez de nouveau les fichiers des logiciels.

## Montrer un export

Un lien montre un export à quelqu'un qui n'a pas Banc, dans son navigateur. L'export doit être au NAS, et le NAS allumé pendant qu'on le regarde.

1. Dans **Projets**, ouvrez le projet, puis **Exports**, et cliquez sur **Partager** à côté du fichier.
2. Choisissez un titre, une durée et, si besoin, **Demander un mot de passe**. Cliquez sur **Créer le lien**.
3. Cliquez sur **Copier le lien** et envoyez-le. _L'adresse n'est montrée qu'une fois._

- Il faut un fichier H.264. Le HEVC ne se lit pas partout. Le ProRes et le DNxHR sont refusés : faites un export H.264.
- Une nouvelle version peut aller dans le même lien : l'adresse ne change pas.
- La personne tape son nom, commente une image et peut dessiner dessus. Dans **Liens**, **Regarder** ouvre la même page pour vous : répondez, ou cliquez sur **Marquer comme fait**. Les monteurs peuvent [poser ces commentaires dans leur timeline](monteur.md#voir-les-commentaires-dun-export-dans-la-timeline).
- Dans **Liens**, on voit aussi quand chacun a été regardé et ce qui est nouveau. **Couper** ferme la page tout de suite, et **Nouvelle adresse** remplace une adresse perdue.
- Toute personne qui a l'adresse peut regarder.
- La vidéo va directement du NAS au navigateur quand les deux réseaux le permettent. Sinon elle passe par le serveur : pensez au volume de votre hébergement. La liste dit par où chaque lien a été regardé. Vous n'avez rien à régler ni aucun port à ouvrir.
- En direct, la personne qui regarde peut connaître l'adresse Internet du lieu où se trouve le NAS. Pour l'éviter, décochez **Envoyer les vidéos directement depuis le NAS** dans **Liens** : tout passe alors par le serveur.

## Archiver ou supprimer un projet

Archiver met un projet terminé de côté. Rien n'est supprimé : sous **Projets archivés**, **Rouvrir** le ramène.

1. Fermez le projet dans Resolve sur tous les postes.
2. Dans **Projets**, ouvrez le projet et cliquez sur **Archiver…** Banc dit ce qui manque encore au NAS.
3. Cliquez sur **Archiver le projet**. Banc dit avant ce que feront les postes.

_Par défaut_, chaque poste garde les fichiers et propose de **Libérer cette place**. _Pour que tous le fassent seuls_, ouvrez **Logiciels**, puis **Projets archivés sur les postes** sous **Plus d'options**, cochez **Libérer les postes tout seul quand un projet est archivé**, enregistrez et publiez. Un poste supprime alors ses fichiers une fois le projet fermé dans Resolve, et un poste éteint le fait à son retour. Avant chaque suppression, le NAS prouve qu'il a le fichier. _Il devient souvent la seule copie_ : un second NAS protège mieux. Un projet rouvert ne revient sur un poste que si quelqu'un l'y demande.

> [!CAUTION]
> Supprimer le contenu est définitif. Il n'y a ni corbeille, ni délai.

Le projet doit être archivé. Ouvrez-le depuis **Projets archivés** et cliquez sur **Supprimer le contenu…** : la fenêtre de Banc s'ouvre sur le poste qui a la clé, et vous demande de taper le nom du dossier. Les fichiers, leurs anciennes versions et celles du projet disparaissent du NAS et du serveur. Les copies des postes et le projet dans Resolve restent, à supprimer à la main. Le nom reste pris.

## Une machine est perdue, ou quelqu'un part

### Quelqu'un part

1. Avant, demandez-lui de cliquer sur **Vérifier avant d'éteindre**, dans **Ce poste**, NAS allumé, et d'attendre que ses rushes soient au NAS.
2. Dans **Équipe**, ouvrez sa machine et vérifiez, sous **Seulement ici**, qu'il n'y a **Rien qui ne soit que là**.
3. Cliquez sur **Révoquer cette machine**, pour chacune de ses machines. Annulez ses invitations en attente.

La machine perd aussitôt l'accès au serveur et à la bibliothèque. _Ses fichiers restent sur son disque_ : Banc ne les efface pas à distance. Pour la donner à quelqu'un d'autre, envoyez une nouvelle invitation : la fenêtre la demande.

### Une machine est perdue ou volée

Révoquez-la tout de suite. Regardez ensuite **Fichiers à mettre à l'abri** : ce qui n'était que sur elle, ou pas encore publié, est perdu.

Si c'était le poste qui détient la clé : sur un autre poste, choisissez **Restaurer avec le code de secours**.

### Quelqu'un d'autre a pu copier la clé ou le code

Par exemple l'administrateur qui part. Révoquer son poste ne suffit pas : la clé seule permet de signer. Il faut la remplacer, et c'est lourd.

1. Sur un poste qui n'a pas l'ancienne clé, créez-en une et enregistrez-la en cochant **Remplacer la clé déjà enregistrée. Les invitations en attente ne marcheront plus.**
2. Révoquez puis invitez de nouveau chaque poste : ils refusent tout logiciel signé par la nouvelle clé.
3. _Ne révoquez pas le NAS_ : en rejoignant l'équipe, il repartirait d'un stock vide. Il continue de recevoir les fichiers et les sauvegardes, mais refusera de supprimer un projet archivé.
4. Gardez l'ancien code de secours : il ouvre les anciennes sauvegardes.

Changez aussi le mot de passe de l'administration web : dans **Réglages**, puis **Connexion**, cliquez sur **Changer le mot de passe**. Les autres sessions ouvertes sont fermées. Si la **Double authentification** est sur le téléphone de cette personne, un code de secours permet de la désactiver, puis de l'activer sur le vôtre. Le nom du compte, lui, reste.

### Le NAS est perdu

S'il est seulement éteint ou déconnecté, rallumez-le et ne le révoquez pas : un NAS révoqué repart de zéro, même s'il rejoint de nouveau l'équipe.

S'il est vraiment perdu, révoquez-le, puis installez-en un nouveau. Laissez les postes allumés : il reprend ce qu'ils ont encore. Ce qui n'était que sur lui est perdu : anciennes versions des fichiers, fichiers libérés partout ailleurs, projets archivés. Les sauvegardes du serveur aussi : une fois le nouveau NAS en ligne, cliquez sur **Sauvegarder maintenant**.

## Mettre à jour

- _Les postes_ : chaque personne clique sur **Installer la mise à jour**. La page de chaque machine, dans **Équipe**, montre sa version. Un poste trop ancien ne voit pas les nouveaux projets : l'accueil le nomme.
- _Le serveur._ Mettez à jour le [serveur](../../packaging/server/README.md#updating) avant les NAS et les postes. Sa version est en bas du menu, avec sa date dans **Réglages**.
- _Les NAS._ Dans **Équipe**, sous **NAS et machines de rendu**, cliquez sur **Mettre à jour** ou **Tout mettre à jour**. Un NAS hors ligne reçoit la demande à sa reconnexion. Banc attend la fin des transferts et des sauvegardes, puis redémarre. Si la nouvelle version ne se reconnecte pas dans les deux minutes, la précédente reprend la main. Pour un ancien NAS, [actualisez son image Docker](../../packaging/depot/README.md#updating) une première fois en gardant son volume.

## En cas de problème

- L'**Accueil** liste ce qui demande votre attention, sous **À faire**.
- Dans **Réglages**, le **Journal** garde les événements des 14 derniers jours. **Tout télécharger en JSON** prépare un fichier sans noms ni chemins, à joindre à une demande d'aide.
- _Le projet a été supprimé dans Resolve_ : ouvrez-le dans **Projets** et cliquez sur **Supprimé dans Resolve ?** L'ouverture suivante en crée un autre, vide. S'il a déjà été archivé, il repart de sa dernière version.
- _Tout est lent chez quelqu'un_ : dans la page de sa machine, **Liaison** dit si elle parle au serveur directement ou par le relais, plus lent. Vous n'avez aucun port à ouvrir. Si tout le monde passe par le relais, une [commande sur le serveur](../../packaging/server/README.md#direct-links) dit pourquoi.
- _Mot de passe de l'administration web oublié_ : une [commande sur le serveur](../../packaging/server/README.md#forgotten-admin-password) en donne un nouveau, ou vous laisse le choisir.
- _Un disque est presque plein_ : libérez de l'espace dans Banc, sur ce poste.
- Dans **Réglages**, **Notifications** peut aussi écrire dans Discord, Slack ou ntfy. Les noms ne partent que si vous cochez **Envoyer aussi les noms**.
