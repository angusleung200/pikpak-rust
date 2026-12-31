# PikPak Rust 0.7.0 功能对照

[English](feature-review.md) | [繁體中文](feature-review.zh-Hant.md) | **简体中文** · Ubuntu · 2026 年 12 月 28 日

> 本文记录 0.7 版的功能差异。后续变更请参阅 [0.8 新功能](whats-new-0.8.zh-Hans.md)和[目前的使用指南](guide.zh-Hans.md)。

当时建议下一版优先加入**继续上次播放**和**下载完成后直接打开文件**。前者让用户无需重新寻找播放位置。后者让用户从打开磁力链接到播放视频，都能在同一个窗口完成。

## 0.7 版的功能差异

| 优先次序 | 功能 | 0.7 版的情况与建议 | 参考数据 |
| --- | --- | --- | --- |
| 高 | 完成通知与任务详情 | 已支持添加、列出和取消任务。建议追踪新提交的任务，显示失败原因和个别文件的进度，并在完成后提供打开文件或所在文件夹的选项。 | [命令行工具的任务状态、文件 ID 和子任务](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md#cloud-download--cloud-add) |
| 高 | 在指定文件夹搜索 | 原有搜索涵盖整个硬盘。建议加入目前文件夹及子文件夹的搜索范围，再按类型、时长、分辨率或扩展名筛选结果。 | [官方搜索演示](https://mypikpak.com/en-US/blog/file-search)和[命令行工具指南](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| 高 | 从分享中选取文件 | 已支持创建和撤销链接，以及转存整份分享。建议加入目录浏览、指定文件转存和转存记录。 | [分享操作命令](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| 中 | 播放模式 | 已支持上一项、下一项、音轨及内嵌字幕。建议加入循环播放、视频比例调整、图片缩放和旋转。 | [PikPak PC 2.3.2 播放器介绍](https://mypikpak.com/en-US/blog/pc-multimedia-mixed-player) |
| 中 | 画质选择 | 用户可选择流媒体或源文件。建议列出各个可用分辨率，切换前先检查时长和跳转功能。 | [命令行工具提供的媒体数据](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| 待确认 | 本地种子文件 | 网页版可加入文件，0.7 版仅接受网址和磁力链接。当时本地命令行工具的 `task add` 只列出网址参数，仍需确认是否支持直接发送种子文件。 | [官方添加任务说明](https://mypikpak.com/en-US/help-center/beginner_tutorial/save_content/margnet_link) |

分享转存可以指定文件。创建 BitTorrent 任务时，[PikPak 当时的任务说明](https://mypikpak.com/en-US/help-center/save_files/torrent_magnet/selected_download)指出，创建任务前无法逐一选取文件。

## 其他建议

- 按账号、文件 ID 和版本保存播放位置，并提供续播、从头播放和清除记录的选项。
- 按文件夹排序自动播放下一项，加入可取消的倒数、播完停止和循环模式。
- 支持 0.5 至 2 倍速、本地 SRT 和 WebVTT 字幕，以及保存偏好。测试跳转后的字幕同步情况。
- 钉选常用文件夹，记住最近的保存位置，并保留每次提交磁力链接前的确认步骤。
- 支持批量加入磁力链接、标示重复项和显示单一摘要。

## 核对范围

本次比较涵盖[播放状态](../src/workspace/playback.rs)、[云端操作](../src/operations.rs)、[目录搜索](../src/cloud.rs)、[管理窗口](../src/workspace/manage.rs)、官方公开文档和本地命令行工具说明。比较时分别参考桌面版、网页版和命令行工具的数据，未在 Windows 或 macOS 上逐项实机测试。
