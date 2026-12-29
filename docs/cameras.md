# Cameras

How Banc recognizes the card of a camera, reads its names and finds the proxies that the camera made. Everything is data: `crates/banc-agent/src/project/cameras/cameras.json`, one entry per family. One pure engine reads it (`banc_agent::project::cameras`). The [sorting](ingest.md#the-sorting), the [copy](ingest.md#using-it) and the consolidation all use it, and there is no other list of cameras.

No card of any of these cameras was seen by us. The rules come from the public manuals named below, and what they do not say is in the last column.

| Family | Models | Proxies put in their place | Not confirmed |
|---|---|---|---|
| Blackmagic Design | PYXIS, URSA Cine, URSA Mini, Pocket Cinema Camera | Yes | The manual does not say in which folder the proxies are: both beside the clip and in a Proxy folder are accepted. |
| Sony | FX3, FX6, FX9, FR7, Alpha, XDCAM | Yes | The guides read do not name the folder of the clips. A clip folder named after the camera and the reel instead of M4ROOT is not recognized. |
| Panasonic | Lumix GH7, S5II, VariCam, P2 | Only when both are on the card that is copied | The proxy folder of the 'CINE Style' names, which ends with S. The extension of the proxy is not in the manual. |
| Canon | Cinema EOS, XF, EOS R | Only when both are on the card that is copied | The proxies of the Cinema EOS and of the R5 C: users report another name (MVIP0196.MP4) for some settings. Not linked. |
| ARRI | ALEXA 35, ALEXA Mini LF, AMIRA | No | These cameras make no proxy that the manual describes. |
| RED | DSMC2, DSMC3, KOMODO | No | The ProRes .mov that a DSMC2 writes in the .RDC folder: the guide does not call it a proxy. Not linked. |
| Nikon | Z8, Z9, Z6III, ZR | Yes | Two MOV and MP4 of one name are only linked when the name is one of a Nikon. |
| GoPro | HERO | No | Resolve may not read an .LRV: it is copied with the card, and never made a proxy. |
| DJI | Mavic, Air, Osmo | No | Resolve may not read an .LRF: it is copied with the card, and never made a proxy. |
| Insta360 | Ace Pro | No | Resolve may not read an .lrv: it is copied with the card, and never made a proxy. |
| Phone | Android, iPhone | No | No proxy. |
| AVCHD | Camcorders of several brands | No | No proxy. The names have neither a camera nor a date. |
| Any camera with reels | Atomos and others | No | No date is read from it. |

A camera that is not here is still copied whole and verified. Its files keep their places, and its proxies, if any, count as rushes.

A name with no camera in it (`C0001.MP4`) tells the family, never which camera of the shoot it is. Banc then [asks](ingest.md#one-click), except for the first card of a project.

## Where a proxy goes

Resolve links a proxy by itself when it is in `Proxy/`, beside the original, with the name of the original. So does [the edit on the proxies](ingest.md#clips-on-their-proxies). The copy therefore puts it there, whatever the camera called it: `SUB/C0001S03.MP4` becomes `CLIP/Proxy/C0001.MP4`. `banc_proto::proxies` has the only rule for "this proxy belongs to that original", and a test holds every entry against it.

Nothing else of the card changes place. These stay where the camera put them, and the window names the first ones:

- a proxy whose original is not on this card. Some cameras write the proxies on the second card;
- two originals that would share one proxy, or two proxies for one original. Banc does not guess;
- `.LRV` and `.LRF` files: Resolve may not read them.

The report of the card says where each file came from, so the card is still checked file by file, and copying it again works. The index that a camera writes on its card (`MEDIAPRO.XML`) still names the old place of the proxies.

## Adding a camera

1. With the card plugged in: `banc list-card /Volumes/CARD > samples/<id>.txt`. It prints the names, sizes and dates, and reads no content.
2. Check that nothing private is in the names, shorten the list, and put it in `crates/banc-agent/src/project/cameras/samples/`. After each proxy that has to move, add ` -> ` and its place. The lines before the list say what the card must give: `camera: A`, `date: 2026-08-15`.
3. Add an entry of the same `id` to `cameras.json`. No Rust code.
4. `cargo nextest run -p banc-agent cameras`. A test reads every entry on its sample, and fails for an entry without one.

Say in `source` where the rule comes from, and in `unconfirmed` what nobody has seen. **Never write a rule for proxies from a guess**: a wrong one puts a clip under another one.

| Field | |
|---|---|
| `folders` | Folders at the top that tell the card. `whole`: all of it is the card. `with_folder`, `beside_file`: only with this beside it |
| `at_top` | The clips are at the top, with no folder: their names tell the card |
| `clips` | Extensions of the originals |
| `names` | Forms of the names: `{camera:1}` one character, `{clip:3+}` three or more, `*` anything. The first that fits wins, so the strict ones come first |
| `companions` | Files that go with the clips and are no clips |
| `proxies` | `folder` from the original, `prefix`, `suffix`, `extensions`, and the extensions of the `originals`. `other_card`: the camera usually writes them on another card |

## Sources

- **Blackmagic Design**: PYXIS manual, pages 18, 80 and 82 (file naming, proxies on by default as H.264 .MP4 with the same name, stills in Stills). Pocket Cinema Camera manual, 'File Naming Convention'.
- **Sony**: Help guides of the FR7 and FX5, 'Proxy Recording': /PRIVATE/XDROOT/Sub and /PRIVATE/M4ROOT/SUB (without PRIVATE on CFexpress A), clip name plus S03, .MP4. FR7, 'Clip Name Format'.
- **Panasonic**: Manuals of the DC-GH7 and DC-S5M2, 'Proxy Recording': same file name, folder xxx_PRXY, on card slot 2. Banc links them when both are on the card that it copies.
- **Canon**: EOS R1 manual, 'File Naming' and 'Selecting Cards for Recording/Playback': a proxy has the name of its movie plus _Proxy, on card 2. The order of the fields of a Cinema EOS name comes from names that users quote.
- **ARRI**: ALEXA 35 user manual, 'Clip Naming Scheme'. ALEXA Mini names from the examples of Codex and Avid (A004C022_200121_JK4L).
- **RED**: RED Media Operation Guide, 'Clip Naming Convention', and REDCINE-X PRO guide, 'R3D File Structure' (.RDM, .RDC, .R3D).
- **Nikon**: Z70, Z5II and ZR manuals, 'File Naming': RAW and proxy share their name, .NEV, .R3D or .MOV and .MP4. ZR, 'Video file naming': clips in CLIPDATA/CLIP.
- **GoPro**: GoPro names as described by the camera profiles of Kdenlive: GX/GH and GL, .LRV beside the .MP4.
- **DJI**: Camera profiles of Kdenlive: .LRF beside the .MP4.
- **Insta360**: Camera profiles of Kdenlive: VID and LRV, .lrv beside the .mp4.
- **Phone**: Common names of phones.
- **AVCHD**: The folders of the AVCHD format.
- **Any camera with reels**: The usual form of a reel: a letter, three digits, then a clip.

Pages read on 2026-12-29:

- Blackmagic PYXIS: [manual](https://www.lensrentals.com/product-assets/2176814d-ced7-4fb9-9551-27f1b1b4193b/BlackmagicPYXISManual.pdf), pages 18, 80 and 82.
- Sony: [FR7](https://helpguide.sony.net/ilc/2240/v1/en/contents/TP1000673435.html), [names of its clips](https://helpguide.sony.net/ilc/2240/v1/en/contents/TP1000673465.html), [FX5](https://helpguide.sony.net/ilc/2630/v1/en/contents/proxy_shooting.html).
- Panasonic: [GH7](https://eww.pavc.panasonic.co.jp/dscoi/DC-GH7/html/DC-GH7_DVQP3109_eng/0038.html), [S5II](https://eww.pavc.panasonic.co.jp/dscoi/DC-S5M2/html/DC-S5M2_DVQP2839_eng/0170.html).
- Canon: [EOS R1](https://cam.start.canon/en/C018/manual/html/UG-07_Set-up_0030.html).
- Nikon: [ZR](https://onlinemanual.nikonimglib.com/zr/en/09-04-51.html).
- GoPro, DJI, Insta360: [the camera profiles of Kdenlive](https://docs.kdenlive.org/en/tips_and_tricks/useful_info/using_camcorder_proxy_clips.html), users and not the makers.
