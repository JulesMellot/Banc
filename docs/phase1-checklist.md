# Phase 1 hand test

The phase 1 acceptance criteria (section 13 of `docs/PLAN.md`) need real machines: a click on a link, the OS's administrator prompt, a window, a tray icon, Resolve installed. CI covers the rest. This is the procedure, with what to write down.

What you need: the VPS with a domain name, a Mac, a Windows PC and a Linux workstation, each with Resolve Studio. The installers are attached to each [release](https://github.com/JulesMellot/Banc/releases/latest).

## 1. Server on the VPS

Follow `packaging/server/README.md`: Coolify, or a plain VPS with Docker. Then check that `https://<domain>/api/v1/info` answers with `"setup_required": true`.

## 2. First admin and admin key (on the Mac)

1. Open `https://<domain>`, enter the code from `/var/lib/banc/setup-token` in the server container, choose a name and a password.
2. On the Mac: take the `.dmg` of the last [release](https://github.com/JulesMellot/Banc/releases/latest) (`aarch64` for Apple silicon, `x64` for Intel) and put `Banc.app` in `/Applications`. It is not signed (lot 7.2), so macOS refuses it the first time: Réglages Système > Confidentialité et sécurité > "Ouvrir quand même", as an editor would. Note exactly what macOS shows. Only if that fails, remove the quarantine with `xattr -dr com.apple.quarantine /Applications/Banc.app`, and write it down.
3. Open Banc, "Clé d'administration", "Créer la clé". Write the code down, type the last group back.
4. "Enregistrer": server address, admin name and password.
5. In the web admin, the admin key section shows the same fingerprint as the window.

## 3. One machine of each OS enrolls with a link

For each OS, after installing the bundle (`.app` or `.dmg` on macOS, the NSIS installer on Windows, the `.deb` or the `.rpm` on Linux):

1. In the web admin, create an invitation (role of your choice). Copy the link.
2. On the machine, before installing Banc, click the link (send it to yourself by mail or chat). Expected: a page that recognizes the computer. Download from it: it says that the invitation is copied. Follow its steps, and note where its words differ from what the system shows.
3. Open Banc (on Windows the installer does it). Expected: the opening, smooth and without a jump, then "Commencer" and "Utiliser l'invitation copiée". Expected: the server and the fingerprint of step 2 in section 2. Note whether the system asks to allow the paste.
4. "Installer et rejoindre l'équipe". Expected: the OS's own administrator prompt, once, then the name of the workstation on the whole window, the trial card, and "Ce poste" with "Il reste à faire". On Linux the package has already installed the service: no password. Paste somewhere: the clipboard is empty.
5. In the web admin: the machine is "En ligne", with its OS and Resolve version.

No terminal at any step. Note any step that asks for one.

Also try: "J'ai installé Banc" on the page instead of the copied invitation, in each browser of the team; refusing the password, then "Réessayer"; closing Banc before joining, then opening it again (expected: the invitation is still there); the link on a phone; a used link on a machine without a team (expected: invitation already used); and the key pasted by hand with the server address instead of the link.

## 4. The admin sees the machines and their Resolve version

For each machine, compare the version shown in the web admin with Resolve's "About" box. The build number is not shown, and the edition only appears when the installed files name Studio, which they do not on macOS or Windows. If one is wrong or missing, note the OS and send:

- macOS: `plutil -p "/Applications/DaVinci Resolve/DaVinci Resolve.app/Contents/Info.plist" | grep -i -E "version|name"`;
- Windows: `Get-ItemProperty HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\* | Where-Object DisplayName -like "DaVinci*" | Select DisplayName, DisplayVersion`;
- Linux: `ls /opt/resolve/docs /usr/share/applications | grep -i resolve`.

Then update Resolve (or uninstall it) on one machine: the web admin follows within 5 minutes, and the audit log has a `resolve_changed` event.

## 5. Revocation

Revoke one machine in the web admin. Expected: it goes offline at once, its window says it was removed from the team, and restarting it does not bring it back.

## 6. Resource use at rest

Leave each enrolled machine 5 minutes without touching Banc, Resolve closed, then:

- macOS: `ps -o rss=,time= -p $(pgrep -x banc-agent) $(pgrep -x banc-session)`, twice one minute apart;
- Windows (PowerShell): `Get-Process banc-agent, banc-session | Select Name, WorkingSet64, CPU`, twice one minute apart;
- Linux: `cargo xtask idle-bench` gives the same figures.

Targets: agent under 15 MB, session helper under 10 MB, CPU time not moving between the two readings (or by a few hundredths of a second). Write the figures into `docs/measurements.md`.

## 7. Tray icon

Log out and in again. Expected: an icon in the menu bar or the notification area (GNOME outside Ubuntu: only with the extension of [the workstation](workstation.md#tray-icon)), its menu with the agent's state, "Ouvrir Banc" opens the window, "Quitter" ends it.

## Recording

Write the result of each step, the OS versions and the Resolve versions into the phase 1 PR or an issue. A failure of steps 3 to 6 blocks phase 2.
