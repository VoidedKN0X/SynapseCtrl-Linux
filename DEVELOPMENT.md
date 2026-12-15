# SynapseCtrl for Linux phones: development

Building, testing and the test hooks. What the app does and how to install it: [README.md](README.md).

## Build

```sh
scripts/make-sysroot.sh                          # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                 # cross-build for the phone
PHONE=user@172.16.42.1 scripts/install-phone.sh  # build and install into the phone's ~/.local
scripts/make-release.sh                          # the release tarball
cargo build && cargo test                        # quick check on a computer
```

`cargo test live -- --ignored --test-threads 1` runs every admin API call against a test server named
in `SYNAPSE_TEST_URL` (with `SYNAPSE_TEST_TOKEN` and, for a self-signed certificate,
`SYNAPSE_TEST_PIN`). It creates, changes and deletes data: only point it at a throwaway server.

Translations come from the Android app's strings: `python3 -I scripts/i18n.py table . <SynapseCtrl>/app/src/main/res`
(with `data/i18n/manual-*.json` for the Linux-only wording).

## Test hooks

Test and debug hooks exist only in builds with the `testhooks` cargo feature, which is off by default
and never used by `scripts/build-phone.sh --release` or `scripts/make-release.sh`:
`scripts/build-phone.sh --profile phonetest --features testhooks`, `cargo test --features testhooks`.
Release binaries contain none of them.

For checking screens on a phone, `SYNAPSECTRL_TEST=1` runs an instance with its own app id
(`com.vknxworks.SynapseCtrl.Test`) and its own keyring items, next to your real one; with temporary
`XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME` it touches none of your data. `SYNAPSECTRL_TAB`
(`overview`, `users`, `rooms`, `media`, `reports`) and `SYNAPSECTRL_PAGE` (`you`, `settings`,
`user/@a:b`, …) open a screen, and `SYNAPSECTRL_TEST_SETUP="address,user,password"` with
`SYNAPSECTRL_TEST_TRUST=<SHA-256 fingerprint as hex, no colons>` signs in to a test server. `scripts/make-icon.py` makes
the app icon from the Android launcher icon. `SYNAPSECTRL_TEST_FRAMES=<seconds>` scrolls the open tab's list for 4 s after that many seconds and prints the frame times; `CTRL_BLUR=0` turns the blur off and `CTRL_BLUR_RADIUS=<dp>` changes its radius (44 dp, as on Android).
