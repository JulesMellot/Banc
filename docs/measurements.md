# Measurements at rest

Targets from section 10 of the plan: agent service under 15 MB of RAM, session helper under 10 MB, CPU at 0%.

`cargo xtask idle-bench` starts the agent built in release mode and reads `/proc` for 60 seconds, three times: the agent alone, the agent enrolled and connected to a server with its relay (10 seconds after its enrollment), then the session helper next to it. Memory is resident memory, `VmRSS`, shared pages included. The CPU allowance is 0.1% of elapsed time, i.e. six clock ticks over 60 seconds. The command fails beyond that, and `full.yml` runs it before every release.

| Phase | Date | Machine | Agent, memory | Agent, CPU | Session helper |
|---|---|---|---|---|---|
| 0 | 2026-11-11 | Linux x86_64, development container | 2.8 MB | 0 ticks in 10 s | not measured, it exits at startup |
| 1, alone | 2026-11-17 | Linux x86_64, Debian 13 workstation | 5.2 MB | 0 ticks in 60 s | 2.9 MB, 0 ticks (no tray icon on Linux) |
| 1, enrolled and connected | 2026-11-17 | Linux x86_64, Debian 13 workstation | 10.2 MB | 2 ticks in 60 s | same |
| 1 | to do | macOS | | | |
| 1 | to do | Windows | | | |

The server has no target of its own besides fitting on a 2 GB VPS next to PostgreSQL. It is measured by hand, release build, after start and three API calls, then 10 seconds idle.

| Phase | Date | Machine | Server, memory | Server, CPU | Threads |
|---|---|---|---|---|---|
| 1, server side | 2026-11-17 | Linux x86_64, Debian 13 workstation | 18.7 MB | 0 ticks in 10 s | 4 (2 Tokio workers) |
| 1, size profile | 2026-11-17 | Linux x86_64, Debian 13 workstation | 13.4 MB | 0 ticks in 10 s | 4 (2 Tokio workers) |

## Notes

**Phase 0.** The agent does nothing yet: a single-threaded Tokio runtime, the logs, waiting for the shutdown signal. The 2.8 MB are therefore the floor, leaving 12 MB for iroh, the HTTP client and everything else.

The first measurement gave 6.6 MB. `tracing-appender` preallocates its write queue, 128,000 lines by default, which costs 4 MB. The queue is brought down to 1,024 lines in `banc-platform/src/logging.rs`.

macOS and Windows measurements: to be done by hand in phase 1, once `idle-bench` can read memory on those OSes.

**Phase 1, workstation side.** Not enrolled, the agent waits on its local endpoint: 5.2 MB, more than phase 0 only because its binary grew (iroh, rustls, reqwest). Enrolled, it keeps an iroh connection to the server and to the relay: 10.2 MB, of which about 2 MB are its own memory and 8 MB the code pages of its binary. That is why the release profile is optimized for size: with `opt-level = 3` and thin LTO the binary was 13 MB and the enrolled agent 14.1 MB, against a 15 MB target. The two ticks a minute are iroh's keep-alives (QUIC every 5 seconds per path, relay every 15 seconds), kept for NAT traversal.

macOS and Windows: by hand, step 6 of `docs/phase1-checklist.md`. On those OSes the session helper carries a tray icon and an event loop, which Linux did not have then: its 10 MB target is to be checked there.

**Phase 1, server side.** The agent is unchanged since phase 0, so its measurement stands. The server runs the API, the iroh endpoint (connected to its own relay) and the relay, with a database holding one admin. The release binary is 17.6 MB. With the size profile of the workstation side: 10.2 MB and 13.4 MB at rest.

## Phase 2, 2026-11-18

`cargo xtask idle-bench` on Linux x86_64, release build, with the package work in the agent.

| Process | Resident memory | CPU over 60 s |
|---|---|---|
| Agent, not enrolled | 5.5 MB | 0.00% |
| Agent, enrolled and connected | 10.8 MB | 0.03% |

macOS and Windows remain to be measured by hand.

## Phase 3 and team diagnostics, 2026-12-20

Local Linux x86_64 release build with the file service, catalog connection and diagnostic collection enabled. This shorter run used `cargo xtask idle-bench --seconds 30`.

| Process | Resident memory | CPU ticks over 30 s |
|---|---|---|
| Agent, not enrolled | 5.6 MB | 0 |
| Agent, enrolled and connected | 11.5 MB | 0 |
| Session helper | 3.1 MB | 0 |

This measures idle processes. Transfer memory, the depot under load and other operating systems need separate measurements.

## Phase 5, server with PostgreSQL, 2026-12-22

Target: the server and PostgreSQL together on a VPS with 2 GB of RAM. `docker-compose.yml` with `COMPOSE_PROFILES=collaboration`, release build, Linux x86_64, Debian 13 workstation. Memory read from the containers' cgroups, without the disk cache, which Linux takes back when it needs the room.

| Container | At rest | 80 connections writing, a backup running |
|---|---|---|
| `banc` | 3.4 MB | 3.5 MB |
| `banc-postgres` | 30.8 MB | 339 MB |
| `banc-postgres-backup` | 1.0 MB | 4.6 MB |
| Together | 35 MB | 347 MB |

- The load is `pgbench` on a 456 MB database, not Resolve: 80 connections stand for a large team, and what Resolve really asks for remains to be measured. No agent was connected to the server.
- PostgreSQL's share grows with use up to its 128 MB of shared buffers, then with the number of connections, about 1.5 MB each here.
- `banc-postgres` cannot pass 1 GB (`mem_limit`), disk cache included. It reached that limit under load without a query failing: the cache gave way.
- The server's figure is lower than the 13.4 MB above because that one, `VmRSS`, counts the pages of its binary.
- PostgreSQL's image takes 474 MB of disk, only on servers that turn it on.

## Phase 5, PostgreSQL tunnel, 2026-12-22

Linux x86_64, Debian 13, release build, on a machine busy with other builds (load of 9 to 15 for 6 cores): read the latencies as orders of magnitude. PostgreSQL 18 in a local container, the server from the `bench_server` example with its database argument, and a renamed `sleep` as Resolve.

| Agent, enrolled and connected | Resident memory | CPU |
|---|---|---|
| The server has a database, Resolve closed | 11.5 MB | 2 ticks in 60 s |
| Resolve open, port open | 11.4 MB | |
| After the `pgbench` runs below, with 4 open connections | 11.4 MB (11.9 MB with only the relay address) | |

Looking for Resolve every 10 seconds costs nothing measurable on Linux, where the agent reads `/proc` itself. With `pgrep` it was about 15 ms of CPU each time, 0.15%. **macOS still uses `pgrep`**: to be measured there. Windows reads the process list without starting a program.

Added latency, `pgbench -S` (one small query and its answer), everything on the same machine, so this is the cost of the tunnel itself without any network:

| Path | 1 client | 8 clients |
|---|---|---|
| Straight to PostgreSQL | 0.13 to 0.15 ms | 0.45 to 0.52 ms |
| Tunnel, direct address known | 0.29 and 0.47 ms | 0.63 ms |
| Tunnel, only the relay known | 0.35 and 0.41 ms | 1.15 ms |

The tunnel adds 0.1 to 0.3 ms per round trip to that of the network. In the last row iroh may have found a direct path during the run. Nothing was measured over a real Internet link, which will dominate.

## Phase 3, automatic synchronization, 2026-12-22

`cargo xtask idle-bench` on Linux x86_64, Debian 13, release build. The session helper now has a project on its volume, so it looks for Resolve every 30 seconds.

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 5.7 MB | 0 |
| Agent, enrolled and connected | 11.3 MB | 3 |
| Session helper, Resolve closed | 3.6 MB | 1 |

With Resolve open (a renamed `sleep`), after a synchronization that published one file, measured by hand over 30 seconds between two rounds:

| Process | Resident memory | CPU ticks over 30 s |
|---|---|---|
| Agent | 11.8 MB | 1 |
| Session helper | 3.7 MB | 0 |

A synchronization is a separate process, not counted here. macOS runs `pgrep` for each look, about 15 ms: 0.05% expected, to be measured there. The tray icon of macOS and Windows is not in these figures.

## Phase 4, copying a card, 2026-12-22

### Copying a card

Linux x86_64, Debian 13, development build, from and to a disk in memory: only the memory of the program matters here. The peak is the one that the kernel reports for the process.

| File copied and verified | Peak resident memory |
|---|---|
| 50 MB | 12.0 MB |
| 4 GB | 12.3 MB |

The list of the files and the report add to this for a card of very many files. The speed is that of the slower disk: the copy is written, flushed and read back. The service at rest does not change.

### Asking the depot

Same machine, development build, with the server, the depot and the workstation on it: no network in between. A card of 3,000 files of 9 bytes, all on the depot, none confirmed yet.

| | Time |
|---|---|
| One look, all the files confirmed | 2.8 s |

About 1,100 files a second. Over a network, each file costs about three round trips (the server, the depot, and the depot to the server) and 16 are asked at once: some 180 files a second are expected with 30 ms per round trip. This was worked out, not measured. A look stops after 5 seconds and the next one goes on.

## Phase 3, several sources and upload limit, 2026-12-23

`dev/transfer-bench.sh`, release build, Linux x86_64, Debian 13, 6 cores: a server and two or three agents, each in its own network namespace, joined by a bridge, with `tc` for the speed of the links. The files are random data on a disk in memory. The time is that of the agent for a verified file, the peak is `VmHWM`, start included.

On the local network, no limit on the links:

| File | Sources | Time | Rate | Peak, reader | Peak, sources |
|---|---|---|---|---|---|
| 210 MB | 1 | 0.55 s | 380 MB/s | 14.4 MB | 12.6 MB |
| 1.57 GB | 1 | 4.2 s | 371 MB/s | 12.5 MB | 15.5 MB |
| 210 MB | 2 | 0.54 s | 385 MB/s | 15.9 MB | 12.7 MB |
| 1.57 GB | 2 | 4.1 s | 384 MB/s | 14.1 MB | 15.1 MB |

- Two sources share the work, about 200 MB/s each, but do not go faster here: the reader is the limit, one thread that decrypts, checks and writes. They help when the links or the disks of the sources are the limit, as below.
- Memory does not follow the size of the file. It varies by 2 to 3 MB from one run to the next.
- Four files at once, more than two sources, and the small processor of a NAS were not measured.

Outside the local network, 80 Mbit/s of upload for each source, so 10 MB/s:

| Case | What the bench shows |
|---|---|
| Two direct sources, 210 MB | 10 MB/s each for 4 seconds, then 5 MB/s each until the end: 17.6 s, against about 40 s for one source at half its line |
| One source, relay only at first, 230 MB | About 9 MB/s, then 5 MB/s after 4 seconds, all through the server. The direct path opens at 12 s, the transfer leaves the relay at 32 s and the server sends nothing more |

The peak was 15.8 MB at most in these runs.

At rest, `cargo xtask idle-bench` with this version:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.3 MB | 0 |
| Agent, enrolled and connected | 13.7 MB | 2 |
| Session helper | 4.1 MB | 0 |

13.7 MB is more than the 11.3 MB of the day before, so three agents of this version and three of `main` just before it ran side by side against one server, for 40 seconds: 12.2 to 12.6 MB for this version, 12.3 to 14.5 MB for `main`, 2 to 3 ticks each. This lot did not move the agent at rest. The figure varies by about 2 MB from one start to the next, and the 15 MB target is now close.

## Phase 6, renders made in Resolve, 2026-12-23

`cargo xtask idle-bench`, release build, same machine, while another build ran beside it:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.3 MB | 0 |
| Agent, enrolled and connected | 12.1 MB | 2 |
| Session helper | 4.4 MB | 1 |

The render queue adds nothing at rest: it comes with the observation of Resolve that is already made once a minute, and only while Resolve is open. The duration of that call on a long queue is still to be measured on a real Resolve (`seconds_during` in the `render_queue` check).

## Phase 6, render queue, server side, 2026-12-23

`cargo xtask idle-bench`, release build, same machine, nothing else running:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.4 MB | 0 |
| Agent, enrolled and connected | 14.5 MB | 1 |
| Session helper | 4.6 MB | 1 |

Three more starts, measured for 3 seconds each, gave 13.9, 12.0 and 12.1 MB for the connected agent: the range already seen on `main` (12.3 to 14.5 MB). The queue adds no task and no timer to the agent, and reads the permission from its file at each request. The server looks at the queue every 30 seconds; its memory was not measured again.

## Lot 2.2, installer of Resolve, 2026-12-23

`cargo xtask idle-bench`, release build, same machine, while another build ran beside it:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.3 MB | 0 |
| Agent, enrolled and connected | 12.3 MB | 3 |
| Session helper | 4.6 MB | 2 |

At rest the installer only waits for a new manifest or another version of Resolve: no timer. The memory during a download of several GB is not measured; the agent reads it 64 KB at a time.

Only one session helper runs per user session, so two `idle-bench` at the same time on one machine make the second fail with "VmRSS missing": run them one after the other.

## Phase 7, backups on the depot, 2026-12-24

`cargo xtask idle-bench`, release build, same machine, while another build ran beside it:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.6 MB | 0 |
| Agent, enrolled and connected | 12.3 MB | 1 |
| Session helper | 4.3 MB | 1 |

Nothing moved: a workstation does nothing more, and a depot sleeps between two notices and between two files that are due. Not measured: the memory of the server while it seals a backup (64 KB at a time, plus SQLite's cache), and that of a depot during a check.

## Lot 3.9, cache of the VPS, 2026-12-24

`dev/transfer-bench.sh cache`, release build, Linux x86_64, Debian 13, on a disk in memory, no limit on the links: a workstation sends one file to the cache with `project hand-over` and stops, then another one fetches it from there. The memory of the server is the peak since its start (`VmHWM`).

| File | Server at rest | After the reception | After the sending | Peak, reader |
|---|---|---|---|---|
| 52 MB | 16.6 MB | 18.2 MB (2 s) | 19.3 MB (1 s) | 13.2 MB |
| 2.1 GB | 15.5 MB | 19.7 MB (12 s) | 21.4 MB (9 s) | 14.6 MB |

Memory does not follow the size of the file: 4 to 6 MB for a transfer. Four receptions and eight sendings at once, the most the server accepts, were not measured. The times include the hashing and the look at the project. The slow disk of a real VPS was not measured either.

At rest, `cargo xtask idle-bench`, while another build ran beside it:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.4 MB | 0 |
| Agent, enrolled and connected | **15.1 MB** | 3 |
| Session helper | 4.5 MB | 0 |

**The connected agent went over the 15 MB target**, by 0.1 MB, and the command failed. The same lot had given 12.4 MB an hour before, without 7.1. So agents of this version and of `main` just before it ran side by side against one server, three rounds of four each, read after 40 seconds:

| Version | Low starts | High starts |
|---|---|---|
| `main` with 7.1 | 8, from 12.4 to 12.7 MB | 4, from 14.6 MB |
| This lot | 7, from 12.6 to 12.8 MB | 5, from 14.7 to 14.8 MB |

An agent settles at one of two levels, 2 MB apart, from one start to the next. `main` does it too, and that explains the variation noted in the lots above. This lot adds about 0.15 MB to both. The cause of the high level is not known: finding it is what would give the target its margin back.

## Lot 6.3, renders of the queue, 2026-12-24

`cargo xtask idle-bench`, release build, same machine:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.3 MB | 0 |
| Agent, enrolled and connected | 14.3 MB | 4 |
| Session helper | 4.9 MB | 1 |

The helper holds one more wait on the agent, answered every 5 minutes at most. The agent is on the high one of the two levels described above. Not measured: the helper during a render, which needs a real Resolve.

## Lot 5.5, changing the version of Resolve, 2026-12-24

`cargo xtask idle-bench`, release build, same machine, no change planned:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.4 MB | 0 |
| Agent, enrolled and connected | 12.2 MB | 1 |
| Session helper | 5.2 MB | 0 |

The agent is on the low one of the two levels described above, so this figure says nothing of the high one. Not measured: a workstation during a change, which waits for the server's word and downloads an installer once.

## The two levels of the agent, 2026-12-24

The 2 MB between two starts of the same agent are one transparent huge page of Linux. A mapping of about 3 MB gets one (`AnonHugePages: 2048 kB` in `smaps`) or not, depending on the address it receives at the start, when the kernel setting is `always`, as on this machine. The number of malloc arenas and the size of the thread stacks change nothing.

The agent now asks for ordinary pages (`banc_platform::process::use_small_pages`). Same tree with and without the call, side by side against one server, eight starts each, read 25 seconds after the enrollment:

| Agent | Low starts | High starts |
|---|---|---|
| Without | 6, from 12.6 to 12.9 MB | 2, from 14.5 to 14.7 MB |
| With | 8, from 12.6 to 12.9 MB | 0 |

Sixteen more starts with the call were all between 12.5 and 12.9 MB. Linux only: macOS and Windows were not measured and are not changed. The session helper does not make the call, because Resolve would inherit it.

## Lot 8.1, first page of the web admin, 2026-12-24

`safety_bench`, release build, on a local SSD: 200 projects, 306,000 files (304,000 contents, some in two projects), 4,000 versions, 1,009,000 locations, 2,039 files that are not safe, a database of 141 MB already in the memory of the system. The numbers of the contents are shuffled: they do not follow the rows of the files, as after months of revisions.

| Request | Time |
|---|---|
| Copies per project and the first 50 files | 0.93 to 0.96 s |
| The next 50 files | 0.93 to 0.98 s |
| Traffic by month | 0.5 ms |

The whole program, filling of the database included, stays under 12.1 MB. Nothing is sorted: the files, the versions and the locations are read through indexes that existed already, so SQLite needs no temporary file, for which the read-only container of the server has no folder. The price is one jump in the table of files for each file. With contents numbered in the order of the files, the best case, a first version of this bench gave 0.4 s.

The look has a connection of its own, and agents do not wait for it. Not measured: a database that is not in memory yet, and the slow disk of a real VPS.

At rest, `cargo xtask idle-bench`:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.5 MB | 0 |
| Agent, enrolled and connected | 12.6 MB | 1 |
| Session helper | 4.9 MB | 0 |

The space of the disk is read at the heartbeat that already existed.

## Lot 8.15, what a depot holds, 2026-12-25

`safety_bench`, release build without LTO, on a local SSD, the database in the memory of the system: 200,000 files and 600,000 locations, in 40 projects, then all in one project. Two rounds, the slower one.

| Request | 40 projects | One project |
|---|---|---|
| What takes the space | 0.67 s | 0.67 s |
| Top of a project | 34 ms | 0.81 s |
| Folder by name, first page | 13 ms (1,671 files) | 0.28 s (67,999 files) |
| Folder by name, next page | 2 ms | 2 ms |
| Folder by size, any page | 23 ms (3,329 files) | 0.56 s (136,001 files) |
| Search in everything | 34 ms | 30 ms |
| Everything absent, any page | 0.66 s | 0.64 s |

The indexes that existed are enough: no migration. A first page costs what its folder holds, because it adds up everything below. Not measured: the slow disk of a real VPS.

## Lot 8.20, the video of a link straight from the NAS, 2026-12-26

With [`dev/direct-video.sh`](../dev/direct-video.sh): the real server and agents, real browsers, between simulated routers. One way, 5 ms for each home and 10 ms for the server: 20 ms of round trip between the browser and the NAS, 30 ms with the server. The film is a `mov` of 60 seconds, 1080p, H.264, 25 Mbit/s, 190 MB, with its index at the end. One run each, on one machine that plays every part.

| Browser | Way | First picture | Jumps (five) | 40 MB as fast as they come |
| --- | --- | --- | --- | --- |
| Chromium 161 | direct | 1.12 s | 235, 54, 246, 270, 250 ms | 10.0 MB/s |
| | server | 1.10 s | 425, 47, 405, 393, 358 ms | 22.6 MB/s |
| Firefox 162 | direct | 1.48 s | 300, 82, 289, 60, 284 ms | 6.3 MB/s |
| | server | 1.31 s | 840, 41, 400, 59, 820 ms | 22.8 MB/s |
| WebKit 27.2 | direct | 2.23 s | 229, 229, 267, 218, 224 ms | 8.1 MB/s |
| | server | 1.78 s | 529, 379, 504, 402, 446 ms | 23.9 MB/s |

- The first picture comes from the server both ways. The WebKit of Playwright is not the player of an iPhone: only the hand test can tell for it.
- Three seconds after the start, nothing more came from the server.
- The direct speed is held on purpose to 4 times the rate of the video, 12.5 MB/s here. The simulated lines have no limit, so the server looks faster than it is behind a real one.
- Before that, a proof with the data channel alone gave 21 to 23 MB/s with a limit of 26 MB/s. Losses cost much: 3 MB/s with 0.05% of the packets lost, 0.8 MB/s with 0.5%. Below what the video needs, the page goes back to the server.

| Case | Result |
| --- | --- |
| The router of the viewer, or of the NAS, gives a port to each destination | By the server, no difference seen |
| No UDP out of the viewer's network | By the server, no difference seen |
| UDP cut while the video plays, then a jump | The jump takes 3.9 s, the next ones 0.4 s, by the server |
| Link cut by the admin | The NAS sends for 0.05 s more |

| Depot | Before the viewer | With one | Processor |
| --- | --- | --- | --- |
| With `viewers` | 15.0 MB | 20.2 MB | 3.2 s for the whole visit |
| The program of a workstation, by the server | 15.4 MB | 16.4 MB | 2.8 s |

These depots had just received the film. The program is 15.1 MB with `viewers` and 11.7 MB without. The workstations have the second one.

At rest, `cargo xtask idle-bench`, 60 seconds each, one run. It now measures the program of a workstation: its example turned the feature on.

| Program | Memory | CPU |
| --- | --- | --- |
| Agent, not enrolled | 6.5 MB | 0 ticks |
| Agent, enrolled and connected | 13.1 MB | 2 ticks |
| The same with `viewers`, as on a depot, nobody watching | 14.2 MB | 1 tick |
| Session helper | 5.6 MB | 1 tick |

## Lot 8.19, direct links, 2026-12-25

Between simulated routers, with [`dev/direct-links.sh`](../dev/direct-links.sh): a server behind the NAT of its host with no open port, reached by a proxy that only lets TCP in, and two homes. One way, 2 ms for the server, 5 ms for a home, 10 ms for the proxy. One TCP connection through the tunnel of the library stays busy during the whole test. The rates are those of one machine that plays every part and compiles meanwhile: they compare the two ways and nothing else.

| Link | First answer | Direct after | Round trip, direct | Round trip, relayed | Rate, direct | Rate, relayed |
| --- | --- | --- | --- | --- | --- | --- |
| Workstation to server | 0.1 s, by the relay | 0.3 to 0.4 s | 15.2 ms | 54.7 to 55.9 ms | 500 to 646 Mbit/s | 155 to 158 Mbit/s |
| Between two homes | by the relay | 0.6 s | 20.4 ms | 110.5 ms | 283 Mbit/s | 70 Mbit/s |

| UDP cut while the TCP connection is busy | Result |
| --- | --- |
| Cut of 12 s from about 5 s, new port on the router after it | silence of 8.2 s, relayed at 12.9 s, direct again at 17.4 s, about 0.3 s after the network came back |
| Two cuts of 10 s | relayed at 12.9 s, direct at 15.4 s, relayed at 35.1 s, direct at 37.8 s |

The TCP connection was never cut. Where a direct link is impossible (UDP blocked, a router that changes the port for each destination, discovery off), it stayed relayed, as before this lot.

**Three workstations, one after the other** (0.7 s apart, 2026-12-26). The server as released from 0.22.0 to 0.24.0 showed its address all the time; a single workstation then stayed relayed too on the three hosts without a firewall. In between: with an address shown only after a call, but to everyone at once. Relayed until the end of the test, 14 and 25 seconds:

| Host of the server | As released | Shown after a call | After the correction |
| --- | --- | --- | --- |
| UDP 443 published for another program | 3 of 3 relayed | 1 of 3 relayed | direct after 0.4 to 1.2 s |
| No firewall, kernel older than 6.12 | 3 of 3 relayed | 2 of 3 relayed | direct after 0.4 to 1.1 s |
| No firewall, kernel 6.12 | 3 of 3 relayed | 2 of 3 relayed | direct after 0.4 to 1.1 s |
| Firewall | direct after 0.3 to 0.5 s | direct after 0.4 to 0.6 s | direct after 0.4 to 1.2 s |

With the workstations of 0.22.0 and the corrected server, all three are direct within about a second after a redeployment.

The same three also become direct within 1.2 s of their connection when the server starts after them, replaces one without direct links, or replaces one they had a direct link to. The workstations of 0.22.0 took 18 to 24 seconds to ask for their address when the server started after them.

**On a real network**, one Linux workstation behind an ordinary router asked the two services: an answer each time, the same port for both. The real server was not reached: `banc-check-udp` is for that.

At rest, release build, 60 seconds each, `cargo xtask idle-bench`, then again with `BENCH_DISCOVERY=` for the discovery:

| Program | Before | After, discovery off | After, discovery on |
| --- | --- | --- | --- |
| Agent, not enrolled | 6.8 MB, 0.00% | 6.6 MB, 1 tick | 6.6 MB, 0.00% |
| Agent, enrolled and connected | 13.2 MB, 0.02% (1 tick) | 13.0 MB, 0.02% (1 tick) | 12.8 MB, 0.05% (3 ticks) |
| Session helper | 5.7 MB, 0.02% (1 tick) | 5.4 MB, 0.02% (1 tick) | 5.6 MB, 0.02% (1 tick) |

A tick is 10 ms, over 60 seconds, and there is one run of each: two ticks more with the discovery on may be its cost or chance. The path to the server is direct in all three columns, on the same machine and not through a router.

iroh already sent something every 5 seconds on each path. So the direct path to the server is held all the time, and nothing more is sent for it.

## Lot 8.2, archiving a project, 2026-12-24

At rest, `cargo xtask idle-bench`. A depot with nothing to erase waits for a notice and does nothing.

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.5 MB | 0 |
| Agent, enrolled and connected | 12.6 MB | 1 |
| Session helper | 5.1 MB | 0 |

## Lot 6.4, notifications, 2026-12-24

`cargo xtask idle-bench`, release build, same machine:

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.4 MB | 0 |
| Agent, enrolled and connected | 12.4 MB | 2 |
| Session helper | 5.5 MB | 1 |

The helper holds one more wait on the agent, answered every 5 minutes at most. The HTTP client of the webhook is in the server only.

## Lot 7.3, icon on Linux, 2026-12-24

`cargo xtask idle-bench`, release build, same machine. The helper now has its icon, shown by a fake desktop on a private bus.

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.6 MB | 0 |
| Agent, enrolled and connected | 12.7 MB | 2 |
| Session helper, with its icon | 6.0 MB | 1 |

A first run, while containers were running, gave 13.3 MB for the connected agent and the same figures for the rest.

## Lot 8.17, comments in the timeline, 2026-12-26

`cargo xtask idle-bench`, release build, Linux. The drawings are made in a process that ends (`banc-session review`): nothing of them stays in the helper.

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.9 MB | 0 |
| Agent, enrolled and connected | 13.4 MB | 3 |
| Session helper, with its icon | 5.7 MB | 0 |

The machine was busy with other builds. This lot adds nothing to the service at rest.

## Lot 8.21, files that arrive with Resolve closed, 2026-12-26

`cargo xtask idle-bench`, release build, Linux. The helper has a project on its volume and Resolve is closed: it now waits for a notice of the server all the time, through the service.

| Process | Resident memory | CPU ticks over 60 s |
|---|---|---|
| Agent, not enrolled | 6.5 MB | 0 |
| Agent, enrolled and connected | 13.5 MB | 2 |
| Session helper, with its icon | 5.7 MB | 1 |

The same as lot 8.17, within what changes from one start to the next. macOS and Windows were not measured.

## Transfers from a Mac, 2026-12-25

A 300 MB file left a Mac at 4.9 MB/s, over a Wi-Fi of 648 Mbit/s and a direct path. The service was registered with `ProcessType` set to `Background`: launchd reported `spawn type = background`, priority 4.

Measured with a small program that sends 60 MB over iroh 1.4.1, from the same Mac (macOS 27.4, arm64) to a wired Linux machine on the same network, iroh's default settings:

| Sender | Speed, 6 transfers |
|---|---|
| a TCP connection, for comparison (3 transfers of 300 MB) | 28.8 to 30.2 MB/s |
| started normally | 21.6 to 26.8 MB/s |
| under `taskpolicy -b`, the background policy | 2.6 to 8.3 MB/s |

The other settings tried, BBR instead of Cubic and a window of 8 MB, bring no clear gain on this network and do nothing against the background policy: iroh's defaults are kept. The service is now `Standard`. Its speed with this type is [below](#which-figure-counts-and-the-first-mac-and-pc-2026-12-25).

## Which figure counts, and the first Mac and PC, 2026-12-25

The same word, memory, is not the same figure on the three systems. Only what a process costs the machine counts, which leaves out the pages that it shares with every other program.

| System | Figure | How to read it | Why not the usual one |
|---|---|---|---|
| Linux | resident memory, `VmRSS` | `cargo xtask idle-bench` | It counts shared pages too, but the helper loads no framework: the difference is small, and the figure is never too low. |
| macOS | physical footprint | `footprint <pid>`, or `vmmap -summary <pid>`; as root for the agent | `ps` gives the RSS, which counts the pages of AppKit that all programs share. It moves with what the system keeps in memory: 24, 40, 61 and 73 MB were seen for the same helper. |
| Windows | private working set | the "Memory" column of the Task Manager | The whole working set counts the shared system libraries. |

Banc 0.20.1, at rest. The Mac runs macOS 27.4 on arm64:

| Process | macOS, footprint | macOS, RSS | Windows, private | Windows, working set |
|---|---|---|---|---|
| Agent | not measured, needs root | 12 to 20 MB | 6 MB | 24 MB |
| Session helper | 14.8 MB, peak 15.8 | 24 to 73 MB | 3.4 MB | 14.3 MB |
| An AppKit program with an icon and a menu, and nothing else | 10 MB | 40.8 MB | | |

The last line was measured on the same Mac, with fifteen lines of Swift. An icon in the menu bar costs 10 MB by itself, which is the whole target. The helper is about 5 MB above it. Its live heap has 2.2 MB more, the rest is fragmentation, stacks and other frameworks. No 73 MB of Banc was found: the footprint of the helper never went above 15.8 MB.

The target stays at 10 MB. Windows meets it, macOS does not.

One cause was certain, and is corrected. The helper kept all the texts of the interface for the whole session, and read them all again every minute, for the few that it shows:

| | Texts | Blocks | Memory |
|---|---|---|---|
| Before | 2,197 | 4,395 | 362 KB |
| Now, read once | 54 | 109 | 7 KB |

Counted on Linux, with an allocator that counts. It is a sixth of the 2.2 MB, and the minute's copy no longer comes and goes. The effect on the footprint of the Mac is still to be measured.

The service of the Mac with the type `Standard`, after a restart: 19 MB/s to one machine while another one received 12 MB/s. With the old type, 5.6 MB/s.

## Lot 8.16, links to watch an export, 2026-12-25

Release build without LTO, Linux x86_64, Debian 13: the server, a depot and the browser (Chromium) on one machine, with a slow hard disk and no delay on the links. The film is invented: H.264, 1080p, 25 images per second, 8 minutes, 3.1 GB, about 50 Mb/s, with its index at the end of the file.

| From the click to | Time |
|---|---|
| The first picture, file not in the memory of the system | 1.9 s |
| The first picture, after that | 0.2 to 1.1 s |
| The picture of a jump anywhere in the film | 0.3 to 1.0 s |
| The first picture of a film of 1.2 MB | 0.1 to 0.5 s |

No picture was dropped in 6 seconds of playing. A video paused for 52 seconds, whose place the server had taken back, went on at the next jump.

Memory with viewers who each take 2 MB/s at a different place of the film, over two links:

| Viewers | Server | Depot |
|---|---|---|
| None | 24 MB | 18 MB |
| 1 | 28 MB | 19 MB |
| 12 | 56 MB | 34 MB |
| 24, the most accepted | 84 MB | 36 MB |

The 25th is refused with `review_busy`. The first byte came in 5 to 42 ms. The memory does not go back down at once, but it does not grow either: rounds of 24 viewers, one after the other, stayed at 87 MB at most from a new start, and at 104 MB on a server that had worked for longer.

Not measured: a real line between the depot and the VPS, and the processor of a small VPS. While the depot receives a large file, it writes its progress to the disk every 64 MB and answers nobody during that time: up to several seconds were seen on this disk. The page tries again by itself.

## A big project comes into Resolve, 2026-12-25

`import_rushes` against the simulated Resolve, in Python on Linux: 13,000 files, which are 3,000 sounds in 60 folders and 10 sequences of 1,000 images, so 3,010 clips.

| Time given to a call | Calls | Longest call | All of them |
|---|---|---|---|
| 10 s, as in Banc | 1 | 3.8 s | 3.8 s |
| 1 s | 4 | 1.2 s | 4.2 s |

This is only what Banc itself costs: starting Python, sorting the files, reading the bins again. The simulated Resolve reads no media, so nothing here says how long a real one takes. The second line shows that a call stops soon after its time, and that the calls add nothing twice. The time per file on a real Resolve comes from the check `import_beside` of the self-test.

## Lot 8.23, a rush left to the NAS on purpose, 2026-12-26

The first page reads one more column of each content. The query of the files alone, through Python's SQLite on a local SSD, with 300,000 files whose contents are in no order, in the memory of the system: 0.75 to 0.81 s before, 0.90 to 0.95 s after. The whole look was not measured again with `safety_bench`.
