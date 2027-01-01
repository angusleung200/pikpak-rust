# PikPak Rust user guide

**English** | [繁體中文](guide.zh-Hant.md) | [简体中文](guide.zh-Hans.md)

[Downloads](https://angusleung200.github.io/pikpak-rust/#downloads) · [Quick start](../README.md#quick-start) · [Player controls](#player-controls) · [Cloud downloads](#cloud-downloads) · [Files and shares](#files-and-shares)

## Choose a package

On the computer where you plan to install PikPak Rust, open the [project website](https://angusleung200.github.io/pikpak-rust/). Check the system and processor shown by the download button. If the browser cannot identify the processor, choose it yourself.

On a phone or a different computer, use [All downloads](https://angusleung200.github.io/pikpak-rust/#downloads). Match the package to the computer that will run the app. For Linux, check that you use Ubuntu 24.04 or 26.04. The website detects Linux but cannot confirm the distribution or version.

If you download from [GitHub Releases](https://github.com/angusleung200/pikpak-rust/releases), look under **Assets** for a filename ending in the text below.

| System | x64 (Intel or AMD) | ARM64 (including Apple silicon) |
| --- | --- | --- |
| Windows | `windows-x86_64.zip` | `windows-arm64.zip` |
| macOS | `macos-x86_64.dmg` | `macos-arm64.dmg` |
| Ubuntu 24.04 / 26.04 | `amd64.deb` | `arm64.deb` |

**Installing on Ubuntu 26.04.** Download v0.17.1 or later. Each processor has one DEB for both Ubuntu releases. If an older file reports missing libraries such as `libavcodec60`, download the new DEB instead of changing your system libraries. If you already use the per-user installation, choose **About → Check for updates → Update & restart** to keep the existing launcher.

To check your download, compare its SHA-256 hash with the line for that filename in `SHA256SUMS` from the same release. Follow the [installation and sign-in steps](../README.md#quick-start).

## Change the app language

PikPak Rust opens in English by default. On the sign-in screen, use **Language** in the upper right. After signing in, select the ⓘ button in the top bar to open **About**. Choose **English**, **繁體中文** or **简体中文**. You can switch while browsing or playing a video.

The setting is saved locally in `view.json`. Changing it keeps filenames, search text and subtitle content intact. If you see squares instead of Chinese characters on Ubuntu, install the `fonts-noto-cjk` package.

## Check for updates

**First upgrade from an older release.** On v0.15.0, choose **Download update** and complete the existing installer steps once. On v0.14.0 or earlier, [download the current package](https://angusleung200.github.io/pikpak-rust/). Automatic installation starts with the next update after you install v0.16.0.

1. Finish your transfers and save your work. Select **Update & restart** in the banner, or open **About** and select **Check for updates**.
2. PikPak Rust downloads the package for your system, checks its size and SHA-256, and tests the new application before switching versions. You can select **Cancel download** during the download. **Hide progress** keeps the update and restart scheduled.
3. Approve any system prompt. After installation the app closes and reopens in the same location with your existing profile.

To wait, choose **Later** or **Download only**. With **Download only**, you can keep browsing with **Run in background**. Choose **Install & restart** when ready. If a transfer or file operation is still active, finish it first and retry. **Show in folder** opens the saved download. **View release** opens the release notes.

| System | What to expect |
| --- | --- |
| Windows | Extract the original ZIP to a writable folder. The updater waits for the old process to exit, replaces the managed files, and relaunches `pikpak-rust.exe`. The previous files remain in the update folder under `previous`. |
| macOS | Start the installed app in a writable Applications folder. The updater mounts the DMG, verifies the app, and swaps the bundles. If the system blocks installation, use the downloaded DMG. |
| Ubuntu 24.04 / 26.04 | A DEB installation asks for system authorization through polkit. A local installation made with `install.sh` updates in your user directory. |

At startup, PikPak Rust checks the [release metadata](https://angusleung200.github.io/pikpak-rust/latest.json) at most once every 24 hours. Clear **Check on startup, once per day** for manual checks only. Checking alone never installs an update. These requests contain no PikPak account or file data.

## Browse your drive

Click a file to see its details. Use the play or view button on a thumbnail to open media in the sidebar. Double-click a file or press **Enter** to open a separate window. Starting another video or audio file pauses the previous player. For other file types, the details include a download button.

In the folder tree, click a folder without subfolders to open it. Click a parent folder to expand or collapse it. Double-click the parent or press **Enter** to open it. The arrow changes only the tree. Right-click a folder and choose **Pin folder** to add a shortcut.

Drag either divider to resize the panels. Double-click a divider to reset its width. Use the panel buttons to hide the folder tree or the details. In a narrow window, the preview covers the library. Choose **Library** to return.

The app remembers window size and, where the desktop permits, position. Wayland can choose the position itself. On Linux, use the down arrow near **Account** to hide the main window while transfers run. This works with a StatusNotifier/AppIndicator tray host. If the host disappears, the window reopens. The regular close button still exits when work is finished.

### Tabs and local search

Use **+** or **Ctrl+T** for a new My Drive tab. Right-click a folder and choose **Open folder in new tab** to leave the current location in place. Each tab keeps its own Back history, search, selection and scroll position. Use **Ctrl+Tab** and **Ctrl+Shift+Tab** to cycle, and **Ctrl+W**, the close button or middle-click to close a tab. The last tab stays open.

If you move a folder or send it to the recycle bin, tabs showing that folder or a known subfolder return to **My Drive**. A tab that needs a fresh listing waits for it before showing files. If loading fails, use **Refresh folder** to retry. Changes in unrelated folders leave your selection and Back history intact.

Click the star in an active folder tab to reopen that folder on startup. Click the star again to remove it from startup. Closing a tab only closes it for this session. Startup folders are account-specific and load on selection.

1. Choose **Local search** above the gallery or press **Ctrl+Shift+F**. In a narrow window, use the magnifying glass in the tab bar.
2. Choose **Build index**. A background scan reads names, folder relationships, metadata and content hashes across the pages of My Drive. It uses listing requests and does not retrieve file contents. Closing the panel leaves the scan running.
3. Type part of a file or folder name. All space-separated terms must occur in the name. Results come from the last completed index in pages of 64. Choose **Show in folder** or **Open folder** for a live view of that location.
4. After changes, choose **Refresh index**. Cancelled or failed scans keep the previous snapshot. The index lives on this device until sign-out. It does not synchronize between computers.

**Starred files** and **Recently added** open from the sidebar or the local library. Build or refresh the index before using them. Filter by name and use **Show in folder** to reach the live entry. **Recently added** uses the creation date reported by PikPak. Files without a valid date are counted separately. Older indexes need a refresh to include dates.

### Duplicate review

Choose **Duplicates** in the tab bar. The two-panel icon opens it in a narrow window. Build the index first if needed. Files must share a nonempty PikPak content hash and the same positive byte count. Missing or unusable metadata and zero-length items are excluded. No local content comparison is performed.

Groups are ordered by estimated extra size, counting all but one copy. This figure is an estimate and does not guarantee quota savings. Filtering by a file name shows all copies in matching groups, including differently named ones. Use **Show in folder** to review a file. The scan does not move or delete anything.

### Find and sort files

Press **Ctrl+F** to search by name. The filter button opens **Search & filter**. Choose **Apply filters** to use your changes. Press **Esc** or click outside the panel to discard them. **Reset** clears the draft filters and keeps the name.

- To search a folder and its descendants, enter a name and select **Search names in this folder and subfolders**.
- To find long videos in the current folder, leave the name blank. Choose **Videos**, **20+ minutes**, and **1080p or higher**. Enter `mp4, mkv` to limit the extensions, then choose **Apply filters**.
- Files without duration or resolution data cannot meet a minimum for that field. If results are missing, remove that minimum.

Sort by **Name**, **Modified**, **Size**, or **Type**. The adjacent arrow reverses the order. In list view, click a column heading to sort. Folders stay first as more pages load. The app remembers your view, sort order, and panel widths.

| Library shortcut | Action |
| --- | --- |
| Arrow keys, **Home**, **End** | Move the selection |
| **Alt+Left** or mouse **Back** | Return to the previous location and scroll position |
| **Ctrl+click**, **Shift+click** | Toggle one item or select a range |
| **Shift+F10** | Open the selection's context menu |
| **Ctrl+Shift+N** | Create a folder |
| **Ctrl+C**, **Ctrl+X**, **Ctrl+V** | Copy or cut a selection, then review it in the destination folder |
| **F2** | Rename one item or preview a batch rename |
| **Delete** | Review the selection before moving it to the recycle bin |

### How thumbnails work

Videos and folder covers load as they come into view. The app checks the disk cache separately and cancels obsolete preview requests as you scroll.

Video cards use a frame between 45% and 55% of the video's duration. For longer videos, the app tries a nearby keyframe first and then a more precise seek. If both attempts fail, the card keeps its placeholder.

The gold tab marks a folder. The app checks all pages for the largest video. If the folder has no direct videos, it checks up to two descendant folders. It tries up to three videos in size order, then an image if available.

## Player controls

Click the picture to pause or resume. Double-click to toggle full screen. Move the pointer to show the controls in full screen.

| With the player focused | Action |
| --- | --- |
| **Space** or **K** | Pause or resume |
| **←** or **→** | Skip 10 seconds per press |
| **Shift+←** or **Shift+→** | Skip 1 second |
| **Home** or **End** | Jump to the start or the last second |
| **↑** or **↓** | Adjust volume |
| **M** | Mute or restore the previous volume |
| **F** or **F11** | Toggle full screen |
| **Esc** | Cancel a drag, close settings, or exit full screen |

### Preview a scene

When a video opens, the player shows its cover if available. Move the pointer along the timeline to see the target time immediately. A preview appears above the time when a frame is available. **Frame** marks the actual time of a nearby picture. Hold the pointer still and the picture stays in place until the requested frame arrives.

Click to jump. Drag to hold playback while you choose a time. Release to seek once and restore the previous play or pause state. Press **Esc** during the drag to cancel. The player shows a cached image on the main screen only if it matches the selected second. Some videos need extra time to decode from an earlier keyframe. Sound and picture resume together once the new frame is ready. The centered indicator shows buffering progress and the playback stream’s read speed when available.

The overview and exact previews use the lowest available resolution that works for that video. If a stream is unavailable or cannot seek, the player tries another, using the original file last. Changing the main picture quality leaves previews independent.

Choose **Settings → Timeline previews** in the video player. The choice applies to all players for your account.

- **Preload and cache** is the default. When playback starts, the player samples the whole timeline in the background, then fills in smaller gaps. It saves thumbnails and completed hover previews locally. Reopening the same file revision and duration reuses those images.
- **Preload in memory** preloads without reading or writing timeline images on disk.
- **On demand** skips preloading. Move the pointer over the timeline to request a preview.

The player builds an overview of up to 384 images. It fills gaps between keyframes and gives extra priority to the area near the pointer. While the overview loads, nearby positions may share an image. Each background pass reads up to 16 MiB from a source that supports byte ranges. Playback and precise previews use additional bandwidth. The player keeps up to 72 recent frames in memory. Some sources only support on-demand previews. If no image is available, you can still use the timestamp.

Timeline images are reused for up to seven days and share a 256 MiB per-account limit with library thumbnails. Changing modes leaves existing files in place. Signing out clears the account’s preview cache.

### Filmstrip and playback cache

Press **G** or click the filmstrip icon beside **Playlist**. Browse up to 60 positions using the wheel, by dragging, or with **←**, **→**, **Home** and **End**. The strip shares the timeline cache. An approximate picture is marked **≈**. Click a tile or press **Enter** to seek, preserving play or pause. Press **Esc** to leave without moving. Dragging the regular timeline also shows the time offset.

Light gray sections of the timeline mark cached ranges where the source reports them. The blue section shows playback progress. Ranges based on file offsets are approximate, particularly on variable-bitrate video. Supported network streams reuse up to 64 MiB of playback data in memory per active decoder. Old ranges roll out as new ones arrive. The cache is released on close or source change. It is separate from the saved preview images.

When the connection slows down, the player requests smaller sections of MPEG-TS video. If the server only supports sequential playback, the timeline shows **Seeking unavailable on this stream**. You can still play and pause. Seeking, previews and speed changes require a seekable source. Try another resolution in **Settings** to keep your position and regain these controls.

**Settings → Auto quality · up to 1080p** is optional. When eligible renditions are available, the player can step down after sustained buffering and step back up with sufficient sustained throughput. Playback speed and available bitrate data affect the decision. A manual selection overrides automatic switching for the current file. The checkbox sets the account preference for future videos. Automatic switches never prepare a full temporary download.

### Resume and play the next item

Open **Continue watching** to resume, remove one item, or clear the history. The app keeps up to 100 unfinished items per account. It resumes only when the file revision matches. Choose **Start over** to return to the beginning.

If a stream fails during a jump, PikPak Rust checks that the file has not changed, requests a fresh playback link and tries once to return to the selected time. If you jump again while it reconnects, the most recent position wins. The player keeps the play or pause state. Reconnecting does not start a full temporary download.

If recovery fails, select **Try again** in the same player or choose another quality. If the file changed, refresh its folder and open it again. Closing the player before a successful jump leaves your saved progress intact.

**Playlist** follows the folder's sort order for audio and video. In **Settings**, choose **Auto next**, **Stop after item**, **Repeat one**, or **Loop playlist**. During the five-second countdown, choose **Cancel** or **Play now**.

### Change playback settings

- **Speed and sizing.** Use the sliders button to choose a speed between 0.5× and 2×. Fit the picture, crop its edges to fill the window, or stretch it. The app remembers speed, play mode, and sizing per account. Volume and mute persist across windows and restarts. If both tracks stall, playback waits for media and resumes from the point reached. If sound continues, the player can skip late video frames to stay in sync.
- **Sound and subtitles.** Choose an embedded track when available. Drop a UTF-8 `.srt` or `.vtt` file onto the video, or choose **Load SRT or VTT…**. Changing files clears the external subtitles.
- **Quality.** Videos prefer **1080p**. With automatic quality off, if 1080p is missing or fails to open, the player tries **Original** before lower resolutions. The height next to **Original** comes from the source file metadata. The player renders at up to 1920 × 1080. Automatic quality favors available streams up to 1080p. Choose a resolution in **Settings** to switch immediately without another confirmation. The player keeps your position and play or pause state. If the new resolution fails to load at that position, the previous stream stays selected.
- **Photos.** Scroll to zoom, drag to pan, or use the rotate button for a quarter turn. Click the percentage to reset the zoom.

**Allow full temporary downloads** is off by default and resets for each new file. If you turn it on and a stream cannot seek directly, the player can download the entire selected rendition to a private temporary folder. FFmpeg repackages it without re-encoding. Choose **Cancel** to stop. Closing the player normally or switching files removes temporary copies.

## Cloud downloads

**Cloud download** saves content to your PikPak drive. To save a file on your computer, use [**Actions** and **Download**](#files-and-shares).

1. Open **Cloud download**. Paste one magnet, HTTP, or HTTPS link per line. For a local torrent, choose **Add .torrent…** or drop the file onto the main window.
2. Review the links. The app converts torrent metadata to a magnet link locally. Tracker URLs can contain private passcodes. Check what you are sending to PikPak before you confirm.
3. Correct the lines marked **Invalid** before submitting the batch. Check that you copied each magnet link in full. The app skips duplicates and shows their line numbers.
4. Choose **Change…** to pick a destination, or select one of the six recent destinations.
5. Choose **Add download** or **Add downloads**. If only part of a batch succeeds, the form keeps the remaining lines for retry.

Open **Downloads** and choose **Details** to check individual files. On completion, choose **Open** or **Open folder**. A batch produces one summary notification. Removing a task stops the remaining transfer and keeps files already saved.

Choose a phase in **Downloads** to filter cloud tasks. Check the tasks and choose **Remove selected…** to review removal. Changing the filter clears the selection. Removing tasks keeps the files already saved in your drive.

While the app is open, it checks the tasks you submitted through it. After a restart, it resumes checks for pending tasks when you sign in to the same account.

### Open magnet links from a browser

On Ubuntu, the [user installer](../install.sh) sets PikPak Rust as your default magnet handler. If you installed the Debian package, you can set that default yourself. Run this command as your desktop user.

```bash
xdg-mime default io.github.PikPakMedia.Rust.desktop x-scheme-handler/magnet
```

Click a magnet link and accept the browser prompt. PikPak Rust opens the review form in the running window for your profile or starts a new window. A second link waits until you finish the current form. Cancelling the form leaves your drive unchanged.

## Local transfers

Choose **Upload** or drop files and folders onto the main window. Check the list and the destination, then choose **Queue upload**. The **Files…** picker accepts multiple files. A dropped torrent opens cloud download review. Dropping SRT or WebVTT on a playing video loads subtitles.

To download, select one or more files or folders, choose **Actions → Download**, pick a directory and choose **Queue download**. A numeric suffix keeps existing files intact. **Open folder** takes you to the saved location. **Open** is available for folders and supported media and document types.

- **Transfers** processes one local job at a time in this session. **Hide** leaves it running. Finish or cancel pending jobs before closing the app or signing out.
- **Pause queue** pauses the active job and queued jobs. **Resume queue** continues them. A long pause can time out a connection. Use **Retry** for one job or **Retry failed** for all failed jobs. Uploads can reuse CLI checkpoints. Downloads restart in a private staging folder. Cancelling does not undo files already uploaded.
- Speed and time remaining depend on reported bytes and a known total. Some CLI uploads only report completion. Folder downloads can report bytes before a total is available.
- **Account** shows available storage and membership details and links to Connected Apps quota guidance. Quota, throttling and access errors are shown separately. If authorization is required, grant access from **Account**, then retry the job.

## Files and shares

Right-click an item or select it and choose **Actions**. You can rename, move, copy, star, share, or recycle files. Restore deleted items in **Recycle bin** before they expire.

| Goal | Steps |
| --- | --- |
| Upload a file or folder | Choose **Upload** and review the destination in [Local transfers](#local-transfers). |
| Download to your computer | Select one or more files or folders. Choose **Actions**, then **Download**. Pick a local directory. A numeric suffix keeps existing files intact. |
| Move or copy | Drag to a folder in the gallery, folder tree or another tab. Hold **Ctrl** to copy. You can also use the clipboard shortcuts inside the app. Check the destination and confirm. Signing out clears the selection saved for paste. |
| Rename multiple items | In one folder, clear search and filters. Select items and press **F2**. Use find and replace, a prefix, a suffix or padded numbering. Check the preview and confirm. Conflicting names are blocked. Retry skips successful changes. |
| Restore several items | Check items in **Recycle bin**, choose **Restore selected…** and confirm the count. Items return to their original folders. |
| Create a share | Choose **Share**, set an expiry, and optionally select **Generate passcode**. Revoke the link in **My shares**. |
| Save selected files | Open **My shares** and choose **Save a share**. Enter the link and any passcode. Choose **Browse and select files…**. Check items across folders and pages, then choose **Save selected**. |
| Save the entire share | Choose **Save all** in the share form. To review previous saves, open **My shares** and choose **Saved history**. |

File selection applies to PikPak shares. The torrent form submits a magnet link for the whole task.

## Bundled playback components

Since 0.12.2, the packages include private GStreamer libraries, playback plug-ins and a plug-in scanner. Update PikPak Rust to update these components. Extract the complete ZIP on Windows or copy the entire app on macOS. Ubuntu’s package manager handles other system dependencies. From v0.14.0, `--check-bundle` also verifies the packaged CLI version and checks its sign-in status in a temporary, empty profile.

If playback fails, check that you installed the complete package for your CPU. These checks return exit code 0 on success. They do not sign in or open any personal files.

| Platform | Runtime check |
| --- | --- |
| Windows PowerShell, in the extracted directory | `(Start-Process .\pikpak-rust.exe -ArgumentList '--check-bundle' -Wait -PassThru).ExitCode` |
| macOS | `"/Applications/PikPak Rust.app/Contents/MacOS/pikpak-rust" --check-bundle` |
| Ubuntu Debian package | `pikpak-rust --check-bundle` |

On Windows and macOS, install FFmpeg if you enable **Allow full temporary downloads** for streams that cannot seek. See the [third-party runtime notes](../packaging/GSTREAMER.md).

## CLI and local data

PikPak Rust v0.14.0 includes the [official PikPak CLI](https://mypikpak.com/en-US/cli) v0.8.2 in each desktop package. Open **PikPak Rust** and choose **Sign in with PikPak**. The app keeps its own profile, even if you already use the CLI in a terminal. Updates to the bundled CLI come with PikPak Rust releases.

### If the app cannot start the CLI

If you see **Set up the PikPak CLI** in a packaged build, reinstall the complete package. Keep the `runtime` directory on Windows and Ubuntu. Copy the entire `.app` on macOS. For source builds or older packages, **Download CLI** opens the official installer page. After installation, select **Check again**. To use a different copy, choose **Choose executable…** or **Choose CLI…** on the sign-in screen.

At startup, PikPak Rust uses `PIKPAK_MEDIA_CLI` first, then a saved executable that still exists, then the bundled CLI. If none is available, it checks `%USERPROFILE%\.pikpak\pikpak.exe` on Windows or `~/.local/bin/pikpak` on macOS and Ubuntu, then looks for `pikpak` on `PATH`.

If you installed the CLI elsewhere, quit PikPak Rust completely, including any copy in the system tray. Replace the example CLI path below with the full path to your executable.

**Windows** · Open PowerShell in the folder where you extracted PikPak Rust.

```powershell
$env:PIKPAK_MEDIA_CLI = 'C:\Tools\pikpak.exe'
.\pikpak-rust.exe
```

**macOS** · Open Terminal after you copy the app to Applications.

```bash
PIKPAK_MEDIA_CLI="$HOME/Tools/pikpak" "/Applications/PikPak Rust.app/Contents/MacOS/pikpak-rust"
```

**Ubuntu** · Run the installed DEB package from a terminal.

```bash
PIKPAK_MEDIA_CLI="$HOME/Tools/pikpak" pikpak-rust
```

For a local build, replace `pikpak-rust` in the Ubuntu command with `./target/release/pikpak-rust`. These examples leave your desktop launcher unchanged.

### Local data

| Default location | Contents |
| --- | --- |
| `~/.config/pikpak-media-rust/` | CLI profile, view settings, upload checkpoints, and account-specific libraries with pins, history, and pending tasks |
| `~/.config/pikpak-media-rust/indexes/` | Private local file index for each account, cleared on sign-out |
| `~/.cache/pikpak-media-rust/previews/` | Thumbnails, folder covers, and saved timeline previews |
| `~/.local/share/pikpak-media-rust/` | Binary and launcher installed by `install.sh` |

The app uses `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` when set to absolute paths. The user installer respects `XDG_DATA_HOME`. Treat the profile and preview cache as private when reporting bugs.

## Version notes

Version 0.17.2 gives slow seeks a separate timeout and reconnects once after an interrupted jump.

Version 0.17.1 adds Ubuntu 26.04 support to both the AMD64 and ARM64 packages and keeps Ubuntu 24.04 support.

Version 0.17.0 adds English, Traditional Chinese and Simplified Chinese to the desktop app. [Change the app language](#change-the-app-language) without restarting.

Version 0.16.0 adds automatic installation and restart after you choose **Update & restart**.

Version 0.15.0 adds in-app update downloads, progress, cancellation, and package verification.

Version 0.14.0 bundles the CLI with all six desktop packages. You can sign in without installing any other PikPak software.

Version 0.13.0 adds CLI setup and optional update checks. The [website](https://angusleung200.github.io/pikpak-rust/) and user guides are available in English, Traditional Chinese, and Simplified Chinese.

Version 0.12.4 introduces a new app icon for Windows, macOS, and Ubuntu. Look for the smiling parcel and orange gear in the launcher and on the sign-in screen.

Version 0.12.3 fixes some MPEG-TS streams that skipped ahead even at **1×**. Playback, seeking and previews use the corrected timing. The original cloud file stays unchanged.

Version 0.11 added [local transfers](#local-transfers), cloud task filters, bulk task removal and quota diagnostics. Version 0.12 adds drag and drop, clipboard shortcuts, batch renaming and restore, starred and recent views, window restoration and Linux tray integration.

Version 0.9 added the [filmstrip, playback cache, buffered timeline and adaptive quality](#filmstrip-and-playback-cache). Version 0.10 includes those changes plus [tabs, local search](#tabs-and-local-search) and [duplicate review](#duplicate-review).

The [0.7 feature comparison](feature-review.md) records the earlier limitations. [What's new in 0.8](whats-new-0.8.md) covers the playback, search, and download changes.

The [Piko comparison and direct export review](piko-review.md) covers proposals for future versions. Cross-provider export is still under evaluation.

## Credits

The [PikPak Rust icon](../assets/pikpak.svg) pairs the smiling parcel from the PikPak Windows icon with a trail of pixels that forms a rust-orange gear. PikPak Rust is an unofficial client.

The [screenshot](images/pikpak-rust.png) and [16-second demo](https://angusleung200.github.io/pikpak-rust/demo.mp4) use a sample library. The demo shows sidebar playback, timeline previews, and the filmstrip in version 0.13.0 on Ubuntu. The photos come from [Lorem Picsum](https://picsum.photos/images) under the [Unsplash license](https://unsplash.com/license).

- Folder covers by Wolfgang Lutz, Kevin Young, and Tim Marshall.
- Video thumbnails by Andrew Ridley, Alexey Topolyanskiy, Daniel Genser, Vashishtha Jogi, Philippe Wuyts, and Andrew Coelho.
- Sidebar photo by Roberto Nickson.
- Additional demo photos by Tyler Wanlass, Joseph Barrientos, Christian Joudrey, Aleksandra Boguslawska, Patrick Fore, and Paul Jarvis.
