# What's new in PikPak Rust 0.8

**English** | [中文](whats-new-0.8.zh-Hant.md) · [User guide](guide.md) · [Quick start](../README.md#quick-start)

## Playback

| Goal | How to do it |
| --- | --- |
| Resume a video | Reopen it or choose **Continue watching**. Use **Start over** to play it from the beginning. You can remove one item or clear your history. |
| Pick another episode | Open **Playlist** to see audio and video in the folder's sort order. |
| Play the next item or repeat | In **Settings**, select **Auto next**, **Stop after item**, **Repeat one**, or **Loop playlist**. During the five-second countdown, cancel or start the next item immediately. |
| Change speed | Choose 0.5×, 0.75×, 1×, 1.25×, 1.5×, or 2× in **Settings**. The app remembers speed, play mode, and sizing per account. |
| Add subtitles | Drop a UTF-8 SRT or WebVTT file on the video or choose **Load SRT or VTT…** in **Settings**. Subtitles follow seeks and clear when you change videos. |
| Switch quality | **Settings** lists the resolutions PikPak offers for this file and account. The player checks duration and seeking before resuming at the same position. |
| Adjust the picture | Fit, crop, or stretch a video. For photos, zoom with the wheel or buttons, drag to pan, rotate in 90° steps, and click the percentage to reset. |

If the player cannot verify seeking, **Prepare copy** lets you download that entire stream to a temporary folder. Check available disk space and bandwidth first. FFmpeg repackages the video without re-encoding it. You can cancel or keep the original stream if preparation fails. Switching files or closing the player normally removes the copy.

## Search and shortcuts

- Open the filter menu to search by name across the drive or within a folder and its subfolders. Leave the name blank to filter the current folder. Combine type, duration, resolution, and extensions such as `mp4, mkv`. A file needs the corresponding metadata to meet a minimum duration or resolution.
- Right-click a folder and choose **Pin folder**. Click the × beside a shortcut to remove it. The destination menu remembers six recent folders.

## Downloads and shares

- In **Cloud download**, paste one magnet, HTTP, or HTTPS link per line. Review the destination and flagged line numbers before submitting. If some items fail, retry the remaining lines.
- Use **Add .torrent…**, drop a torrent on the main window, or open the file with PikPak Rust on Ubuntu. The app builds the magnet link locally. Check it for private tracker passcodes before sending it to PikPak. Availability depends on the format and the source.
- Choose **Open** in a completion notice or check **Details** in **Downloads** for individual files and the destination. A batch produces one summary. The app pauses status checks when closed and resumes them when you return to the same account.
- In **My shares**, choose **Save a share** and enter the link and any passcode. Use **Browse and select files…** to pick items across folders and pages, or choose **Save all**. Open **Saved history** to review past saves.

See the [official CLI guide](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) for file and share operations. Selecting files applies to shares. Torrent tasks follow [PikPak's download rules](https://mypikpak.com/en-US/help-center/save_files/torrent_magnet/selected_download).
