# Phase 2 hand test

CI proves the rules with a real server and a real agent on Linux, macOS and Windows, in temporary folders. This checklist covers what only a real workstation can show. Record the results here, with the date and the versions.

In the web admin, section "Paquets de l'équipe": upload the files, then click "Enregistrer et publier". The Banc application of the workstation that holds the admin key opens on what is about to be published, and "Signer et publier" sends it.

## Updates

- [ ] After installing a new version by hand, the machines list of the web admin shows that version within two minutes.
- [ ] The window shows the version and "Banc est à jour". "Rechercher une mise à jour" answers.
- [ ] A new release installs by itself, with Resolve closed, within the hour.
- [ ] With Resolve open, the window says the version waits for Resolve to close.

## On a Mac, a Windows PC and a Linux workstation

- [ ] An `.ofx.bundle` plugin, zipped, appears in Resolve's OpenFX panel.
- [ ] A font appears in Resolve's title tools. On Windows, note whether a new session is needed.
- [ ] A LUT appears in Resolve's LUT list.
- [ ] A Fusion template appears in Resolve's Effects library, from the all-users folder.
- [ ] With Resolve open, the package stays "En attente", and installs within 5 minutes after Resolve closes.
- [ ] A package dropped from the manifest disappears from the workstation.
- [ ] A plugin already installed by hand is reported as a failure and stays untouched.
- [ ] The same plugin, once its package says how to recognize it ("Déjà installé ?" in the web admin), becomes "Déjà installé", and projects open.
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
