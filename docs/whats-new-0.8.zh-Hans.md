# PikPak Rust 0.8 新功能

[English](whats-new-0.8.md) | [繁體中文](whats-new-0.8.zh-Hant.md) | **简体中文** · [使用指南](guide.zh-Hans.md) · [快速开始](../README.zh-Hans.md#快速开始)

## 播放器

| 目标 | 操作 |
| --- | --- |
| 继续播放 | 重新打开视频或在 **Continue watching** 选择视频。按 **Start over** 可从头播放。你可以移除个别项目或清除所有记录。 |
| 选择另一集 | 打开 **Playlist**，按文件夹的排序查看视频和音频。 |
| 自动连播或循环播放 | 在 **Settings** 选择 **Auto next**、**Stop after item**、**Repeat one** 或 **Loop playlist**。在五秒倒数期间，可取消或立即播放下一项。 |
| 调整速度 | 在 **Settings** 选择 0.5×、0.75×、1×、1.25×、1.5× 或 2×。程序会按账号记住速度、播放模式和画面比例。 |
| 加入插件字幕 | 将 UTF-8 编码的 SRT 或 WebVTT 文件拖到视频上，或在 **Settings** 选择 **Load SRT or VTT…**。跳转时字幕会同步更新，切换视频后会卸载。 |
| 切换画质 | 0.8.5 会优先以 **1080p** 播放。如 PikPak 提供原画，仍可选择 **Original**。在 **Settings** 选择分辨率后即可在原来的位置直接切换，无需再次确认。预览会优先使用最低可用分辨率。 |
| 加载画面 | 加载时可先显示封面或附近帧，并在数据可用时显示缓冲进度和读取速度。 |
| 调整画面 | 视频可保持比例、裁切填满或拉伸。使用滚轮或按钮缩放图片，拖曳即可平移。每次旋转 90 度，按缩放百分比可还原大小。 |

**Allow full temporary downloads** 默认关闭，打开另一个文件时会重设。启用后，如果所选流媒体无法直接跳转，播放器可以将整部视频以该画质下载到私人缓存文件夹，再由 FFmpeg 重新封装，无需重新编码。选择 **Cancel** 可中途停止。正常关闭播放器或切换文件时，程序会移除缓存副本。

## 搜索与常用位置

- 打开筛选菜单，按名称搜索整个硬盘或目前文件夹及其子文件夹。将名称留空可筛选目前文件夹。可同时配置文件类型、时长、分辨率和扩展名，例如 `mp4, mkv`。缺少时长或分辨率数据的文件不会符合该项最低要求。
- 用鼠标右键点击文件夹，选择 **Pin folder** 即可钉选。按捷径旁的 × 可取消钉选。保存位置菜单会保留最近使用的六个文件夹。

## 下载与分享

- 在 **Cloud download** 每行粘贴一个磁力链接、HTTP 或 HTTPS 网址。提交前请检查保存位置，以及标示为重复或无效的行号。如果只有部分项目成功，表单会保留其余链接，方便重试。
- 选择 **Add .torrent…**、将种子文件拖到主窗口，或在 Ubuntu 中用 PikPak Rust 打开文件。程序会在本地创建磁力链接。提交前请检查链接是否含有私人追踪器通行码。能否取得内容取决于格式和来源。
- 在完成通知中选择 **Open**，或在 **Downloads** 选择 **Details** 查看个别文件的进度及保存位置。同一批任务只会显示一则摘要。关闭应用后会暂停检查进度，重新登录同一账号时会继续检查。
- 在 **My shares** 选择 **Save a share**，输入分享链接和所需密码。按 **Browse and select files…** 可跨文件夹和标签页勾选项目，也可选择 **Save all**。打开 **Saved history** 即可查看转存记录。

[官方命令行工具指南](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md)列出了文件和分享操作。逐一选取文件的功能适用于分享转存。种子下载则受 [PikPak 的任务规则](https://mypikpak.com/en-US/help-center/save_files/torrent_magnet/selected_download)限制。
