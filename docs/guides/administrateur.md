# Administrer Banc

Pour la personne qui installe Banc et s'occupe de l'équipe. Un texte en gras est un bouton ou un message de l'écran. Donnez aux autres le [guide du monteur](monteur.md).

Banc n'a pas encore servi avec DaVinci Resolve en conditions réelles. Commencez par des projets sans importance, et gardez vos sauvegardes habituelles.

[Mettre en place](#mettre-en-place) · [Inviter](#inviter-quelquun) · [Paquets](#installer-des-plugins-et-des-polices) · [Version de Resolve](#changer-la-version-de-resolve) · [Ne rien perdre](#savoir-si-on-peut-perdre-quelque-chose) · [Sauvegardes](#les-sauvegardes-du-serveur) · [Archiver, supprimer](#archiver-ou-supprimer-un-projet) · [Départs et pertes](#une-machine-est-perdue-ou-quelquun-part) · [Mises à jour](#mettre-à-jour) · [Problèmes](#en-cas-de-problème)

## Mettre en place

Dans cet ordre. Il vous faut un serveur, un nom de domaine et un NAS qui fait tourner Docker.

1. _Le serveur._ Suivez [son guide d'installation](../../packaging/server/README.md). Activez aussi [la bibliothèque partagée](../../packaging/server/README.md#the-shared-resolve-library) : sans elle, personne ne peut ouvrir un projet depuis Banc.
2. _Votre compte._ Ouvrez l'adresse du serveur en `https://`, saisissez le code d'installation, votre nom et un mot de passe. C'est le seul compte de l'administration web. Dans **Sécurité**, vous pouvez activer la **Double authentification**.
3. _La clé d'administration._ Installez Banc sur votre poste ([les avertissements à passer](monteur.md#installer-et-rejoindre-léquipe)). Dans **Ce poste** (ou en bas de la fenêtre, avant de rejoindre l'équipe), cliquez sur **Clé d'administration**, puis **Créer la clé**. Recopiez le code de secours. Enregistrez ensuite la clé sur le serveur, avec votre compte web.
4. _Votre poste._ Invitez-vous, avec le rôle **Administrateur**, et rejoignez l'équipe.
5. _Le dépôt._ Créez une invitation de type **NAS**, puis suivez [le guide du dépôt](../../packaging/depot/README.md). Prévoyez de la place pour tous les fichiers de l'équipe.
6. _Les modèles._ Dans **Projets**, préparez la résolution, la cadence et les couleurs des nouveaux projets.

> [!CAUTION]
> Gardez le code de secours hors de ce poste, du serveur et du NAS, sur papier ou dans un gestionnaire de mots de passe. Lui seul ouvre les sauvegardes du serveur et remplace une clé perdue. Personne ne peut le retrouver pour vous. Quiconque le possède peut installer des logiciels sur les postes.

## Inviter quelqu'un

Dans **Invitations**, donnez le nom, le rôle et le type de machine, puis cliquez sur **Créer l'invitation**. Copiez le lien tout de suite : il ne s'affiche qu'une fois. Il sert à une seule machine, pendant 7 jours.

- **Monteur** et **Étalonneur** ont presque les mêmes droits. L'étalonneur ne peut pas retirer un fichier d'un projet.
- **Administrateur** permet en plus d'annuler les rendus des autres. Ce rôle ne donne ni accès à l'administration web, ni la clé.
- Une **Machine de rendu** passe avant les autres postes pour les rendus. Il faut aussi y cocher **Faire aussi les rendus des autres quand personne n'utilise ce poste**, dans **Rendus**, fermer Resolve et laisser une session ouverte.
- Toute l'équipe voit tous les projets.

## Installer des plugins et des polices

1. Dans **Paquets**, déposez les fichiers. Chacun devient un paquet à compléter : version, système, obligatoire ou non.
2. Cliquez sur **Enregistrer et publier**. Banc s'ouvre sur votre poste.
3. _Lisez la liste_, puis cliquez sur **Signer et publier**. Rien ne s'installe sans cette signature.

![La liste à relire avant de signer](images/signer.png)

- Un paquet **Obligatoire sur chaque poste** bloque l'ouverture des projets tant qu'il manque.
- Banc installe quand Resolve est fermé. Il ne remplace pas ce que quelqu'un a installé à la main : dites comment le reconnaître sous **Déjà installé ?**
- Retirer un paquet de la liste supprime les fichiers copiés par Banc. Un logiciel posé par son propre installateur reste.
- Banc a besoin de Python 3 sur chaque poste pour parler à Resolve. Ajoutez-le aux paquets s'il manque.

Pour imposer une version de Resolve, remplissez **Version de Resolve exigée**. Banc ne fournit pas Resolve : téléchargez chaque installateur chez Blackmagic Design, puis déposez-le ici. Les postes le reçoivent d'avance, et chacun lance l'installation. Essayez d'abord sur un poste sans importance.

## Changer la version de Resolve

Une nouvelle version peut transformer la bibliothèque pour de bon. Toute l'équipe change donc le même jour, et jamais sans sauvegarde confirmée par le dépôt.

1. Essayez la nouvelle version sur un poste à part, avec une copie d'un projet.
2. Dans **Paquets**, sous **Prochaine version de Resolve**, donnez la version, la date et les installateurs. Ne touchez pas à la version actuelle. Publiez et signez.
3. Le jour venu, gardez le NAS allumé et la page ouverte. Banc demande à chacun de quitter Resolve, mais ne ferme rien : appelez les retardataires.
4. Une personne met la bibliothèque à jour, les autres attendent. Suivez ensuite les étapes affichées sous **À faire maintenant**.

Pour revenir en arrière, suivez [ces étapes](../../packaging/server/README.md#going-back). Le travail fait depuis le changement est perdu.

## Savoir si on peut perdre quelque chose

La première page répond chaque jour à **Peut-on perdre quelque chose aujourd'hui ?**

![La première page de l'administration web](images/vue-d-ensemble.png)

- Pour mettre un fichier à l'abri, laissez allumés le dépôt et le poste qui l'a. Un rush demande deux machines.
- _Banc ne connaît pas ce qui n'est pas publié_, ni les projets des bibliothèques locales de Resolve.
- Le dépôt garde tout, sans limite : surveillez sa place. Il n'est pas lui-même sauvegardé par Banc.

## Les sauvegardes du serveur

Chaque nuit, le dépôt reçoit une sauvegarde chiffrée du serveur et de la bibliothèque. Il n'y a rien à régler, mais il faut une clé d'administration et un dépôt. Regardez la page **Sauvegardes** de temps en temps, et cliquez sur **Sauvegarder maintenant** avant une opération délicate.

Elle ne contient pas les fichiers des projets, qui sont au dépôt, ni ceux des paquets. Gardez donc vos installateurs. Notez aussi les réglages de votre hébergement.

### Le serveur est perdu

Suivez [Restaurer un serveur perdu](../../packaging/server/README.md#restoring-a-lost-server). Il faut le NAS, le code de secours et le même nom de domaine. Juste après :

- _Révoquez de nouveau les machines révoquées depuis la sauvegarde_ : elles sont redevenues actives.
- Invitez de nouveau celles qui sont arrivées depuis.
- Déposez de nouveau les fichiers des paquets.

## Archiver ou supprimer un projet

Archiver met un projet terminé de côté. Rien n'est supprimé, et **Rouvrir** le ramène.

1. Fermez le projet dans Resolve sur tous les postes.
2. Dans **Projets**, cliquez sur **Archiver…** Banc dit ce qui manque encore au dépôt.
3. Cliquez sur **Archiver le projet**. Chaque poste peut alors **Libérer de la place sur ce poste**.

> [!CAUTION]
> Supprimer le contenu est définitif. Il n'y a ni corbeille, ni délai.

Le projet doit être archivé. Cliquez sur **Supprimer le contenu d'un projet archivé…** : la fenêtre de Banc s'ouvre sur le poste qui a la clé, et vous demande de taper le nom du dossier. Les fichiers, les révisions et les versions disparaissent du dépôt et du serveur. Les copies des postes et le projet dans Resolve restent, à supprimer à la main. Le nom reste pris.

## Une machine est perdue, ou quelqu'un part

### Quelqu'un part

1. Avant, demandez-lui de cliquer sur **Vérifier avant d'éteindre**, dans **Ce poste**, dépôt allumé, et d'attendre que ses rushes soient au dépôt.
2. Dans la vue d'ensemble, vérifiez que son poste n'a pas de **Fichiers qui ne sont que là…**
3. Dans **Postes**, cliquez sur **Révoquer** pour chacune de ses machines. Annulez ses invitations en attente.

La machine perd aussitôt l'accès au serveur et à la bibliothèque. _Ses fichiers restent sur son disque_ : Banc ne les efface pas à distance. Pour la donner à quelqu'un d'autre, envoyez une nouvelle invitation : la fenêtre la demande.

### Une machine est perdue ou volée

Révoquez-la tout de suite. Regardez ensuite **Fichiers à mettre à l'abri** : ce qui n'était que sur elle, ou pas encore publié, est perdu.

Si c'était le poste qui détient la clé : sur un autre poste, choisissez **Restaurer avec le code de secours**.

### Quelqu'un d'autre a pu copier la clé ou le code

Par exemple l'administrateur qui part. Révoquer son poste ne suffit pas : la clé seule permet de signer. Il faut la remplacer, et c'est lourd.

1. Sur un poste qui n'a pas l'ancienne clé, créez-en une et enregistrez-la en cochant **Remplacer la clé déjà enregistrée. Les invitations en attente ne marcheront plus.**
2. Révoquez puis invitez de nouveau chaque poste : ils refusent tout paquet signé par la nouvelle clé.
3. _Ne révoquez pas le dépôt_ : en rejoignant l'équipe, il repartirait d'un stock vide. Il continue de recevoir les fichiers et les sauvegardes, mais refusera de supprimer un projet archivé.
4. Gardez l'ancien code de secours : il ouvre les anciennes sauvegardes.

Changez aussi le mot de passe de l'administration web, avec la commande [Forgotten admin password](../../packaging/server/README.md#forgotten-admin-password). Le nom du compte, lui, reste.

### Le NAS est perdu

S'il est seulement éteint ou déconnecté, rallumez-le et ne le révoquez pas : un NAS révoqué repart de zéro, même s'il rejoint de nouveau l'équipe.

S'il est vraiment perdu, révoquez-le, puis installez un nouveau dépôt. Laissez les postes allumés : il reprend ce qu'ils ont encore. Ce qui n'était que sur lui est perdu : anciennes révisions, fichiers libérés partout ailleurs, projets archivés. Les sauvegardes du serveur aussi : une fois le nouveau dépôt en ligne, cliquez sur **Sauvegarder maintenant**.

## Mettre à jour

- _Les postes_ : chaque personne clique sur **Installer la mise à jour**. **Postes** montre la version de chacun.
- _Le serveur et le dépôt_ ne se mettent pas à jour seuls : [serveur](../../packaging/server/README.md#updating), [dépôt](../../packaging/depot/README.md#updating). Mettez-les à jour ensemble, avant les postes.

## En cas de problème

- La vue d'ensemble liste ce qui demande votre attention, sous **À traiter**.
- **Diagnostics** garde les événements des 14 derniers jours. **Tout télécharger en JSON** prépare un fichier sans noms ni chemins, à joindre à une demande d'aide.
- _Le projet a été supprimé dans Resolve_ : cliquez sur **Supprimé dans Resolve ?** L'ouverture suivante en crée un autre, vide. S'il a déjà été archivé, il repart de sa dernière version.
- _Un disque est presque plein_ : libérez de l'espace dans Banc, sur ce poste.
- **Notifications** peut aussi écrire dans Discord, Slack ou ntfy. Les noms ne partent que si vous cochez **Envoyer aussi les noms**.
