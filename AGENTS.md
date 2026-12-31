# Working on PikPak Rust

PikPak Rust is an unofficial desktop client for Ubuntu, macOS, and Windows. The Rust binary uses Slint for the UI, GStreamer for media, and the official `pikpak` executable for account and drive operations.

## Find the code

| Change | Start here |
| --- | --- |
| Startup and forwarding links to the running window | [main.rs](src/main.rs), [instance.rs](src/instance.rs), [instance_windows.rs](src/instance_windows.rs) |
| Private files and exclusive download publication | [platform.rs](src/platform.rs) |
| CLI execution, sign-in, listings, and media URLs | [cloud.rs](src/cloud.rs) |
| Drive operations, transfers, tasks, and shares | [operations.rs](src/operations.rs), [operations/extras.rs](src/operations/extras.rs) |
| Local torrent parsing | [torrent.rs](src/torrent.rs) |
| Navigation, selection, and UI callbacks | [workspace.rs](src/workspace.rs), [ui/workspace.slint](ui/workspace.slint), [ui/gallery.slint](ui/gallery.slint) |
| Filters, pins, and resume history | [workspace/library.rs](src/workspace/library.rs) |
| File and task dialogs | [workspace/manage.rs](src/workspace/manage.rs), [workspace/manage/extras.rs](src/workspace/manage/extras.rs), [ui/manage.slint](ui/manage.slint) |
| Player windows, queues, and controls | [workspace/playback.rs](src/workspace/playback.rs), [ui/player.slint](ui/player.slint) |
| Playback, subtitles, and quality changes | [media.rs](src/media.rs), [media/captions.rs](src/media/captions.rs), [media/quality.rs](src/media/quality.rs) |
| Timeline previews | [workspace/timeline.rs](src/workspace/timeline.rs), [media/preview.rs](src/media/preview.rs) |
| Library thumbnails, folder covers, and disk cache | [thumbnails.rs](src/thumbnails.rs) |
| Bilingual website and download buttons | [page.mjs](website/page.mjs), [platform.mjs](website/public/platform.mjs), [release.mjs](website/release.mjs) |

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

For the ignored media tests, serve a 12-second video over local HTTPS with byte-range support. Use four seconds each of red, bright green, and blue, in that order. Set `PIKPAK_TEST_FIXTURE_URL` to the video URL. If the server uses a private test CA, set `SSL_CERT_FILE` to its PEM file. The keyframe test also needs FFmpeg with `libx264`.

```bash
cargo test --locked -- --include-ignored
```

For UI changes, run `cargo run --locked` on a graphical desktop. Check the affected flow in both a wide and a narrow window. For an isolated session, set `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` to temporary absolute paths and `PIKPAK_MEDIA_CLI` to a test executable. The Bash fixture needs prepared responses.

The [desktop workflow](.github/workflows/desktop.yml) tests native x86-64 and ARM64 binaries on Ubuntu, macOS, and Windows. Keep pull request jobs read-only. The `--check-runtime` flag checks GStreamer without opening a profile.

Edit the app icon in [assets/pikpak.svg](assets/pikpak.svg). Run `bash packaging/icons.sh` with `rsvg-convert` and FFmpeg to regenerate the two PNGs and the Windows ICO.

For packaging changes, build with `cargo build --release --locked` and run `bash package.sh` on Ubuntu amd64 or arm64. [install.sh](install.sh) writes to the user's desktop and changes the default magnet handler. Use a disposable desktop profile when testing it.

English is the default for user documentation. Keep [README.md](README.md) and [README.zh-Hant.md](README.zh-Hant.md) in sync. Update the [English guide](docs/guide.md) and [Traditional Chinese guide](docs/guide.zh-Hant.md) together. Keep UI labels as they appear in the app and check both language links after renaming a file or heading.

## Preview the website

The [Pages workflow](.github/workflows/pages.yml) builds both languages from the latest stable release. The build needs all six desktop packages and `SHA256SUMS`. To preview the site locally, run these commands from the repository root.

```bash
node --test website/test.mjs
curl -fsSL https://api.github.com/repos/angusleung200/pikpak-rust/releases/latest | node website/build.mjs
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/pages
```

Open `http://127.0.0.1:8000/` and switch to **繁體中文**. Check the download buttons and the links between each page and its guide. The READMEs link to `#pkg-windows`, `#pkg-macos`, and `#pkg-ubuntu` in both languages.
