# SynapseCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/SynapseCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/SynapseCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/SynapseCtrl-Linux?label=release)](https://github.com/VoidedKN0X/SynapseCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

A native GTK4/libadwaita version of [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl), the app
that administers your self-hosted [Matrix Synapse](https://github.com/element-hq/synapse) server
through Synapse's admin API, for Linux phones (postmarketOS/Alpine, Phosh). Written in Rust, with the
Ctrl series look of the Android app. No Android runtime, no emulation, no web view. It's an admin
tool, not a chat client: for chatting, use [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) or any
other Matrix app.

## Screenshots

<p><img src="data/screenshots/1-overview.png" width="200" alt="Your Synapse server at a glance"> <img src="data/screenshots/2-users.png" width="200" alt="Users"> <img src="data/screenshots/3-rooms.png" width="200" alt="Rooms"></p>

## Features

Everything SynapseCtrl for Android does, on a Linux phone:

- **Overview**: Synapse version, active and deactivated users in the Pulse ring, rooms, local media
  size and open event reports, an **attention list** (failing health checks, new reports, servers
  failing over federation, media over your limit, database updates running) and **health checks**:
  Synapse reachable, client and server discovery (`/.well-known/matrix/client` and `/server`),
  federation (version and signing keys where other servers connect), **large requests** (a 300 kB
  test request through your public address, to catch a reverse proxy that rejects uploads while
  small requests still work) and **calls** (the MatrixRTC service in client discovery answers, and so
  does LiveKit itself next to it). No outside tester service is used. Pull down (or the refresh
  button) to check everything again now.
- **Users**: search, filter (active, admins, deactivated, guests) and sort (user ID, display name,
  newest, last seen), with avatars, admin and status tags, last seen and device count. **Create
  users** with a generated password. **Find an account by e-mail address** from the search. Each user
  has their profile with **e-mail addresses and phone numbers you can edit**, devices with IP and last
  seen (log out one or all), **sessions** (every IP address, time and app Synapse saw) and **pushers**
  (where notifications go), joined rooms, uploaded media and rate limit override, and actions:
  **reset password**, **server admin**, **shadow-ban**, **suspend**, **lock**, **quarantine all
  media**, **redact all messages** (with live progress), **server notice** and **deactivate** (with
  the GDPR erase option explained).
- **Invites**: registration tokens with uses, remaining sign-ups and expiry; create, change and
  delete them, and **share a ready-made invite** with the server, the token and how to sign up with
  ChatCtrl or another Matrix app (copy it, or send it by e-mail).
- **Rooms**: search, filter (public, empty, large, and **Database**: the rooms that take the most
  space in the server's database, with Synapse's estimate) and sort, with members, encryption, directory and
  federation tags. Each room shows its settings, state and members and has a **message browser**
  (newest first, any event in full), and offers **purge old history** (older than a number of days,
  with live progress), **make me room admin**, **block**, **clear loose ends** (a slow room's
  extra forward extremities, shown with their count when there are any), **quarantine all media**, **remove a local
  member** and **delete** (block, purge and moving members to a new room), with live progress.
- **Media**: storage per user, each user's files (newest or biggest) with quarantine and delete,
  **purge cached remote media**, **delete old or large local media** with a count beforehand, and
  quarantine by media ID.
- **Reports**: event reports with the reported message, reporter, sender and room, and user reports;
  delete handled reports, and go straight to the sender's account.
- **Federation**: every server yours talks to, failing ones first, and **reset connection** for a
  server that's back.
- **Server notices** to one user or to every active local user, with a preview.
- **Notifications** from SynapseCtrl's own background checks every 15, 30, 60 or 120 minutes: new
  event reports, failing health checks, unreachable servers, new users and media over a limit
  (5 GB to 1 TB), with optional **push through ntfy** (see below). While background checks are on,
  SynapseCtrl keeps running with its window closed and starts when you log in. With [NtfyCtrl](https://github.com/VoidedKN0X/NtfyCtrl-Linux) installed and switched on, SynapseCtrl doesn't keep running for this: NtfyCtrl's small service wakes it for each push or check.
- **App shortcuts** (long-press the icon in the app grid): New invite, Users, Event reports.
- **Safe by design**: read-only mode per server, enforced for every request; a confirmation for every
  change; the user ID, room ID or server name typed in before deactivating, redacting, purging,
  deleting a room and deleting old local media; certificate pinning; redirects never followed;
  requests only ever go to the saved address; access tokens encrypted with a key in the keyring
  (gnome-keyring); and the **app lock** with its own PIN (600,000 rounds of PBKDF2, very obvious PINs
  refused), fingerprint unlock through fprintd, a growing wait after wrong PINs that survives
  restarts, "lock again" timing, **Confirm changes** before anything changes a server, and "Forgot
  PIN?", which asks for the phone's own password and removes your servers before the lock goes off. While locked, your tokens stay encrypted with the PIN and nothing is sent to your servers,
  unless background checks are on.
- **Back up and restore settings** to a file (the Android app's format): the privacy switches and
  the notification choices, never servers, tokens, the PIN or certificates.
- **Several servers**, and sign-in with an admin password or a pasted access token.
- **Ctrl Tonal look**, as in SynapseCtrl for Android: every screen built from deep tones of one
  colour family (soft light ones in light mode), cards and settings lists as solid rounded blocks one
  tone above the background with icons in small tiles, the Pulse ring with active users on the
  Overview, round top-bar buttons, and the floating pill tab bar (see-through in the bar tone over a blur of what scrolls under
  it; the selected tab on a soft accent pill with its name). Dark and light follow Phosh's dark-style setting
  or your choice (System, Light, Dark, Pure black). **Colour from wallpaper** (on by default) takes the
  tones from the phone's accent colour, otherwise from SynapseCtrl's teal; **Reduce transparency** makes
  the tab bar solid. System fonts only (the phone's monospace font for
  IDs and numbers). A tablet layout, and English, Dutch, French and German following the phone's
  language.
- **Short vibrations** when you switch tabs, flip a switch or type your PIN; a firmer one after a wrong
  PIN. They follow the phone's own feedback setting (feedbackd): on silent nothing vibrates. The app has
  no switch of its own for them.
- **A hidden easter egg**: open the user @neo and the screen briefly turns into the Matrix.

### Push through ntfy

Synapse can't push anything itself, so a push is only a wake-up call. Under Settings › Notifications,
turn on **Check in the background** and **Check when ntfy pushes**, and enter your ntfy server.
SynapseCtrl makes its own secret topic, listens on it, and shows the **push address** (treat it like
a password). Let something on your network post to it, like a cron job:
`*/5 * * * * curl -fsS -d check 'https://ntfy.example.com/upAbC123?up=1' >/dev/null`. Every push
makes SynapseCtrl check your servers at once, at most once a minute; what the message says is ignored.

## Install on your phone (postmarketOS / Alpine, aarch64)

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add synapsectrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

Download `SynapseCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the
[latest release](https://github.com/VoidedKN0X/SynapseCtrl-Linux/releases/latest), then on the phone:

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring
tar xzf SynapseCtrl-Linux-*-aarch64-alpine.tar.gz && cd SynapseCtrl-Linux-*-aarch64-alpine
sh install.sh
```

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum SynapseCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify SynapseCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/SynapseCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Getting started

1. Open SynapseCtrl and enter the address where Synapse answers, like `https://chat.example.org`,
   or its LAN address like `http://192.168.0.20:8008`. Without `http://`, SynapseCtrl uses HTTPS. It
   only ever connects to this exact address; there's no second or fallback address. Plain HTTP is
   only allowed for addresses on your own network or tailnet (private and Tailscale addresses,
   `.lan`, `.local`, `.home.arpa`, `.internal`, `.ts.net` and single-label names, which must also
   resolve to a private address), after you switch it on for that server.
2. Sign in with an admin account: its username (`alex` or `@alex:example.org`) and password, or
   paste an access token. With a password, SynapseCtrl logs in once and gets its own access token
   and device, **SynapseCtrl (Linux)**; the password is never stored. A pasted token is logged out
   when you remove the server, so don't paste the token your chat app uses.
3. If Synapse uses a self-signed certificate, compare the fingerprint SynapseCtrl shows with your
   certificate's (`openssl x509 -in cert.pem -noout -fingerprint -sha256`), then tap **Trust**.
4. SynapseCtrl checks that the account is a server admin and shows the Synapse version. Choose
   whether to use **read-only mode**, and tap **Continue**.

Your servers, **Settings** and **About** are on the **You** page: tap your profile picture at the top
right of any tab. The Android README explains
[creating an admin account](https://github.com/VoidedKN0X/SynapseCtrl#create-an-admin-account),
[keeping the admin API off the internet](https://github.com/VoidedKN0X/SynapseCtrl#keep-the-admin-api-off-the-internet)
and [Matrix Authentication Service](https://github.com/VoidedKN0X/SynapseCtrl#matrix-authentication-service-mas);
all of it applies here too.

## Privacy

SynapseCtrl only talks to the Synapse servers you add (and, if you turn on push, your own ntfy server).
The health checks also ask your server's public addresses, on your server name and the hosts its
`.well-known` files name, without your token, and send one 300 kB test request there that changes
nothing. No analytics, no crash reports, no third parties. Access tokens are kept encrypted, with a key in the phone's
keyring; the app lock can seal them with your PIN. **Run in the background** (Settings › Notifications)
decides whether SynapseCtrl keeps running after you close it: off, nothing of SynapseCtrl runs or starts
at login.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/SynapseCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## Not possible on Phosh

**Hide in screenshots**, **Hide in recent apps** and keeping setup, the lock
and PIN screens, creating a user, resetting a password, the Invites page and the push address out of
screenshots (apps can't hide themselves from screenshots or the app switcher there; the two switches
are still kept in settings files), hiding other apps' floating windows over confirmations (Phosh has
none), the Android share sheet for invites (the invite is shown with Copy, E-mail and a QR code instead), marking
copied passwords as sensitive for keyboards, the Android battery-optimisation rows and the ntfy app's
battery note (Linux has no per-app battery limits; SynapseCtrl keeps running in the background and
starts at login while background checks are on), the notification permission prompt and notification
channels, hiding notification text on the lock screen (that's Phosh's own setting), and the Android Keystore (tokens and keys live in the keyring instead). On
Android the ntfy app receives pushes; here SynapseCtrl subscribes to your ntfy server itself.
**Colour from wallpaper**: Phosh offers apps no wallpaper colours (Material You), so SynapseCtrl works
its tones out from the accent colour chosen in the phone's settings (libadwaita's system accent) the
same way Android does from its own colour. **The app icon** is the
Android one on its teal tile; Phosh has no themed (monochrome) icons. **The Matrix easter egg** uses
Latin, Greek and Cyrillic glyphs instead of half-width katakana, which the phone's fonts often lack.

## Development

Building from source and testing: [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

SynapseCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/SynapseCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| **SynapseCtrl** (this app) | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0-only, like SynapseCtrl. SynapseCtrl is an independent app and isn't made by or affiliated
with Element (New Vector Ltd) or The Matrix.org Foundation. Matrix and Synapse are trademarks of their
owners.
