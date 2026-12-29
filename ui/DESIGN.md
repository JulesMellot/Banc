# Design of the Banc interface

One Svelte frontend shows two interfaces: the window on a workstation
(`src/app`) and the web admin (`src/admin`). They share this base. `App.svelte`
loads one or the other, each with its own CSS.

## Intent

An editor opens Banc for ten seconds, between two things to do in Resolve. The
screen answers at once: is my project up to date, who is in it, may I format
this card, does something wait for me. So:

- One thing at a time. A list on the left, what is chosen on the right.
- One main action per screen, in orange. For a project it is "Ouvrir dans
  Resolve". Everything else is quieter.
- What goes well takes one line. What needs a person comes first, with its
  action, from any screen (`lib/notices.ts`, `app/Notices.svelte`).
- What Banc does by itself has no button. A button for it appears only when it
  failed, or when clicking is the only way out.
- Banc shows what it knows. A value it does not have is not shown, and never
  guessed.
- Rare things are folded away or in "Ce poste", but nothing is out of reach.

The look comes from the tool next to it: dark, dense, flat, thin lines, and
the tracks of a timeline for the media of a project.

## Tokens

All in `src/styles.css`, and no color is written anywhere else. They are in
OKLCH, and the build adds plain values for older engines. The window is dark
(`data-theme="dark"` on the root), the web admin follows the system.

| Token                                      | For                                                         |
| ------------------------------------------ | ----------------------------------------------------------- |
| `--bg`, `--side`, `--raised`               | the page, the side bar and fields, a surface above the page |
| `--line`, `--edge`                         | lines that separate, borders of fields                      |
| `--fg`, `--muted`                          | text, quieter text                                          |
| `--accent`, `--accent-over`, `--on-accent` | the main action and the focus ring, nothing else            |
| `--ok`, `--warn`, `--bad`                  | a state, always with words                                  |
| `--clip-a`, `--clip-b`                     | clips of the tracks: picture, then sound and graphics       |
| `--radius`, `--radius-large`               | 6 px and 10 px                                              |

`lib/colors.test.ts` checks the contrast of both themes (WCAG AA). A new token
that carries text goes in it.

## Icon

A B made of two clips against a playhead, orange on a dark tile. The same
drawing everywhere: application, tray, tab of the browser. The menu bar of
macOS shows its bare shape in the color of the system. `src-tauri/icons/make.py`
writes all the files: change the drawing there, never in a file.

## Type

Archivo, variable in weight and width, bundled (`@fontsource-variable/archivo`,
license in `public/licenses`). Never from the network. Titles are wider
(`font-stretch` 106 to 118%), not only bigger.

|                          | Size  | Weight                          |
| ------------------------ | ----- | ------------------------------- |
| Title of a screen (`h1`) | 26 px | 650                             |
| Part (`h2`)              | 17 px | 650                             |
| Text                     | 14 px | 400, 600 for what one looks for |
| Detail (`small`)         | 13 px | 400                             |
| Head of a table          | 12 px | 400                             |

Digits have a fixed width. The monospace font is for what is copied or
compared: codes, paths, hashes.

## Components

- `button`: the common one. `.primary`: the main action, once per screen.
  `.link`: a quiet action in a line. `.danger`: deletes something, after a
  question on the same screen.
- `label.check`: a box and its text, one target.
- `table`: thin lines, no frame, numbers on the right (`.n`).
- `progress`: 4 px, always beside the figure in words.
- `[role='alert']`: a failure. `.ok`, `.warn`, `.bad`, `.muted`: tones of text.
- In the window (`app/app.css`): `.head` (name, one line, main action), `.part`
  (a part and its action), `.note` (what needs a person: one surface, no
  frame), `.stack`, `.actions`.
- `app/Keep.svelte`: what this workstation keeps of a project, on one line under
  its name. Choosing says what it deletes or brings, and asks once.
- `app/Find.svelte`: one field at the top of **Médias**. As soon as something is
  typed, the clips found take the place of the rest of the tab, one line each. A
  click opens the clip under its line (`app/ClipView.svelte`): its picture, then
  what the camera wrote. A fact that is missing has no line.
- `app/ClipNote.svelte`: **Bonne prise** and one line of words, under the picture.
  It is saved while one types, so there is no button to save, and the text only
  speaks when something waits or fails. A good take has a check in the list.
- `app/Row.svelte`: a line of "Ce poste": what, how it stands, what can be
  done. `app/Fold.svelte`: folded away, starts its content once opened.
  `app/Help.svelte`: a longer explanation, behind the question it answers.
  `app/Tracks.svelte`: media as tracks. Filled is here, outlined is only on the
  NAS, and the text beside says the same thing.

Every control shows hover, focus, disabled and busy. While something goes on,
its button says what ("Ouverture…") and cannot be clicked again. Targets are at
least 24 px high. Everything works with the keyboard, tabs with the arrows.
Motion is limited to short color changes, and off with reduced motion. Two
exceptions: the first launch, and the card that becomes safe on the page of a
camera assistant.

Not here: decorative gradients, glows, shadows, colored side borders, a card in
a card, icons in tiles, pills. The one gradient of the window says that the
page goes on below.

The window opens at 1000 × 680 and goes down to 640 × 460. Check both, a very
long project name and twenty projects.

## The page of a camera assistant

`app/Today.svelte`, first in the side bar for this role only. It is read standing, from
afar, sometimes in the sun: titles and answers are larger than anywhere else, and one
button does everything.

- `app/CardRow.svelte`: a card in hand. Its drawing carries the camera and the number,
  its answer is in 25 px, and two lines of blocks say how far each copy is. The last
  block is only filled when nothing is missing.
- `app/DayTracks.svelte`: the day as tracks. Filled is on the NAS, outlined is not yet,
  and a legend says it: color alone never does.
- A card never moves in the list while someone looks at it: the newest is on top.
- When a card becomes safe, its drawing is let go once, and a short sound plays.
  `src/app/ready.wav` is a real recording, its source is in `public/licenses`.
- "Plein soleil" is the light theme of the web admin, chosen at the bottom of the bar.
- `app/Shots.svelte`: the clips by day, as images, since this person knows a clip by
  its picture. The days stay in sight at the top. A clip opens in place of the list,
  with the arrows of the keyboard, and closing it gives back the same place.
- `app/Report.svelte`: the report of a day is a sheet of paper, white in both themes
  (`data-theme="light"`), and what is printed is this sheet alone. It has no field to
  fill in. Look at a change on paper too, with the window dark.
- What needs no one is not shown: no button to free space while there is room, no word
  about Resolve.

## The first launch

`app/Welcome.svelte`, seen once, by someone who has just installed Banc. It is the
only place of the window with an animation, because nobody waits behind it to work.

- One drawing from the opening to the window: 49 clips that move, and are never
  replaced. `lib/stage.ts` says where they stand in each scene, for any size of
  window. `app/painter.ts` moves them, and stops as soon as all is still.
- What moves means something: the clip of this workstation is the button that was
  clicked, the timeline takes its colors with the true steps of joining, and there is
  no invented percentage.
- It asks nothing that joining does not need, and "Passer" skips the opening.
- The trial card uses the words of a real one, in the same order, and the screen says
  that nothing is copied. It is the only other place that may say "Vous pouvez la
  formater".
- With reduced motion, no opening, and each scene is there at once.
- The drawing is not read aloud: the texts say all that it shows.
- An admin can see it again from "Ce poste". It then says that it is a demonstration, and
  "Passer" leaves it from any scene.
- Check it at 1000 × 680 and 640 × 460, with a long name and a refused password.

## The web admin

For the person who set Banc up, and comes back now and then, on a computer or a
phone. It answers one question before the others: can something be lost today?

- Six pages: Accueil, Projets, NAS, Équipe, Logiciels, Réglages. What is behind a
  line has its own page and its own address (`lib/routes.ts`), so that reload
  and back work. Old addresses still lead somewhere.
- Accueil starts with the answer, as a title (`lib/home.ts`). `verdict`
  (`lib/overview.ts`) decides it. In doubt it says so. "Tout est à l'abri", and
  never "en double": a file other than a rush may be on the NAS alone. Rushes left
  to the NAS on purpose get one quiet line that says the risk (`chosen`), and the
  title is then "Tout est à sa place".
- A list has one line per thing: its name, how it stands, one figure. The name
  is the link. Rare actions are quiet links under the list.
- What is not needed is not shown: no empty "À faire", no bar without a change
  to publish. The first visits show three steps instead (`FirstSteps`).
- The pages follow by themselves, so there is no button to refresh. Never under
  a person who types (`Shell.svelte`).
- "Enregistrer" keeps an unsigned draft, "Publier" opens the application, which
  signs. A page with changes nobody saved holds the person back before leaving.
- A dropped file is recognized by its name and by the names inside the archive
  (`lib/guess.ts`). What is not certain is asked, and nothing is published
  before the answer. Never fill in a guess as if it were known.
- NAS is a file browser: breadcrumb, folders first, heads that sort, arrows from
  line to line. All of it is in the address, so back finds the place one left.
  A file that is there says nothing; only what is absent or unsure has a word.
  When the NAS is off, the page says first that it only remembers.
- A hard step back asks first, in `Ask`: the title says what, the button too,
  and Escape says no.
- Names are typed by people: a sentence puts them first, or after "sur" and
  "par", never after "de" or "le". The error of a program is translated
  (`lib/failure.ts`), and its raw text stays on the page of the machine.

In `admin/admin.css`: `table.lines` becomes two lines per row on a phone.
`.quiet` holds the links under a list. Check the pages at 1100 and 390 px wide,
light and dark, with twenty machines and with none.

## The page of an invitation

`src/invite`, for someone who does not have Banc yet, may be in a hurry, and
sees it once. Same tokens and type, light or dark like the system.

- It recognizes the computer and shows one orange button: the installer, then
  "J'ai installé Banc" once the download started. Someone who already has Banc
  finds its button first.
- The words of the warnings are those of the system, and the same as in the
  guide.
- What it decides is in `lib/invite.ts`. It only holds the texts that
  `lib/invite-texts.ts` lists, and has no style in its lines: its policy
  refuses them.
- Check it at 1000 and 390 px, on a Mac, Windows, a phone and an unknown
  system.

## The home page

`src/invite/Home.svelte`, for whoever opens the same address without an
invitation. It is laid out as an edit suite: the Banc window is the viewer, and
under it a timeline has one track per machine (`Day.svelte`, `Screen.svelte`).

- What is drawn follows from one position of the playhead, through `lib/day.ts`.
  Same rule as in the window: filled is here, outlined is not. The card is
  "safe" only once the NAS has all of it, there too.
- The words in the drawn window are those of the real one, compared by a test.
- The day plays once on a computer. On a phone, the timeline stays in sight and
  reading moves it. With reduced motion, nothing moves by itself.
- The texts under the timeline say all that it shows: it is not read aloud.
- Under it, `Parts.svelte`: three parts, each with its own drawing. No cards.
- It presents. No form, no installer, no documentation: links lead there.
- Invented people and projects, no figure, no praise.
- Check it at 1440, 1000 and 390 px, light and dark, in both languages.

## The page of a link

`src/review`, for someone who only wants to watch a video, often on a phone, and
has never heard of Banc. Nothing on it presents Banc.

- Always dark, whatever the system says: a picture is judged on a dark ground.
  The video takes all the room, and no color but its own is on the screen.
- A place is a frame. The time code, the bar and the picture always agree
  (`lib/frames.ts`).
- A comment stays on the picture where it began. What is written or drawn is
  never lost by looking elsewhere in the video.
- Orange is for what is said: the marks on the bar, the team, "Envoyer". The four
  colors to draw with (`--ink-*`) have a dark edge, to be seen on any picture.
- On a computer the comments are beside the video, on a phone under it.
- No black picture without a sentence: format not played, NAS that is off, link
  that ended. The sentence says what to do (`lib/player.ts`).
- Nothing tells whether the video comes from the NAS or from the server. Only the
  list of links says it, in the line that says when the link was watched.
- One answer for a link that does not work, whatever the reason.
- It only holds the texts that `lib/review-texts.ts` lists.
- Check it at 1280 and 390 px, with a vertical video too.

## Words

Write each text in every catalogue under `src/lib/i18n/` in the same PR.
Keep keys and placeholders identical. Add a language with one catalogue and
one entry in `languages.json`. Let the system or browser choose on first use.

| French        | English        |
| ------------- | -------------- |
| rushes        | footage        |
| carte         | card           |
| poste         | workstation    |
| étalonnage    | grade          |
| proxy, proxys | proxy, proxies |
| timeline      | timeline       |
| chutier       | bin            |

Use the exact menu names of Resolve when known. Otherwise describe the action.

- Short, direct, "vous". One idea per sentence. Say what happened, then what to
  do.
- Words of the trade: poste, NAS, rush, proxy (des proxys), timeline, carte,
  export, rendu. Not "dépôt", "manifeste", "paquet", "pair" or "révision".
- A button says what it does: "Copier une carte", never "OK" or "Valider".
- Dates as people say them, through `lib/when.ts`: "il y a 5 min", "hier à
  18 h 40", "ce soir à 21 h".
- A word agrees with its number: `{n} {n|fichier|fichiers}`, never
  "fichier(s)". Rust and TypeScript count zero as singular in French
  and plural in English. Both count one as singular.
- No em dash. No non-breaking space to type: `t()` adds them in French.
- A help text over two lines goes behind its question (`Help`).
- A warning that protects files is never softened, shortened out of its meaning
  or folded away. "Vous pouvez la formater" is only for a card in the state
  `safe`. Everything else, even unknown, says "Ne formatez pas". In English, only
  `safe` says "You can format it". All other states say "Do not format it".

A change of a text quoted in `docs/guides/` changes the guide in the same PR:
`lib/i18n/guides.test.ts` compares them.

## Where decisions live

A component shows. What it shows is decided by pure functions in `src/lib`,
with their tests: `project.ts` (where a project stands, tracks), `keep.ts` (what a
choice deletes and brings), `cards.ts` (may
a card be formatted), `notices.ts` (what is announced, and in which order),
`when.ts`, `tabs.ts`, `join.ts` (joining in one go), `todo.ts` (what is left to
do on a new workstation). For the web admin: `overview.ts` and `home.ts` (what can be
lost, what is left to do), `people.ts`, `software.ts` (what waits to be
published), `guess.ts` and `zip.ts` (what a file is), `failure.ts`, `routes.ts`, `depot.ts` (what the NAS holds).
What several screens share is in the `*.svelte.ts` files of `src/app` and
`src/admin`.
