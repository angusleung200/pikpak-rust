<h1 align="center">
  <img src="assets/pikpak.png" width="64" height="64" alt=""><br>
  PikPak Rust
</h1>

<p align="center">
  <strong>English</strong> | <a href="README.zh-Hant.md" lang="zh-Hant">中文</a>
</p>

<p align="center">
  <strong>An unofficial PikPak desktop client</strong><br>
  Windows · macOS · Ubuntu Linux<br>
  Watch videos beside your files. Queue cloud downloads from links or torrent files.
</p>

<p align="center">
  <a href="#download-a-package">Downloads</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/guide.md">User guide</a> ·
  <a href="#contributing">Contribute</a>
</p>

![PikPak Rust showing folder covers and six videos, with Still Water playing in the sidebar after resuming at 0:29](docs/images/pikpak-rust.png)

*PikPak Rust resumes “Still Water” at 0:29 in this [sample library](docs/guide.md#credits). Double-click a video to open a separate window.*

## What you can do

- **Find a video without its filename.** Browse folder covers or [filter by duration, resolution, and extension](docs/guide.md#find-and-sort-files).
- **Preview a scene before you jump.** Hover over the timeline to see a frame. Drop an SRT or WebVTT file on the video to add subtitles.
- **Pick up where you left off.** Resume a video in **Continue watching**. Play a folder in your chosen order at 0.5× to 2× speed.
- **Queue cloud downloads.** Paste several links or drop a `.torrent` file. Check the destination and any duplicates before you submit. Open the result from the completion notice.
- **Manage your drive.** Upload and download folders, restore deleted files, or [save selected items from a share](docs/guide.md#files-and-shares).

## Quick start

You need a PikPak account and the [official PikPak CLI](https://mypikpak.com/en-US/cli) on every platform.

### Download a package

Sign in to GitHub, open [Desktop builds](https://github.com/angusleung200/pikpak-rust/actions/workflows/desktop.yml?query=branch%3Amain), and select a successful run on `main`. Under **Artifacts**, choose your operating system and processor. Packages are available for 14 days.

| System | Intel or AMD 64-bit | ARM64 | Installation |
| --- | --- | --- | --- |
| Windows | `windows-x86_64.zip` | `windows-arm64.zip` | Install the matching [MSVC GStreamer runtime](https://gstreamer.freedesktop.org/download/#windows). Add its `bin` directory to `PATH`, extract the ZIP, and open `pikpak-rust.exe`. |
| macOS | `macos-x86_64.dmg` | `macos-arm64.dmg` | Install the [universal GStreamer runtime](https://gstreamer.freedesktop.org/download/#macos). Open the disk image and drag **PikPak Rust** to **Applications**. Choose ARM64 for Apple silicon. |
| Ubuntu 24.04 | `amd64.deb` | `arm64.deb` | Open the `.deb` in App Center and choose **Install**. |

Windows and macOS builds are experimental. Windows packages have no publisher signature. The macOS app uses an ad hoc signature and has no Apple notarization. Install FFmpeg for the optional **Prepare copy** feature.

### Build on Ubuntu

Install [Rust 1.95 or newer](https://rustup.rs/).

Clone the repository or download its source. Run the following commands in the project root.

```bash
sudo apt update
sudo apt install build-essential pkg-config libglib2.0-dev libfontconfig-dev \
	libxkbcommon-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
	gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
	gstreamer1.0-libav glib-networking ca-certificates ffmpeg libnotify-bin \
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

## Contributing

Fork the repository and open a pull request against `main`. Only the owner can push to this repository or merge a pull request.

For bug reports, include your operating system, processor architecture, the steps to reproduce the issue, and what you expected to happen. Remove account details, signed URLs, share passcodes, and private tracker links.

The desktop app uses Rust, Slint, and GStreamer. The local tests use a stand-in for the PikPak CLI, so you can run them without a live account.

```bash
cargo fmt --all -- --check
cargo test --locked
```

See the [repository guide](AGENTS.md) for the source layout and media integration tests.

If PikPak Rust is useful to you, consider starring the repository on GitHub.

## License

The [MIT License](LICENSE) covers the original PikPak Rust source code. Third-party dependencies, the [PikPak icon and the photos in the screenshot](docs/guide.md#credits) retain their own terms.
