# Phase 2 hand test

CI proves the rules with a real server and a real agent on Linux, macOS and Windows, in temporary folders. This checklist covers what only a real workstation can show. Record the results here, with the date and the versions.

In the web admin, page "Logiciels": drop the files, answer what Banc asks, then click "Publier". The Banc application of the workstation that holds the admin key opens on what is about to be published, and "Signer et publier" sends it.

## Updates

- [ ] After installing a new version by hand, the machines list of the web admin shows that version within two minutes.
- [ ] The window shows the version and "Banc est à jour". "Rechercher une mise à jour" answers.
- [ ] Within the hour after a release, the window and the tray icon announce it. Nothing installs before a click on "Installer la mise à jour". With Resolve closed, it then takes about a minute.
- [ ] With Resolve open, the window says the version waits for Resolve to close.

## On a Mac, a Windows PC and a Linux workstation

- [ ] An `.ofx.bundle` plugin, zipped, appears in Resolve's OpenFX panel.
- [ ] A font appears in Resolve's title tools. On Windows, note whether a new session is needed.
- [ ] A LUT appears in Resolve's LUT list.
- [ ] A Fusion template appears in Resolve's Effects library, from the all-users folder.
- [ ] With Resolve open, the package stays "En attente", and installs within 5 minutes after Resolve closes.
- [ ] A package dropped from the manifest disappears from the workstation.
- [ ] A plugin already installed by hand is reported as a failure and stays untouched.
- [ ] The same plugin, once its package says how to recognize it ("Déjà installé sans Banc ?" on its page in the web admin), becomes "Déjà installé", and projects open.
- [ ] Another version installed by hand is shown as "Une autre version est installée", never as installed.
- [ ] Removed by hand, the plugin is noticed within 5 minutes.
- [ ] Note for each plugin which rule recognizes it, and the version it gives (`Info.plist` on macOS, registry on Windows).

## Security

- [ ] In the server database, change the payload of the latest manifest: the workstations show the refusal and install nothing.
- [ ] In `data_dir/packages`, replace a file with another of the same size: the workstations report the failure and install nothing.

## The team's plugins

For each plugin the team really uses, record here the installer type, the silent arguments, and whether it installs from the system service without a session.

## Resolve version

- [ ] A manifest requiring another Resolve version shows the block in the window and in the machines grid.

## Installer of Resolve

On a machine that does not matter, on each system, with a copy of the Resolve preferences and a backup of the local databases. Note the exact version of the installer and the arguments used.

- [ ] In the web admin, send the `.zip` of Blackmagic through the real domain. Cut the network for a minute in the middle: it carries on. Look at the free space of the VPS before and after.
- [ ] In the window, before signing: the file, its hash, its kind and its arguments are shown for each system.
- [ ] The workstation downloads it with Resolve open, and a small package published meanwhile installs without waiting.
- [ ] Restart the computer during the download: it carries on.
- [ ] Click **Installer cette version** with Resolve open: nothing starts until Resolve is closed.
- [ ] The installation shows no window, and projects open afterwards. Note how long it takes.
- [ ] The Studio license is still active, and the person's preferences, shortcuts and databases are still there.
- [ ] The same on a machine without Resolve. Note what Resolve asks at its first start.
- [ ] Sign a wrong argument: the window shows the failure and does not start again. Open the installer by hand from there, finish it, and the block goes away within 5 minutes.
- [ ] Cut the power during an installation, on a virtual machine: after the restart, nothing starts alone.
- [ ] Ask for an older version without ticking the box: refused with the reason. With the box: note whether the installer accepts to go back.
- [ ] `resolve/` is gone from the state folder afterwards.
