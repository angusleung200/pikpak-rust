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
  <strong>English</strong> | <a href="README.zh-Hant.md" lang="zh-Hant">繁體中文</a> | <a href="README.zh-Hans.md" lang="zh-Hans">简体中文</a>
</p>

<p align="center">
  <strong>An unofficial PikPak desktop client</strong><br>
  Windows · macOS · Ubuntu 24.04 / 26.04<br>
  Watch a video in the sidebar while you browse other folders. Queue cloud downloads from links or torrent files.
</p>

<p align="center">
  <a href="https://angusleung200.github.io/pikpak-rust/"><strong>Website &amp; downloads</strong></a> ·
  <a href="https://angusleung200.github.io/pikpak-rust/demo.mp4">Watch the 16-second demo</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/guide.md">User guide</a> ·
  <a href="#contributing">Contribute</a>
</p>

![PikPak Rust showing folder covers and six videos, with Still Water playing in the sidebar after resuming at 0:29](docs/images/pikpak-rust.png)

*PikPak Rust resumes “Still Water” at 0:29 in this [sample library](docs/guide.md#credits). Double-click a video to open a separate window.*

## Quick start

**You only need a PikPak account and a browser to sign in.** Starting with v0.14.0, the Windows, macOS, and Ubuntu packages include the [official PikPak CLI](https://mypikpak.com/en-US/cli) and GStreamer. You can use PikPak Rust without installing the official desktop app or running any terminal commands.

### Download a package

The [download page](https://angusleung200.github.io/pikpak-rust/) suggests a package when your browser reports your system and processor. If you need to [choose a build](https://angusleung200.github.io/pikpak-rust/#downloads), select **x64** for Intel or AMD and **ARM64** for Arm. On a Mac, check **About This Mac** and choose **Apple silicon** or **Intel**.

Windows and macOS builds are experimental. The Windows executable is unsigned. The Mac app has an ad hoc signature and no Apple notarization.

| Choose your system | Install the package |
| --- | --- |
| [Windows](https://angusleung200.github.io/pikpak-rust/#pkg-windows) | Extract the entire ZIP into a new folder. Keep the DLLs and the `runtime` folder beside `pikpak-rust.exe`. |
| [macOS](https://angusleung200.github.io/pikpak-rust/#pkg-macos) | Open the DMG and drag **PikPak Rust** to **Applications**. |
| [Ubuntu 24.04 / 26.04](https://angusleung200.github.io/pikpak-rust/#pkg-ubuntu) | Open the DEB in App Center and choose **Install**. You may need an internet connection for system dependencies. On Ubuntu 26.04, use v0.17.1 or later. |

For another version or its `SHA256SUMS` file, open [GitHub Releases](https://github.com/angusleung200/pikpak-rust/releases). The [package guide](docs/guide.md#choose-a-package) lists all six filename endings.

### First launch

Choose **English**, **繁體中文** or **简体中文** from **Language** on the sign-in screen. After signing in, open **About** with the ⓘ button in the top bar. The language changes immediately and is saved on this computer.

Open **PikPak Rust**. On Windows, run `pikpak-rust.exe` from the extracted folder.

1. Choose **Sign in with PikPak**. Approve read access in your browser.
2. In **My Drive**, click the play button on a video thumbnail. The player opens beside your files.
3. To manage files, shares, or cloud downloads, open **Account** and choose **Authorize file management and cloud downloads**. Retry the action after approval.

If PikPak Rust cannot start the CLI, [check the executable path](docs/guide.md#if-the-app-cannot-start-the-cli). If a video fails to play, [check the playback components](docs/guide.md#bundled-playback-components).

### Updates

Starting with v0.16.0, choose **Update & restart** to download, verify, install, and reopen PikPak Rust. Your operating system may ask for approval. Use **Download only** to install later. [Update instructions](docs/guide.md#check-for-updates) include the one-time upgrade from older versions.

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

## Build on Ubuntu

If you installed the DEB, skip to [first launch](#first-launch).

Running a Cargo build directly still requires a [separate CLI](https://mypikpak.com/en-US/cli). The packaging scripts fetch and verify the CLI. See [packaging instructions](AGENTS.md#desktop-packages) for offline builds.

Install [Rust 1.95 or newer](https://rustup.rs/).

Clone the repository or download its source. Run the following commands in the project root.

```bash
sudo apt update
sudo apt install curl ca-certificates build-essential pkg-config python3 dpkg-dev libglib2.0-dev libfontconfig-dev \
	libxkbcommon-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
	gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
	gstreamer1.0-libav gstreamer1.0-alsa libsoup-3.0-0 glib-networking ffmpeg libnotify-bin \
	desktop-file-utils xdg-utils
cargo build --release --locked
./target/release/pikpak-rust
```

### Optional Ubuntu desktop installation

Running the binary directly leaves your desktop defaults unchanged. The installer adds **PikPak Rust** to your app menu and **makes it the default magnet link handler** for your Ubuntu account. Run it as your desktop user.

```bash
bash install.sh
```

To build a Debian package on Ubuntu amd64 or arm64, run `bash package.sh` after the release build. The script writes a `.deb` to `target/`. After installing the package, you can [set the default magnet handler](docs/guide.md#open-magnet-links-from-a-browser) yourself.

After installing the Ubuntu package, run `pikpak-rust --check-bundle` to check the bundled CLI and playback components without signing in.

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
