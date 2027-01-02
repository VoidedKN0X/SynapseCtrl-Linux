# Changelog

What changed in each release of SynapseCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/SynapseCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.SynapseCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.32 (2027-01-02)

**Fixed**

- With the phone on its side and the keyboard open there is only a low strip left for the app. The field you type in now stays in sight there in more cases, also with very large text
- When an ntfy server sends the app on to another server, that one is no longer told the address the app came from
- A newer library for the connection with the phone's keyring, where the app keeps its keys

Tested on a PC with the phone's system and a made-up server: a user made admin, suspended, locked, renamed and given a new password, right and wrong rate limits; 400 starts with and without a PIN. On a Fairphone 6: the update from 1.0.31 with a PIN, the sign-in kept, a wrong and the right PIN, five starts while locked. Not tried: a real Matrix server.

## v1.0.31 (2027-01-01)

**Registration tokens**
- Changing only how many sign-ups an expired token allows was refused, because its old end date was sent along. Now only what you changed is sent
- The chosen end ("No end date") is always in view, and so is the chosen one in every other row of choices

Seen on a PC with the phone's system, with a made-up server that refuses an end date in the past, as Synapse does, and what it was sent: an expired token with another number and with a new end, a token without an end, the window in German in twice the text size; 15 pages in German and French on a screen of 360 points. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: the token window

## v1.0.30 (2027-01-01)

**Rate limit**
- The rate limit window showed 0 and 0 for a user without an override, and Save sent that to the server. For Synapse 0 messages per second means no limit at all, so pressing Save without changing anything turned every limit off for that user. Now the fields are empty, the window says that the server's own limit applies, and nothing is sent unless you change something
- If you saved this window before, look at the user's page: "No rate limit" means every limit is off for them. "Back to the server default" puts the server's own limit back
- Typing 0 messages per second on purpose asks first. A burst of 0, with which a user couldn't send anything, and a number in only one of the two fields can't be saved, and the window says why
- When the limit couldn't be loaded, it can't be changed either

**Also fixed**
- Server notice: a name no user can have, or a user of another server, is marked and can't be sent
- Display name and registration tokens: Save is only available after a change

Seen on a PC with the phone's system, with a made-up server and what it was sent: the rate limit window without an override, unchanged, half filled in, with a burst of 0, with other text, with 0 after the question, back to the server default, and opened again after each; a limit that couldn't be loaded; notices to an impossible name, to a user of another server and to a right one; display name and tokens; all of it in four languages, and the rate limit window also in twice the text size; 15 pages in German and French on a screen of 360 points; 400 starts. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: the rate limit window

## v1.0.29 (2027-01-01)

**Only one connection for push notifications.** When you turn push off or enter another ntfy address, the connection to the old address is closed at once. Before, it could stay open until SynapseCtrl was ended.

**Easier to compare a certificate.** The fingerprint of a server's own certificate is shown in groups of four pairs, and a line no longer ends in the middle of one.

**A number that can't be used is marked.** The days for "Purge old history" and the number of sign-ups of a registration token are shown in red when they can't be used, and the button stays off. Before, the window closed and nothing was purged.

**Settings saved for the first time are always kept.** Rarely, a file that was read at the very moment it was first saved counted as unreadable until the next start. That was found in a test, never seen in the app.

Seen on a PC with the phone's system: push turned off and on again, and another address entered, with a made-up ntfy server that logs its connections; a wrong and a right number of days for Purge, and a wrong number of sign-ups; 15 pages in German and French on a screen of 360 points, also with larger text; starting with the app lock's file cut short, missing and damaged: SynapseCtrl stayed locked; 400 starts, half of them on one processor core and half of them with the app lock on. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: push.

## v1.0.28 (2026-12-31)

**Fixed:** **The settings page shows what was read from a file.** After "Restore settings from a file" it went on showing the choices from before until you left it; now it shows the new ones at once and stays where you were. In large text, a page that was open while the phone was on its side fits the screen again afterwards. After a window to save a file, the app could now and then close by itself; that is fixed. Tested on a PC with the phone's system and made-up data: settings saved to a file, every choice changed and the file read back, with the page compared before and after and after a restart; 400 starts with and without a PIN. On a Fairphone 6: the update from 1.0.27 with a PIN, a wrong and the right PIN. Not tried: a real server.

## v1.0.27 (2026-12-30)

**"Forgot PIN?"** now asks this phone's keyring first. When the keyring had been locked while the PIN page was up and its question was closed or not answered, the servers with their access tokens were deleted, and only then it turned out that the lock couldn't go. Now nothing is deleted until the keyring is open. (Found in tests on a PC with the phone's system.)

Tested on a PC with the phone's system and made-up data: "Forgot PIN?" refused at the phone's question, and with the keyring locked after the PIN page came: its question closed, not answered for two minutes, answered after 25 seconds, and a PIN typed meanwhile, with the app's files compared before and after; the PIN page; the pages in a window 360 px wide, in normal and larger text, in German and French; the first pages left alone for 30 seconds. On a Fairphone 6: the update from 1.0.26 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the phone's own password prompt and fingerprint reader.

## v1.0.26 (2026-12-30)

**Turning the app lock off:** a sign-in that was saved at that very moment could be saved in the locked form and be lost, so the app asked to sign in again. What is saved while the lock goes off now stays readable, and if the lock stays on after all, everything is locked up again. (Seen in ProxCtrl on a PC with the phone's system; SynapseCtrl worked the same way, but it wasn't seen there.)

**Very large text:** the hints in empty fields get smaller letters instead of being cut off. Filters and choices such as "1 week" stay on one line and move sideways. Room, user and device IDs are no longer given a hyphen that isn't part of them where they go on to the next line.

**French and German:** the tags for a public room and a deactivated user are in the singular in French, long German words break where they should, and German dates are written with their dot.

Tested on a PC with the phone's system and a made-up Synapse server: every page, light and dark, in normal and in very large text, in English, German and French, upright and on its side, and with very long names; a sign-in saved while the app lock was being turned off, and with the lock staying on; the keyring shut, refused, and opened later, with and without a PIN, and with the newer keyring service oo7, new and moved over; the PIN page with a keyboard and by touch, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6, also with the made-up server: the update from 1.0.25 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: a real Synapse server, the phone's own password prompt and fingerprint reader.

## v1.0.25 (2026-12-30)

With the phone on its side, the page for your PIN goes back to its top after a wrong PIN, so you see "Wrong PIN" or how long to wait. Before, that text stayed out of sight when you had scrolled down to the lower digits. When the phone asks for the keyring's password while the app is locked, you can type your PIN meanwhile: the page says that it waits and opens by itself once you've answered. With very large text, a server's name, the numbers on the first page, headings and a room's address stay whole. Switching the background checks no longer makes the app stand still for up to 15 seconds while the keyring is shut (seen on a PC). Until there is a first answer, the overview says "Connecting…" and not "Offline". After you said no to the keyring's question, "Retry" asks it again. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.24 with a PIN, a wrong PIN refused, PIN changed, after a restart the old one is refused and the new one opens. On a PC with the phone's system: the lock page on its side at two text sizes with wrong PINs, the wait and the right PIN, the pages in very large text, a keyring that doesn't answer, a sign-in missing from the keyring, the PIN typed while the keyring's question is up, and switching the background checks with the keyring shut. Not tried: turning the phone itself, a real finger.

## v1.0.24 (2026-12-30)

**Fixed: damaged JPEG XL pictures no longer keep the phone busy.** SynapseCtrl doesn't open JPEG XL pictures and drawings (SVG) of users and rooms any more: a damaged one could make the system's picture reader run without end. The initial stands there instead. JPEG, PNG and WebP pictures show as before.

**"E-mail et téléphone"**, the sheet with a user's addresses, fits the phone in very large text, also in French, where it was wider than the screen; the buttons stand under each other there.

Tested on a PC with the phone's system and a made-up server: damaged JPEG XL files as users' pictures; that sheet and 16 pages in German and French in very large text and with long names; the PIN page with a keyboard, upright and on its side, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6, with the same made-up server: the update from 1.0.23 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: a real Synapse server, the phone's own password prompt and fingerprint reader.

## v1.0.23 (2026-12-30)

**Fixed: long names stay on the screen.** A long name or address without spaces, of a room, a user or a server, made some pages wider than the screen in normal or very large text. Such names now go on in the next line.

**The app lock.** With a keyboard, Enter gives your PIN also when a digit button has the focus; before, it typed that digit. After "Forgot PIN?" and Cancel you can type at once. And "Forgot PIN?" erases nothing any more if you opened the app with your finger while your phone was still asking for its password.

Tested on a PC with the phone's system and a made-up server: the pages with long names in normal and very large text, the pages in German and French in very large text, the PIN page with a keyboard, the PIN page and its questions in German and French in very large text upright and on its side, "Forgot PIN?" refused, agreed to, and agreed to after the app was opened by a made-up fingerprint. On a Fairphone 6: the update from 1.0.22 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: a real Synapse server, the phone's own password prompt and fingerprint reader.

## v1.0.22 (2026-12-29)

The app icon no longer has a black patch between its dots. Nothing else changed.

## v1.0.21 (2026-12-29)

The details of a message scroll when your finger starts on the text; before, that marked the text and the rest could not be reached. A click in the text no longer moves it. With a mouse you can still mark and copy. Scrolling by finger was tested on a PC with a simulated touch screen, not yet with a real finger on the phone.

## v1.0.20 (2026-12-29)

A long text, such as a server notice, scrolls along while you type, so the line you are on stays in sight. In a low window (the phone on its side, with the keyboard open) the title, search and filters scroll along with the list, the search field stands at the top, and the field you type in comes back into sight when you turn the phone. Tested on a PC with the phone's system and a stand-in for the server, at normal and double text size; a long notice, and the update from 1.0.19 with PIN unlock, a new PIN and a restart were also checked on a Fairphone 6. A real Synapse server was not tried.

## v1.0.19 (2026-12-28)

In large text, long button texts in questions, such as "Reset password", take two lines instead of being cut off. The key your saved servers are encrypted with is now read back from the keyring before it is used, and is never written over one that is already there. A rare case in which the app wouldn't have opened is gone; it was found by reading the code and never seen in SynapseCtrl. Tested on a PC with the phone's system and on a Fairphone 6, both with a stand-in server: resetting a password in large text in German, and the update from 1.0.18 with an app PIN, a change of the PIN and a restart. A real Synapse server was not tried.

## v1.0.18 (2026-12-27)

"Load older" under the messages of a room did nothing; now it loads them. A page that can't load now says so with "Retry", instead of staying empty, and "Retry" loads the page you are on too. A token your server refuses isn't sent again by the background checks, and one notification says so. A saved token that can't be read is never sent as an empty one. If the app locks while you change your PIN or turn the lock off, that ends and nothing is changed behind it; when you leave Settings during the question for your finger, the reader is given back. At large text the bar at the bottom, titles, tags, server names and buttons fit the screen. After a change on the page of a user or a room it stays where you were, instead of jumping to the top. Tried on a PC with the phone's system, with made-up accounts and a stand-in server and fingerprint reader, in English, Dutch, German and French; on a Fairphone 6 with the same stand-ins: the update from 1.0.17 with PIN and finger, "Load older", pulling down to reload, a user's and a room's page, a refused token and signing in again, a page that can't load with "Retry", and the bar at the bottom at large text in Dutch; a real finger and real servers were not tried.

## v1.0.17 (2026-12-26)

**Fixed:** When a change went out and no answer came, SynapseCtrl no longer says that it couldn't reach the server, but that it isn't known whether it was done, so look first before you do it again. A notice to all users goes on after such a user and says at the end for how many it isn't known; a notice to one user keeps its text. When a server was signed out but couldn't be removed here, SynapseCtrl says that it is still listed and that its login has ended; that message is from the code only and wasn't seen. When the app lock came on while "Turn off app lock" was still waiting for this phone's keyring, the lock could go off anyway; now it stays on. Checked with a stand-in server on a Fairphone 6 and on a PC with the phone's system; a real Synapse server hasn't been tried.

## v1.0.16 (2026-12-26)

**Fixed:** Changing the e-mail addresses or phone numbers of an account only saves when the server gave the whole list. Before, an answer without that list counted as "none", and saving removed the account's other addresses on the server; found by reading the code. Removing a server first checks that this can be saved on the phone, and only then signs out there. When something can't be saved, for example because the phone's storage is full, SynapseCtrl says so. On the page of a user, rooms or media that couldn't be loaded no longer show as zero. Turning on "Unlock with fingerprint" asks for your PIN first. The PIN pages in Settings have a back button, and leaving one while the PIN is being checked no longer turns anything on or off afterwards. Another app can no longer bring up the page that sets a new PIN while the app lock is on; of the pages asked for while SynapseCtrl is locked, only the last one opens after unlocking. The new lines for rooms and media that couldn't be loaded are from the code only and weren't seen on the phone. Checked with a stand-in server and a stand-in fingerprint reader on the phone; a real Synapse server and a real finger haven't been tried.

## v1.0.15 (2026-12-25)

**Fixed:** tapping "Suspend" on the page of a user froze SynapseCtrl; seen in 1.0.14. From the code, "Server admin", "Shadow-ban", "Lock account" and "Block room" did the same. All five now ask first, send the change once, and show what the server says. A damaged settings or server file no longer counts as an empty one: SynapseCtrl says what it couldn't read and keeps that file. The app lock stays on when its file is damaged, and so do read-only mode and, with the app lock on, "Confirm changes". Adding, changing or removing a server and read-only mode say so when they couldn't be saved. Saving settings to a file no longer cuts an older file short when the phone is full. The PIN keys stay in place when the message above them changes. **New:** short vibrations in the same places as on Android; they follow the phone's feedback setting. Checked on a Fairphone 6 with test servers; nobody has felt the vibrations yet.

## v1.0.14 (2026-12-24)

**Fixed:** Turning off the app lock while your phone's keyring doesn't answer now leaves the lock on and says so. Before, SynapseCtrl could come back locked with no PIN that opened it, and you had to add your servers again. A keyring that doesn't answer no longer counts as a wrong PIN either. After wrong PINs, a wait that is over no longer starts again when you open SynapseCtrl again.

## v1.0.13 (2026-12-24)

The app now rests while it is locked: about 0.1 instead of 2 wake-ups a second (measured three times on a Fairphone 6). Pull down to refresh also works on a short or empty list, such as Reports.

## v1.0.12 (2026-12-23)

The users ring keeps its place when the overview refreshes; the fingerprint text says what really checks it on a Linux phone.

## v1.0.11 (2026-12-23)

Forgot PIN? now removes your servers and logins before the app lock goes off, and finishes a reset that was interrupted. Everything fits with large text, and a tap is no longer lost when the page refreshes at that moment.

## v1.0.10 (2026-12-22)

While the health checks wait for an answer, the Overview uses less processor time, and a check that gets no answer is given up after 8 seconds. Network errors are said in plain words.

## v1.0.9 (2026-12-22)

**New:** Rooms has a "Database" filter (the rooms that take the most space in the server's database); a room's page offers "Clear loose ends" when a room has become slow; an invite can be shown as a QR code. Tapping the tab you are on scrolls back to the top; messages at the bottom wrap instead of being cut off; connection problems in the health checks are explained in plain words.

## v1.0.8 (2026-12-18)

The app lock is harder to get around: it stays on when its settings file is removed, the wait after wrong PINs survives a restart, the app locks when the phone's screen locks, and Forgot PIN asks for the phone's password first. Messages appear above the tab bar. Passwords and invite texts the app copies are cleared from the clipboard after a minute.

## v1.0.7 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.6 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.5 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.4 (2026-12-14)

Can hand its notifications to NtfyCtrl, the shared ntfy service: one small background process for all Ctrl apps instead of each app staying resident. Notifications look exactly the same. Without NtfyCtrl the app works on its own as before.

## v1.0.3 (2026-12-14)

Screens line up with the Android app: content and top bars 20 px from both edges, no doubled top bar padding.

## v1.0.2 (2026-12-14)

The Ctrl Tonal look of the Android app: colours from one tone (colour from the system accent by default), floating tab bar, new hero, cards, switches and top bars, new app icon, system fonts.

## v1.0.1 (2026-12-14)

Connection banner no longer makes the window too wide in Dutch; a 404 now shows Synapse's own reason (for example when there is no history old enough to purge).

## v1.0.0 (2026-12-13)

First release.
