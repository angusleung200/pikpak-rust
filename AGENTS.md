# Working on PikPak Rust

PikPak Rust is an unofficial desktop client for Ubuntu, macOS, and Windows. The Rust binary uses Slint for the UI, GStreamer for media, and the official `pikpak` executable for account and drive operations.

## Find the code

| Change | Start here |
| --- | --- |
| Startup and forwarding links to the running window | [main.rs](src/main.rs), [instance.rs](src/instance.rs), [instance_windows.rs](src/instance_windows.rs) |
| Desktop language selection and translations | [i18n.rs](src/i18n.rs), [translation catalogs](i18n/), [build.rs](build.rs), [workspace.rs](src/workspace.rs) |
| Private files and exclusive download publication | [platform.rs](src/platform.rs) |
| CLI execution, sign-in, listings, and media URLs | [cloud.rs](src/cloud.rs) |
| First launch, CLI selection, and version checks | [setup.rs](src/workspace/setup.rs), [updates.rs](src/workspace/updates.rs), [workspace.slint](ui/workspace.slint) |
| In-app downloads and Windows ZIP extraction | [package.rs](src/workspace/updates/package.rs), [portable.rs](src/workspace/updates/portable.rs), [release.mjs](website/release.mjs) |
| Automatic installation, recovery and restart | [install.rs](src/workspace/updates/install.rs), [platform installers](src/workspace/updates/install), [Windows worker](packaging/windows-update.rs) |
| Drive operations, transfers, tasks, and shares | [operations.rs](src/operations.rs), [operations/extras.rs](src/operations/extras.rs) |
| Local torrent parsing | [torrent.rs](src/torrent.rs) |
| Navigation, selection, and UI callbacks | [workspace.rs](src/workspace.rs), [ui/workspace.slint](ui/workspace.slint), [ui/gallery.slint](ui/gallery.slint) |
| Filters, pins, and resume history | [workspace/library.rs](src/workspace/library.rs) |
| File and task dialogs | [workspace/manage.rs](src/workspace/manage.rs), [workspace/manage/extras.rs](src/workspace/manage/extras.rs), [ui/manage.slint](ui/manage.slint) |
| Player windows, queues, and controls | [workspace/playback.rs](src/workspace/playback.rs), [ui/player.slint](ui/player.slint) |
| Playback, subtitles, and quality changes | [media.rs](src/media.rs), [media/captions.rs](src/media/captions.rs), [media/quality.rs](src/media/quality.rs) |
| Timeline previews | [workspace/timeline.rs](src/workspace/timeline.rs), [media/preview.rs](src/media/preview.rs) |
| Library thumbnails, folder covers, and disk cache | [thumbnails.rs](src/thumbnails.rs) |
| Desktop packages and official CLI | [pikpak_cli.py](packaging/pikpak_cli.py), [pinned checksums](packaging/pikpak-cli.json), [runtime.rs](src/runtime.rs) |
| Website and download buttons | [page.mjs](website/page.mjs), [platform.mjs](website/public/platform.mjs), [release.mjs](website/release.mjs) |

## Preserve the existing behavior

- Edit the Slint components in `ui/`. [build.rs](build.rs) compiles `ui/workspace.slint` and its imports. Keep generated files and packages under `target/` out of commits.
- Keep blocking CLI calls, media decoding, and network requests off the UI thread. Check request IDs or generations before applying results after navigation, logout, or a change of media.
- Use `Cloud` for CLI calls. Keep the app's isolated profile, argument boundaries, and error filtering. Start with read access. A permission error must leave the user in control of authorization and retry.
- A magnet link or dropped torrent opens a review form. Submit a cloud task only after confirmation. Preserve upload symlink checks and the download logic that protects existing files.
- Keep the `pikpak-media-rust` profile and cache paths compatible with existing installations. Preserve account isolation and the file revision check when restoring playback.
- Use synthetic data in tests, logs, and screenshots. Keep credentials, signed media URLs, share passcodes, private trackers, and personal file listings out of the repository.

## Build and verify

See [Ubuntu build prerequisites](README.md#build-on-ubuntu). On Windows and macOS, building from source also requires the matching GStreamer development files. The workflow installs and verifies each SDK. Check [Cargo.toml](Cargo.toml) for the Rust minimum and the matching `slint` and `slint-build` versions. Run commands from the repository root.

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Keep regression tests beside the implementation in `#[cfg(test)]` modules. CLI tests use [tests/fixtures/pikpak.sh](tests/fixtures/pikpak.sh) with temporary replies. They need no live account.

For the ignored media tests, serve a 12-second video over local HTTPS with byte-range support. Use four seconds each of red, bright green, and blue, in that order. Set `PIKPAK_TEST_FIXTURE_URL` to the video URL. If the server uses a private test CA, set `SSL_CERT_FILE` to its PEM file. Install FFmpeg with `libx264` and `libx265`, GStreamer's MPEG-TS demuxer, and an HEVC decoder. On Linux, run the suite on a private D-Bus session for the system tray test.

```bash
PIKPAK_TEST_PRIVATE_DBUS=1 dbus-run-session -- cargo test --locked -- --include-ignored
```

For UI changes, run `cargo run --locked` on a graphical desktop. Check the affected flow in both a wide and a narrow window. For an isolated session, set `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` to temporary absolute paths and `PIKPAK_MEDIA_CLI` to a test executable. The Bash fixture needs prepared responses.

The [desktop workflow](.github/workflows/desktop.yml) tests native x86-64 and ARM64 binaries on Ubuntu, macOS, and Windows. Keep pull request jobs read-only. The `--check-runtime` flag checks GStreamer without opening a profile.

Edit the app icon in [assets/pikpak.svg](assets/pikpak.svg). Run `bash packaging/icons.sh` with `rsvg-convert` and FFmpeg to regenerate the two PNGs and the Windows ICO.

English is the default for user documentation. Keep [README.md](README.md), [README.zh-Hant.md](README.zh-Hant.md), and [README.zh-Hans.md](README.zh-Hans.md) in sync. Update the [English](docs/guide.md), [Traditional Chinese](docs/guide.zh-Hant.md), and [Simplified Chinese](docs/guide.zh-Hans.md) guides together. Keep UI labels as they appear in the app and check all language links after renaming a file or heading.

Use `@tr("...")` for Slint interface text and `tr!("...")` for Rust messages. Keep the English source and placeholders in both `i18n/zh-Hant/LC_MESSAGES/pikpak-rust.po` and `i18n/zh-Hans/LC_MESSAGES/pikpak-rust.po`. Translate display labels only. Keep file and folder names, CLI arguments, state codes and user content intact. Check language switching before sign-in and in **About**, then restart with the same disposable profile.

## Desktop packages

Run `python3 -B tests/test_bundle.py` and `cargo build --release --locked`. On Ubuntu amd64 or arm64, run `bash package.sh`. [install.sh](install.sh) writes to the user's desktop and changes the default magnet handler. Use a disposable desktop profile when testing it.

For public Ubuntu packages run `bash packaging/ubuntu-release.sh` on the matching Ubuntu 24.04 architecture with Docker available. It bundles the two native playback runtimes and tests the same DEB in clean 24.04 and 26.04 containers. Keep the `base-files` version boundary in [launch.sh](launch.sh) and [bundle.py](packaging/bundle.py) in sync. Use `bash package.sh` alone for a native package for the build host.

The packagers use curl to fetch the official CLI from PikPak. For an offline build, set `PIKPAK_CLI_SOURCE_DIR` to a directory containing the original files named in [pikpak-cli.json](packaging/pikpak-cli.json). Both paths verify SHA-256 before installation. When updating the pin, check all six entries against the matching official release's `checksums.txt`. Keep downloaded binaries out of Git.

Run the packaged executable with `--check-bundle`. This checks GStreamer and runs the packaged CLI with an empty temporary profile. The CLI stays in `runtime/bin` on Windows and Ubuntu, or in `Contents/Helpers` on macOS. Each package includes `PIKPAK-CLI.txt` with the original download URL and checksum. The project's MIT license covers its own code. The official CLI retains its [vendor terms](https://mypikpak.com/en-US/policy/user-agreement).

For update tests, use a disposable installation and profile. Run the candidate with `--check-update-bundle X.Y.Z` before replacement. Exercise both **Download only** and **Update & restart**. Check the new process, the original launch path, and the preserved profile. Verify that cancellation, a modified package, or an unfinished transfer leaves the old app running. The Windows packaging job tests the standalone worker and the macOS job tests a swap and rollback with the generated DMG.

## Preview the website

Keep `latest.json` under 1 KiB for older clients. The desktop app builds its own URLs for the six supported packages and checks each download against the size and SHA-256 in this feed. Update [the release mapping](website/release.mjs) and [the desktop mapping](src/workspace/updates/package.rs) together when changing filenames. After a release, check the public feed against the release assets.

The [Pages workflow](.github/workflows/pages.yml) builds all three languages, `sitemap.xml`, and the desktop update feed at `latest.json` from the latest stable release. The build needs all six desktop packages and `SHA256SUMS`. To preview the site locally, run these commands from the repository root.

```bash
node --test website/test.mjs
curl -fsSL https://api.github.com/repos/angusleung200/pikpak-rust/releases/latest | node website/build.mjs
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/pages
```

Open `http://127.0.0.1:8000/` and switch between **English**, **繁體中文**, and **简体中文**. Check the download buttons and each page's guide link. The READMEs link to `#pkg-windows`, `#pkg-macos`, and `#pkg-ubuntu`. Keep the public IndexNow verification file under `website/public/` so search engines can verify submissions for this project.
