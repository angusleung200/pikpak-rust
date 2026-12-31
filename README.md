<h1 align="center">
  <img src="assets/pikpak.png" width="64" height="64" alt=""><br>
  PikPak Rust
</h1>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/angusleung200/pikpak-rust?color=blue" alt="MIT license"></a>
  <a href="https://github.com/angusleung200/pikpak-rust/releases/latest"><img src="https://img.shields.io/github/v/release/angusleung200/pikpak-rust?label=pikpak-rust&amp;color=blue" alt="Latest PikPak Rust release"></a>
  <a href="https://github.com/angusleung200/pikpak-rust/actions/workflows/desktop.yml?query=branch%3Amain+event%3Apush"><img src="https://img.shields.io/github/actions/workflow/status/angusleung200/pikpak-rust/desktop.yml?branch=main&amp;event=push&amp;label=CI%20%28main%29&amp;logo=github" alt="Desktop build status on main"></a>
</p>

<p align="center">
  <strong>English</strong> | <a href="README.zh-Hant.md" lang="zh-Hant">中文</a>
</p>

<p align="center">
  <strong>An unofficial PikPak desktop client</strong><br>
  Windows · macOS · Ubuntu Linux<br>
  Watch videos beside your files. Queue cloud downloads from links or torrent files.
</p>

<p align="center">
  <a href="https://angusleung200.github.io/pikpak-rust/">Website &amp; downloads</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/guide.md">User guide</a> ·
  <a href="#contributing">Contribute</a>
</p>

![PikPak Rust showing folder covers and six videos, with Still Water playing in the sidebar after resuming at 0:29](docs/images/pikpak-rust.png)

*PikPak Rust resumes “Still Water” at 0:29 in this [sample library](docs/guide.md#credits). Double-click a video to open a separate window.*

## What you can do

- **Work in several folders.** [Open tabs and search a local index](docs/guide.md#tabs-and-local-search), or [review duplicate files](docs/guide.md#duplicate-review) across folders.
- **Browse scenes.** Press **G** for the [filmstrip](docs/guide.md#filmstrip-and-playback-cache). See cached ranges and optionally adapt playback up to 1080p.
- **Find a video without its filename.** Browse folder covers or [filter by duration, resolution, and extension](docs/guide.md#find-and-sort-files).
- **Preview a scene before you jump.** Videos open at **1080p** when available. Choose **Original** in the player settings for the source file. [Timeline previews](docs/guide.md#preview-a-scene) load from the lowest usable resolution and are cached for your account. Drop an SRT or WebVTT file on the video to add subtitles.
- **Pick up where you left off.** Resume a video in **Continue watching**. Use [**Try again** after a connection drop](docs/guide.md#resume-and-play-the-next-item) to retry a jump. Play a folder in your chosen order at 0.5× to 2× speed on seekable streams.
- **Queue cloud downloads.** Paste several links or drop a `.torrent` file. Check the destination and any duplicates before you submit. Open the result from the completion notice.
- **Track local transfers.** Queue multiple files and folders in [Transfers](docs/guide.md#local-transfers), pause or resume, retry failures, and open completed downloads.
- **Organize files.** Drag to a folder or tab, copy and paste, preview batch renames and restore several deleted items. Find starred and recent files through [the local index](docs/guide.md#tabs-and-local-search).
- **Manage your drive.** Upload and download folders, restore deleted files, or [save selected items from a share](docs/guide.md#files-and-shares).

## Quick start

You need a PikPak account and the [official PikPak CLI](https://mypikpak.com/en-US/cli) on every platform.

### Download a package

Starting with 0.12.2, Windows, macOS and Ubuntu packages include a private GStreamer runtime. No separate GStreamer installation or `PATH` change is needed. The official PikPak CLI is still a separate requirement.

The [download page](https://angusleung200.github.io/pikpak-rust/) suggests a package when your browser reports your system and processor. You can also [choose a build](https://angusleung200.github.io/pikpak-rust/#downloads) or find it under **Assets** in the [latest release](https://github.com/angusleung200/pikpak-rust/releases/latest). Use `SHA256SUMS` to check your download.

| System | Intel or AMD 64-bit | ARM64 | Installation |
| --- | --- | --- | --- |
| Windows | `windows-x86_64.zip` | `windows-arm64.zip` | Extract the whole ZIP into a new folder. Keep all DLLs and the `runtime` directory alongside `pikpak-rust.exe`, then open it. |
| macOS | `macos-x86_64.dmg` | `macos-arm64.dmg` | Open the disk image and drag **PikPak Rust** to **Applications**. Choose ARM64 for Apple silicon. |
| Ubuntu 24.04 | `amd64.deb` | `arm64.deb` | Open the `.deb` in App Center and choose **Install**. App Center may need internet access for other Ubuntu dependencies. |

Windows and macOS builds are experimental. Windows packages have no publisher signature. The macOS app uses an ad hoc signature and has no Apple notarization. Install FFmpeg if you enable **Allow full temporary downloads** for streams that cannot seek.

### Build on Ubuntu

Install [Rust 1.95 or newer](https://rustup.rs/).

Clone the repository or download its source. Run the following commands in the project root.

```bash
sudo apt update
sudo apt install build-essential pkg-config python3 dpkg-dev libglib2.0-dev libfontconfig-dev \
	libxkbcommon-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
	gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
	gstreamer1.0-libav gstreamer1.0-alsa libsoup-3.0-0 glib-networking ca-certificates ffmpeg libnotify-bin \
	desktop-file-utils xdg-utils
cargo build --release --locked
./target/release/pikpak-rust
```

### First launch

1. Choose **Sign in with PikPak** and approve read access in your browser.
2. In **My Drive**, click the play button on a video thumbnail. The player opens beside the library.
3. To manage files, shares, or cloud downloads, open **Account** and choose **Authorize file management and cloud downloads**. If an action prompted you to authorize, retry it after approval.

The app uses its own CLI profile. If it cannot find `pikpak`, [set the path to the executable](docs/guide.md#cli-and-local-data).

### Optional Ubuntu desktop installation

Running the binary directly leaves your desktop defaults unchanged. The installer adds **PikPak Rust** to your app menu and **makes it the default magnet link handler** for your Ubuntu account. Run it as your desktop user.

```bash
bash install.sh
```

To build a Debian package on Ubuntu amd64 or arm64, run `bash package.sh` after the release build. The script writes a `.deb` to `target/`. After installing the package, you can [set the default magnet handler](docs/guide.md#open-magnet-links-from-a-browser) yourself.

Building from source still requires the matching GStreamer SDK. After installing the Ubuntu package, run `pikpak-rust --check-bundle` to verify the playback components without signing in. See [Bundled playback components](docs/guide.md#bundled-playback-components).

## Contributing

Fork the repository and open a pull request against `main`. Only the owner can push to this repository or merge a pull request.

For bug reports, include your operating system, processor architecture, the steps to reproduce the issue, and what you expected to happen. Remove account details, signed URLs, share passcodes, and private tracker links.

The desktop app uses Rust, Slint, and GStreamer. The local tests use a stand-in for the PikPak CLI, so you can run them without a live account.

```bash
cargo fmt --all -- --check
cargo test --locked
```

See the [repository guide](AGENTS.md) for the source layout and media integration tests. The long-GOP seek test generates its own HEVC transport stream. It needs FFmpeg with `libx265`, GStreamer’s `tsdemux`, and an HEVC decoder.

If PikPak Rust is useful to you, consider starring the repository on GitHub.

## License

The [MIT License](LICENSE) covers the original PikPak Rust source code. Third-party dependencies, the [PikPak icon and the photos in the screenshot](docs/guide.md#credits) retain their own terms.
