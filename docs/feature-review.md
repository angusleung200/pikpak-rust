# PikPak Rust 0.7.0 feature comparison

**English** | [繁體中文](feature-review.zh-Hant.md) | [简体中文](feature-review.zh-Hans.md) · Ubuntu · 28 December 2026

> This review describes version 0.7. For later changes, see [what's new in 0.8](whats-new-0.8.md) and the [current user guide](guide.md).

The two priorities for the next version were **resuming playback** and **opening a completed download**. The first would save viewers from finding their place again. The second would let them follow a magnet link and start watching in the same window.

## Gaps identified in 0.7

| Priority | Feature | Behavior in 0.7 and proposed change | Reference |
| --- | --- | --- | --- |
| High | Download completion and task details | Users could add, list, and cancel tasks. Track submissions, display failures and progress per file, and offer to open the file or its folder on completion. | [CLI task status, file IDs, and subtasks](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md#cloud-download--cloud-add) |
| High | Search within a folder | Search covered the whole drive. Add folder and subfolder searches, then filter results by type, duration, resolution, or extension. | [Search example](https://mypikpak.com/en-US/blog/file-search) and [CLI guide](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| High | Choose files from a share | Users could create and revoke links or save the whole share. Let them browse folders, select files, and check their save history. | [CLI share commands](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| Medium | Playback modes | The player supported previous and next items, audio tracks, and embedded subtitles. Add repeat modes, video sizing, photo zoom, and rotation. | [PikPak PC 2.3.2 player](https://mypikpak.com/en-US/blog/pc-multimedia-mixed-player) |
| Medium | Quality selection | Users could choose the stream or the original. List each available resolution and check duration and seeking before switching. | [CLI media metadata](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| To verify | Local torrent files | The web app accepted files. Version 0.7 accepted URLs and magnet links. The installed CLI listed only a URL argument for `task add`, so direct file submission needed further investigation. | [PikPak task guide](https://mypikpak.com/en-US/help-center/beginner_tutorial/save_content/margnet_link) |

The review distinguished selecting files from a share from creating a BitTorrent task. [PikPak's task guide](https://mypikpak.com/en-US/help-center/save_files/torrent_magnet/selected_download) described a limit on selecting individual files before task creation.

## Other proposals

- Save playback positions by account, file ID, and revision. Offer resume, restart, and clear history.
- Advance through the folder in sort order with a countdown that viewers can cancel. Include stop and repeat modes.
- Support 0.5× to 2× playback, local SRT and WebVTT files, and saved preferences. Check subtitle timing after a seek.
- Pin frequent folders and remember recent destinations. Ask for confirmation on every magnet link.
- Accept a batch of magnet links, flag duplicates, and show a single summary.

## Review scope

The comparison covered [playback](../src/workspace/playback.rs), [drive operations](../src/operations.rs), [search](../src/cloud.rs), [dialogs](../src/workspace/manage.rs), public documentation, and local CLI help. It drew on separate desktop, web, and CLI sources. The review did not test every feature on Windows or macOS.
