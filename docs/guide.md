# PikPak Rust user guide

**English** | [中文](guide.zh-Hant.md)

[Quick start](../README.md#quick-start) · [Player controls](#player-controls) · [Cloud downloads](#cloud-downloads) · [Files and shares](#files-and-shares)

## Browse your drive

Click a file to see its details. Use the play or view button on a thumbnail to open media in the sidebar. Double-click a file or press **Enter** to open a separate window. Starting another video or audio file pauses the previous player. For other file types, the details include a download button.

In the folder tree, click a folder without subfolders to open it. Click a parent folder to expand or collapse it. Double-click the parent or press **Enter** to open it. The arrow changes only the tree. Right-click a folder and choose **Pin folder** to add a shortcut.

Drag either divider to resize the panels. Double-click a divider to reset its width. Use the panel buttons to hide the folder tree or the details. In a narrow window, the preview covers the library. Choose **Library** to return.

### Find and sort files

Press **Ctrl+F** to search by name. The filter button opens **Search & filter**.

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
| **F2** | Rename one item |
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

Hover over the timeline. The time below the image is the position you will jump to. A **Frame** badge shows the time of a nearby frame while the requested second loads. On longer videos, the player can start at a keyframe and decode forward on the same connection. The badge disappears when the requested frame arrives.

Click to jump. Drag to hold playback while you choose a time. Release to seek once and restore the previous play or pause state. Press **Esc** during the drag to cancel. The loading indicator shows buffering progress when available.

Previews can use extra bandwidth. A silent decoder starts in the background and can read up to two seconds ahead. The player reuses recent frames, keeps up to 72 in memory per video, and combines seek requests as you move the pointer. If a preview fails, you can still use the timestamp.

### Resume and play the next item

Open **Continue watching** to resume, remove one item, or clear the history. The app keeps up to 100 unfinished items per account. It resumes only when the file revision matches. Choose **Start over** to return to the beginning.

**Playlist** follows the folder's sort order for audio and video. In **Settings**, choose **Auto next**, **Stop after item**, **Repeat one**, or **Loop playlist**. During the five-second countdown, choose **Cancel** or **Play now**.

### Change playback settings

- **Speed and sizing.** Use the sliders button to choose a speed between 0.5× and 2×. Fit the picture, crop its edges to fill the window, or stretch it. The app remembers speed, play mode, and sizing per account. Volume and mute persist across windows and restarts.
- **Sound and subtitles.** Choose an embedded track when available. Drop a UTF-8 `.srt` or `.vtt` file onto the video, or choose **Load SRT or VTT…**. Changing files clears the external subtitles.
- **Quality.** PikPak determines which streams and originals your account can play. The player checks duration and seeking before switching. If the check fails, you can keep the current stream.
- **Photos.** Scroll to zoom, drag to pan, or use the rotate button for a quarter turn. Click the percentage to reset the zoom.

**Prepare copy** downloads the entire selected stream to a temporary folder. Check your bandwidth and free disk space first. FFmpeg repackages the video without re-encoding it. You can cancel the operation. Switching files or closing the player normally removes the temporary copy.

## Cloud downloads

**Cloud download** saves content to your PikPak drive. To save a file on your computer, use [**Actions** and **Download**](#files-and-shares).

1. Open **Cloud download**. Paste one magnet, HTTP, or HTTPS link per line. For a local torrent, choose **Add .torrent…** or drop the file onto the main window.
2. Review the links. The app converts torrent metadata to a magnet link locally. Tracker URLs can contain private passcodes. Check what you are sending to PikPak before you confirm.
3. Fix any invalid lines. The app skips duplicates and shows their line numbers.
4. Choose **Change…** to pick a destination, or select one of the six recent destinations.
5. Choose **Add download** or **Add downloads**. If only part of a batch succeeds, the form keeps the remaining lines for retry.

Open **Downloads** and choose **Details** to check individual files. On completion, choose **Open** or **Open folder**. A batch produces one summary notification. Removing a task stops the remaining transfer and keeps files already saved.

While the app is open, it checks the tasks you submitted through it. After a restart, it resumes checks for pending tasks when you sign in to the same account.

### Open magnet links from a browser

On Ubuntu, the [user installer](../install.sh) sets PikPak Rust as your default magnet handler. If you installed the Debian package, you can set that default yourself. Run this command as your desktop user.

```bash
xdg-mime default io.github.PikPakMedia.Rust.desktop x-scheme-handler/magnet
```

Click a magnet link and accept the browser prompt. PikPak Rust opens the review form in the running window for your profile or starts a new window. A second link waits until you finish the current form. Cancelling the form leaves your drive unchanged.

## Files and shares

Right-click an item or select it and choose **Actions**. You can rename, move, copy, star, share, or recycle files. Restore deleted items in **Recycle bin** before they expire.

| Goal | Steps |
| --- | --- |
| Upload a file or folder | Choose **Upload** and pick a local file or folder. Retry the same upload to resume from its checkpoints. |
| Download to your computer | Select one file or folder. Choose **Actions**, then **Download**. Pick a local directory. A numeric suffix keeps existing files intact. |
| Create a share | Choose **Share**, set an expiry, and optionally select **Generate passcode**. Revoke the link in **My shares**. |
| Save selected files | Open **My shares** and choose **Save a share**. Enter the link and any passcode. Choose **Browse and select files…**. Check items across folders and pages, then choose **Save selected**. |
| Save the entire share | Choose **Save all** in the share form. To review previous saves, open **My shares** and choose **Saved history**. |

File selection applies to PikPak shares. The torrent form submits a magnet link for the whole task.

## CLI and local data

PikPak Rust uses the [official PikPak CLI](https://mypikpak.com/en-US/cli) with its own profile. Sign in through the app even if you already use the CLI in a terminal.

The app checks `PIKPAK_MEDIA_CLI` first, then the default user installation, then `pikpak` on your `PATH`. The default is `~/.local/bin/pikpak` on Ubuntu and macOS, or `%USERPROFILE%\.pikpak\pikpak.exe` on Windows. To use another location, close the app and replace the example path with the absolute path to your executable.

```bash
PIKPAK_MEDIA_CLI=/opt/pikpak/bin/pikpak ./target/release/pikpak-rust
```

| Default location | Contents |
| --- | --- |
| `~/.config/pikpak-media-rust/` | CLI profile, view settings, upload checkpoints, and account-specific libraries with pins, history, and pending tasks |
| `~/.cache/pikpak-media-rust/previews/` | Thumbnails and folder covers |
| `~/.local/share/pikpak-media-rust/` | Binary and launcher installed by `install.sh` |

The app uses `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` when set to absolute paths. The user installer respects `XDG_DATA_HOME`. Treat the profile and preview cache as private when reporting bugs.

## Version notes

The [0.7 feature comparison](feature-review.md) records the earlier limitations. [What's new in 0.8](whats-new-0.8.md) covers the playback, search, and download changes.

## Credits

The [application icon](../assets/pikpak.png) comes from the PikPak Windows app. PikPak Rust is an unofficial client.

The [screenshot](images/pikpak-rust.png) shows the running app with a sample library. The demo uses photos from [Lorem Picsum](https://picsum.photos/images) under the [Unsplash license](https://unsplash.com/license).

- Folder covers by Wolfgang Lutz, Kevin Young, and Tim Marshall.
- Video thumbnails by Andrew Ridley, Alexey Topolyanskiy, Daniel Genser, Vashishtha Jogi, Philippe Wuyts, and Andrew Coelho.
- Sidebar photo by Roberto Nickson.
