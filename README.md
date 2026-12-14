# SynapseCtrl for Linux phones

A native GTK4/libadwaita version of [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl), the app
that administers your self-hosted [Matrix Synapse](https://github.com/element-hq/synapse) server
through Synapse's admin API, for Linux phones (postmarketOS/Alpine, Phosh). Written in Rust, with the
Ctrl series look of the Android app. No Android runtime, no emulation, no web view. It's an admin
tool, not a chat client: for chatting, use [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) or any
other Matrix app.

## Install on your phone (postmarketOS / Alpine, aarch64)

Download `SynapseCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the
[latest release](https://github.com/VoidedKN0X/SynapseCtrl-Linux/releases/latest), then on the phone:

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring
tar xzf SynapseCtrl-Linux-*-aarch64-alpine.tar.gz && cd SynapseCtrl-Linux-*-aarch64-alpine
sh install.sh
```

## Getting started

1. Open SynapseCtrl and enter the address where Synapse answers, like `https://chat.example.org`,
   or its LAN address like `http://192.168.1.20:8008`. Without `http://`, SynapseCtrl uses HTTPS. It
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
- **Rooms**: search, filter (public, empty, large) and sort, with members, encryption, directory and
  federation tags. Each room shows its settings, state and members and has a **message browser**
  (newest first, any event in full), and offers **purge old history** (older than a number of days,
  with live progress), **make me room admin**, **block**, **quarantine all media**, **remove a local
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
  SynapseCtrl keeps running with its window closed and starts when you log in.
- **App shortcuts** (long-press the icon in the app grid): New invite, Users, Event reports.
- **Safe by design**: read-only mode per server, enforced for every request; a confirmation for every
  change; the user ID, room ID or server name typed in before deactivating, redacting, purging,
  deleting a room and deleting old local media; certificate pinning; redirects never followed;
  requests only ever go to the saved address; access tokens encrypted with a key in the keyring
  (gnome-keyring); and the **app lock** with its own PIN (600,000 rounds of PBKDF2, very obvious PINs
  refused), fingerprint unlock through fprintd, a growing wait after wrong PINs that survives
  restarts, "lock again" timing, **Confirm changes** before anything changes a server, and "Forgot
  PIN?". While locked, your tokens stay encrypted with the PIN and nothing is sent to your servers,
  unless background checks are on.
- **Back up and restore settings** to a file (the Android app's format): the privacy switches and
  the notification choices, never servers, tokens, the PIN or certificates.
- **Several servers**, and sign-in with an admin password or a pasted access token.
- **Ctrl Tonal look**, as in SynapseCtrl 1.11 for Android: every screen built from deep tones of one
  colour family (soft light ones in light mode), cards and settings lists as solid rounded blocks one
  tone above the background with icons in small tiles, the Pulse ring with active users on the
  Overview, round top-bar buttons, and the floating pill tab bar (see-through in the bar tone over a blur of what scrolls under
  it; the selected tab on a soft accent pill with its name). Dark and light follow Phosh's dark-style setting
  or your choice (System, Light, Dark, Pure black). **Colour from wallpaper** (on by default) takes the
  tones from the phone's accent colour, otherwise from SynapseCtrl's teal; **Reduce transparency** makes
  the tab bar solid. Switches tick through feedbackd. System fonts only (the phone's monospace font for
  IDs and numbers). A tablet layout, and English, Dutch, French and German following the phone's
  language.
- **A hidden easter egg**: open the user @neo and the screen briefly turns into the Matrix.

### Push through ntfy

Synapse can't push anything itself, so a push is only a wake-up call. Under Settings › Notifications,
turn on **Check in the background** and **Check when ntfy pushes**, and enter your ntfy server.
SynapseCtrl makes its own secret topic, listens on it, and shows the **push address** (treat it like
a password). Let something on your network post to it, like a cron job:
`*/5 * * * * curl -fsS -d check 'https://ntfy.example.com/upAbC123?up=1' >/dev/null`. Every push
makes SynapseCtrl check your servers at once, at most once a minute; what the message says is ignored.

## Build

```sh
scripts/make-sysroot.sh                          # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                 # cross-build for the phone
PHONE=user@172.16.42.1 scripts/install-phone.sh  # build and install into the phone's ~/.local
scripts/make-release.sh                          # the release tarball
cargo build && cargo test                        # quick check on a computer
```

For checking screens on a phone, `SYNAPSECTRL_TEST=1` runs an instance with its own app id
(`com.vknxworks.SynapseCtrl.Test`) and its own keyring items, next to your real one; with temporary
`XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME` it touches none of your data. `SYNAPSECTRL_TAB`
(`overview`, `users`, `rooms`, `media`, `reports`) and `SYNAPSECTRL_PAGE` (`you`, `settings`,
`user/@a:b`, …) open a screen, and `SYNAPSECTRL_TEST_SETUP="address,user,password"` with
`SYNAPSECTRL_TEST_TRUST=<SHA-256 fingerprint as hex, no colons>` signs in to a test server. `scripts/make-icon.py` makes
the app icon from the Android launcher icon. `SYNAPSECTRL_TEST_FRAMES=<seconds>` scrolls the open tab's list for 4 s after that many seconds and prints the frame times; `CTRL_BLUR=0` turns the blur off and `CTRL_BLUR_RADIUS=<px>` changes its radius (15 by default).

`cargo test live -- --ignored --test-threads 1` runs every admin API call against a test server named
in `SYNAPSE_TEST_URL` (with `SYNAPSE_TEST_TOKEN` and, for a self-signed certificate,
`SYNAPSE_TEST_PIN`). It creates, changes and deletes data: only point it at a throwaway server.

Translations come from the Android app's strings: `python3 -I scripts/i18n.py table . <SynapseCtrl>/app/src/main/res`
(with `data/i18n/manual-*.json` for the Linux-only wording).

## License

GPL-3.0-only, like SynapseCtrl. SynapseCtrl is an independent app and isn't made by or affiliated
with Element (New Vector Ltd) or The Matrix.org Foundation. Matrix and Synapse are trademarks of their
owners.

Not possible on Phosh: **Hide in screenshots**, **Hide in recent apps** and keeping setup, the lock
and PIN screens, creating a user, resetting a password, the Invites page and the push address out of
screenshots (apps can't hide themselves from screenshots or the app switcher there; the two switches
are still kept in settings files), hiding other apps' floating windows over confirmations (Phosh has
none), the Android share sheet for invites (the invite is shown with Copy and E-mail instead), marking
copied passwords as sensitive for keyboards, the Android battery-optimisation rows and the ntfy app's
battery note (Linux has no per-app battery limits; SynapseCtrl keeps running in the background and
starts at login while background checks are on), the notification permission prompt and notification
channels, hiding notification text on the lock screen (that's Phosh's own setting), confirming
"Forgot PIN?" with the phone's screen lock (no such prompt for apps; with a fingerprint enrolled it
asks for that), and the Android Keystore/StrongBox (tokens and keys live in the keyring instead). On
Android the ntfy app receives pushes; here SynapseCtrl subscribes to your ntfy server itself.
**Colour from wallpaper**: Phosh offers apps no wallpaper colours (Material You), so SynapseCtrl works
its tones out from the accent colour chosen in the phone's settings (libadwaita's system accent) the
same way Android does from its own colour. **The Pulse ring's
glow** is drawn as soft wide strokes, as GTK has no blur for drawn shapes. **The app icon** is the
Android one on its teal tile; Phosh has no themed (monochrome) icons. **The Matrix easter egg** uses
Latin, Greek and Cyrillic glyphs instead of half-width katakana, which the phone's fonts often lack.
