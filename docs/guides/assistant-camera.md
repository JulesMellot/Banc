# Banc sur un tournage

Pour l'assistant caméra. Un texte en gras est un bouton ou un message de l'écran.

Banc copie vos cartes sur ce poste, vérifie chaque fichier, puis l'envoie au NAS de l'équipe. Pour chaque carte, il répond à une question : peut-on la formater ? Il n'a pas encore servi en conditions réelles : au début, gardez aussi vos habitudes, et signalez ce qui vous étonne.

[Avant le tournage](#avant-le-tournage) · [Copier une carte](#copier-une-carte) · [Formater](#quand-formater) · [Suivre l'envoi](#suivre-lenvoi) · [Faire de la place](#faire-de-la-place) · [Revoir un plan](#revoir-un-plan-et-laisser-une-note) · [Rapport du jour](#donner-le-rapport-du-jour) · [En cas de souci](#en-cas-de-souci)

## Avant le tournage

1. Demandez à l'administrateur une invitation avec le rôle **Assistant caméra**. Installez Banc avec elle, comme dans [le guide du montage](monteur.md#installer-et-rejoindre-léquipe). DaVinci Resolve n'est pas nécessaire.
2. Banc s'ouvre sur **Aujourd'hui**, avec le projet du tournage et le jour. S'il y a plusieurs projets, choisissez le bon sous le titre. S'il n'existe pas encore : **Nouveau projet**.
3. En extérieur, cliquez sur **Plein soleil**, en bas à gauche.

Si l'ordinateur demande si Banc peut lire un disque amovible, acceptez : c'est votre carte.

## Copier une carte

Branchez-la, puis cliquez sur **Copier une carte**. C'est tout. Banc trouve la carte, le jour et la caméra.

- _Plusieurs cartes branchées_ : Banc les copie l'une après l'autre. Celle qui attend affiche **Ne formatez pas, elle attend son tour**. Laissez la fenêtre ouverte tant qu'une carte attend.
- _Deux caméras du même modèle_ : Banc demande quelle caméra a filmé. Corrigez la lettre si besoin, puis **Copier et vérifier**.
- _Banc ne trouve pas la carte_ : il vous laisse montrer son dossier.
- _La carte est déjà copiée_ : il le dit et ne refait rien. Pour en prendre une autre, **Choisir un dossier**.

Pendant une copie, laissez la carte branchée. Vous pouvez débrancher dès que Banc écrit **Copie vérifiée ici, vous pouvez la débrancher.** Ce n'est pas encore le moment de formater.

## Quand formater

> [!WARNING]
> Formatez seulement quand la carte est verte et que Banc écrit **Vous pouvez la formater**. Toute autre phrase commence par « Ne formatez pas ».

À ce moment-là, il existe deux copies vérifiées : une sur ce poste, une au NAS. Banc vient de le vérifier. Il envoie une notification et joue un son court. Pour le couper : **Ce poste**, puis **Couper le son**.

| Banc écrit | Que faire |
|---|---|
| **Ne formatez pas, copie à 40 %** | Laissez la carte branchée |
| **Ne formatez pas, le NAS n'a pas encore tout** | Mettez la carte de côté, l'envoi continue seul |
| **Ne formatez pas, les rushes ne sont pas envoyés** | Cliquez sur **Envoyer les rushes** quand la connexion est bonne |
| **Ne formatez pas, copie interrompue** | Rebranchez la carte, puis **Reprendre la copie** |
| **Ne formatez pas, copie arrêtée** | Lisez la raison juste en dessous, puis **Reprendre la copie** |
| **Ne formatez pas, des copies ont changé** | Gardez la carte et prévenez l'administrateur |
| **Ne formatez pas, le NAS a la seule copie** | Les fichiers ne sont plus sur ce poste. Gardez la carte si elle n'est pas encore formatée |

## Suivre l'envoi

En haut de la page, Banc dit à quelle vitesse les fichiers partent vers le NAS et le temps qu'il reste. Sous chaque carte, **Ici** montre la copie de ce poste, et **NAS** celle du NAS.

Sous **La journée**, chaque bloc est une carte. **Plein : au NAS.** **Contour : pas encore.** Cliquez sur un bloc pour revoir sa carte, puis sur **Détails** pour savoir où elle est rangée.

- _Connexion lente_ : les proxys de la caméra partent toujours en premier. Pour les prochaines cartes, vous pouvez cocher **N'envoyer que les proxys pour l'instant**. Les rushes attendent alors votre clic.
- _Pas de connexion_ : continuez à copier. L'envoi reprend tout seul.
- _Fenêtre fermée_ : la copie en cours et l'envoi continuent. L'ordinateur, lui, doit rester allumé.

## Faire de la place

Banc dit combien de cartes tiennent encore sur ce poste. Quand il n'en reste presque plus, il propose **Libérer de la place**. Le même bouton est toujours dans **Ce poste**.

1. Formatez d'abord les cartes nommées. Après, le NAS aura la seule copie, et Banc ne dira plus que vous pouvez les formater.
2. Cliquez sur **Supprimer de ce poste**.

Avant chaque suppression, le NAS prouve qu'il a le fichier. Banc ne propose jamais une carte qui n'est pas à l'abri. Ne faites pas ce ménage à la main.

## Revoir un plan et laisser une note

Ouvrez **Plans** : tous les plans du tournage y sont, par jour, le dernier en haut. Cliquez sur **Jour 2** pour y aller. Pour les plans d'une seule carte, cliquez sur **Voir ses plans** sous cette carte, dans **Aujourd'hui**.

Le champ du haut cherche dans tous les jours : un nom, une caméra, un timecode, un réglage ou les mots d'une note. **Bonnes prises** ne montre qu'elles.

Cliquez sur un plan pour le regarder, puis passez au suivant avec les flèches du clavier. **Pas d'image ici** veut dire que cette fenêtre ne sait pas lire le fichier, souvent un rush sans proxy : **Montrer le fichier** ouvre son dossier.

Cliquez sur **Bonne prise** si c'est la bonne, et écrivez deux mots dans **Note pour le montage**. Rien à enregistrer : Banc le fait tout seul. Le montage retrouve les deux sur le plan, dans Resolve. Sans connexion, la note part dès que possible.

## Donner le rapport du jour

Ouvrez **Rapport**. Il est déjà rempli : les cartes, les plans, leur durée, leur taille, où sont les copies, et vos bonnes prises et notes. Cliquez sur **Imprimer ou PDF**, ou sur **Tableau CSV** pour l'ouvrir dans un tableur. Pour un autre jour, cliquez dessus en haut.

- _« Au moins » devant une durée_ : des caméras n'écrivent pas la durée de leurs plans, ou des plans arrivent encore.
- _Une carte copiée sur un autre poste_ y est aussi. Banc n'y dit pas où sont ses copies : regardez sur ce poste-là.

## En cas de souci

- _Mauvais jour ou mauvaise caméra_ : **Détails**, puis **Changer le jour ou la caméra**. C'est possible tant que l'équipe n'a rien reçu de cette carte.
- _Un fichier n'a pas été copié_ : Banc le nomme sous la carte. Vérifiez que vous n'en avez pas besoin avant de formater.
- _Banc n'arrive pas à relire les cartes_ : ne formatez rien. Fermez la fenêtre, rouvrez-la, et prévenez l'administrateur si cela dure.
- _Avant d'éteindre_ : **Ce poste**, puis **Vérifier avant d'éteindre**.
