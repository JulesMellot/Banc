# Notifications

A person is told once, by a notification of their system, when a render ended, when a file has two versions, when a card is safe, and when an export was commented on. An admin can also have the server write to Discord, Slack or ntfy.

## Who is told what

| Event | On which workstation | On the webhook |
|---|---|---|
| Render made in Resolve, published in `05_EXPORTS/` | The one that rendered it | Yes |
| Render of the queue, done or failed, with what is missing | The one that asked | Yes |
| Render cancelled by a person | Nobody | No |
| Render cancelled because its project was archived | The one that asked | Yes |
| File changed by two people | Both | Yes |
| [Comments](server.md#links-to-watch-an-export) of someone outside of the team on an export | Those that have the project | Yes |
| [Drawings of a review](projects.md#comments-of-an-export-in-the-timeline) that show in a render started by hand | The one that renders | No |
| Clips [on their proxies](ingest.md#clips-on-their-proxies) in a render started by hand | The one that renders | No |
| A timeline that was not as before once a clip had its original | The one that did it | No |
| Card safe to format | The one that copied it | No |

Someone who synchronizes from the window (`project sync --by-hand`) sees the conflict there, so only the other person is told. A person who has the state of a card in front of them (`ingest --check --seen`, window visible and in focus) gets no notification for it. Restoring a file gives none.

On the workstation of a camera assistant, the open window also plays a short sound when a card becomes safe. It can be turned off in **Ce poste**. With the window closed, there is only the notification.

## From the event to the person

The server writes the event in the table `news`, for a machine, in the same transaction as the change itself. It then sends the notice `NewsWaiting`, without content. The service repeats it to whoever waits with `NextNews`, and the session helper asks for what came after the last number it saw (`banc_session::notify`). Nothing polls. A connection counts as a notice, so an absence loses nothing: the server keeps the last 50 events of each machine. If long names make them larger than one message, the oldest give way.

**Once.** The helper writes the last number in `notifications.json` before it shows anything. If it stops in between, the notification is lost rather than repeated. The first time in a team, what happened before is not told. A server rebuilt from a backup numbers its news from the current time, so that they come after the numbers already seen.

**Not too many.** What happens within 3 seconds makes one notification, which counts: "2 rendus terminés, 1 fichier en deux versions".

**Comments of an export** (`banc_server::review::told`). Someone who watches writes for several minutes, so 3 seconds would not group anything. The server waits until nothing came for 3 minutes, 15 minutes at most after the first comment, then makes one event with their number. Neither the words nor the names of the viewers are in it. Comments that an admin already saw on the page, or that were removed meanwhile, are not counted, and what the team writes is not told. What waits is in the database (`review_links.untold_since`). The server tells the workstations that hold some content of the project, and the helper shows it only if the folder of the project is there.

**Drawings or proxies in a render.** The session helper sees it at its look of every minute, and tells it once per render. The server is not involved.

**Cards.** The server knows only what the depot says it holds, and that is not enough to format a card. It calls the workstation when the depot seems to have all its rushes of a project. The helper then runs `banc-agent ingest --check --news`, which asks the depot for the [proof](ingest.md#two-verified-copies). Only that proof makes a notification. It is written in the report of the card (`told`) before it is shown. If the depot does not prove everything, the helper looks three more times with growing pauses, then waits for the next call. A card of a project whose content was [deleted](projects.md#deleting-the-content-of-an-archived-project) is not told.

## What each system shows

| System | How | Limits |
|---|---|---|
| macOS | `osascript`, with a fixed script and the texts as arguments | Under the name of the script editor. macOS says nothing if the person turned these off |
| Windows | A balloon of the tray icon | None without the icon |
| Linux | `notify-send` | The packages recommend the package that brings it (`libnotify-bin`, `libnotify`). Without it, the text is on the tray icon only |

Names are data: they are arguments of a program or fields of a structure, never part of a script, a command line or XML. When the system may not have shown a notification, its text stays on the tray icon until someone clicks it.

None of the three has been seen on a real desktop yet.

## The webhook

Page **Notifications** of the web admin, off by default. `banc_server::webhook`.

**What leaves the server.** Without the names, only numbers. With them, the names of projects, timelines, files, links and people. The page says so next to the box, which is not ticked at first. The test message holds no name.

**The address is a secret**, since it lets anyone write to the channel. It goes in, and never comes out: the page only gets the host. It is in no log, event, diagnostic or error. It is in the database, and so in the backup sealed for the admin key.

**Where the server agrees to go.** `https` on port 443, without a user name in the address, and only the paths of the chosen service. The host is resolved, only its public addresses are kept, and the connection goes to these, not to a new answer of the DNS. No redirect is followed and no proxy is used. An ntfy server on the local network is therefore refused.

**Names cannot shout.** Mentions are off in the request (`allowed_mentions`, `parse`, `link_names`), and the text is escaped for each service, so that `@everyone`, `<!channel>`, links and markup stay text. ntfy gets plain text.

**Nothing waits for it.** Events go in the table `webhook_events`, 100 at most and 24 hours at most. A task sends what gathers within 5 seconds as one message, without holding the database. It wakes up only for an event or a planned new try.

| Answer | What Banc does |
|---|---|
| Not reached, 429, 500, 502, 503 | Tries again after 1, 5, 15, then 60 minutes. `Retry-After` is respected, up to an hour |
| No answer in time, 504, another 5xx, server stopped while sending | Not sent again: it may have arrived |
| Redirect or another 4xx | Dropped |

The page shows the last failure until a message arrives.
