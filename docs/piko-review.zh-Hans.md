# PikPak Rust 0.8.5 功能评估与云端直转

[English](piko-review.md) | [繁體中文](piko-review.zh-Hant.md) | **简体中文** · 2026 年 12 月 28 日

**建议先验证 115、123 网盘能否直接接收 PikPak 原文件，并以 pCloud 做技术对照。** 百度网盘和阿里网盘仍是目标平台，但现有公开数据不足以承诺直转。播放器最值得先做的是共用缩略图的「速览」和缓冲范围显示。

本文比较 [Piko 源代码 114a491](https://github.com/NihilDigit/piko/tree/114a491b86af1ffda794eade53ba42df3e247fd0) 和本地 PikPak Rust 0.8.5 工作树，另参考 [PKP 使用指南](https://github.com/tonyflux/pkp/blob/bae2eac46c3708d006a35f59f24d391a66825056/docs/USAGE.en.md)。以下是实作建议，未运行 Piko 或向外部供应商提交文件。源代码中的性能注解不能当作相同环境下的实测结果。

## 从 PikPak 转出

只接受目的地服务自行通过 HTTPS 读取源文件。应用程序只处理授权、文件数据、任务及状态。**任何需要 Ubuntu、NAS 或自架代理接收视频再上传的路径，都不符合这项要求。** 文件内容不经本地，仍会有少量控制请求。PikPak 也可能扣除[下行流量配额](https://mypikpak.com/zh-TW/help-center/transfer_quota/transfer_quota_basics/why-limit)。

### 平台选择

| 目的地 | 建议 | 依据及尚待验证事项 |
| --- | --- | --- |
| 115 网盘 | 优先验证 | [开放平台文档镜像](https://github.com/truewhile/MeBox/blob/0b7023af5aec52c677430dd29e0c53f2d259b647/115doc/115%E5%BC%80%E6%94%BE%E5%B9%B3%E5%8F%B0/API%E5%88%97%E8%A1%A8/%E4%BA%91%E4%B8%8B%E8%BD%BD/%E6%B7%BB%E5%8A%A0%E4%BA%91%E4%B8%8B%E8%BD%BD%E9%93%BE%E6%8E%A5%E4%BB%BB%E5%8A%A1.md)记录批量 HTTPS 云下载和任务配额。先向[官方开放平台](https://open.115.com/)确认应用权限，再验证 PikPak 直链、目标文件夹及逐项结果。 |
| 123 网盘 | 优先验证 | [社群 SDK](https://github.com/okatu-loli/go-123pan/blob/98a4bed5695d02751ddb3e3d5490bc22dad149e8/offline.go)有 HTTP／HTTPS 脱机下载、任务 ID 和进度查找。先核实开发者资格、文件大小和目的文件夹限制。 |
| pCloud | 最适合做首个技术验证 | [官方文档](https://docs.pcloud.com/methods/file/downloadfile.html)列出由网址存入指定文件夹、进度和逐文件状态。先测试重定向、文件名及任务中途关闭窗口的行为。 |
| Dropbox | 优先测试较小文件 | [Save URL](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/save-url) 和[查找结果](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/save-url-check-job-status)有官方文档。每次转存须在 15 分钟内完成。10 GiB 的视频需要平均约 11.4 MiB/s，尚未计入其他开销。 |
| 百度网盘 | 保留需求，暂不列为已支持 | [开放能力](https://yun.baidu.com/union/openAbility)涵盖文件传输及管理，未确认现行第三方接口可由百度服务器抓取任意外部 HTTPS 原文件。百度分享转存或客户端的脱机任务不足以证明这条路径可用。 |
| 阿里网盘（个人版） | 保留需求，暂不列为已支持 | [阿里网盘开放平台说明](https://terms.alicdn.com/legal-agreement/terms/c_end_product_protocol/20230417091441833/20230417091441833.html)列出上传、下载和文件管理。未确认个人版能通过第三方接口直接拉取 PikPak 网址。阿里云 OSS 及企业版是不同产品。 |

上述平台均未完成 PikPak 到目的地的端对端验证。前两项有中文平台需求，但证据来自第三方。目的地接受 HTTPS 网址，只能证明值得测试。若 PikPak 的签署链接已过期、限制来源 IP 或要求额外验证，目的地仍可能无法下载。

### 如何验收

1. 用自有测试文件，通过现有 [Cloud::sources](../src/cloud.rs) 取得短期原文件下载网址。[官方 CLI](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md)可只回传网址。不要使用 360p 预览、1080p 播放流媒体或分享网页。
2. 提交前列出目的账号、目标文件夹、文件数和总大小。告知用户目的地将获得临时读取权。只有确认后才把网址交给所选服务。不要把网址或授权数据写入日志、历史或通知。
3. 先用同一个小文件测试，再用多 GiB 文件、重名文件、含中文及空格的文件名、过期链接和无配额账号测试。检查网络记录，确认转出流程没有读取原文件内容、分段或预览。
4. 以来源账号、文件 ID、版本、目的地及任务 ID 保存状态。受理后仍须查找完成结果，再核对目的文件大小和可取得的文件摘要。确认中途结束应用后，目的地仍会完成任务，重开时不会重复创建。
5. 逾时或结果不明时先核对既有任务。禁止默默切换成本地中转。默认保留来源、跳过同名文件，文件夹按文件逐一调度，记录部分失败，只重试未完成项目。

## Piko 的播放器设计

| 问题 | Piko 的做法 | PikPak Rust 的决定 |
| --- | --- | --- |
| 如何快速显示时间轴预览？ | [来源筛选](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/storyboard/StoryboardModels.kt#L175-L221)优先采用不高于 480p 的最低合资格转码。[时间轴](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/PlayerSeekBar.kt#L373-L390)通知引擎光标焦点，从[内存缓存](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/ScrubFrameCache.kt#L111-L130)按实际画格时间查找。 | [现有时间轴](../src/workspace/timeline.rs)已支持附近画格、静止后再取得精确画格。保留 1080p 主画面和独立低画质预览。可加「预览最高 480p」，没有合适来源时只显示时间，避免改读原文件。 |
| 要增加缩略图上限吗？ | [规划器](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/storyboard/StoryboardModels.kt#L231-L278)按时长分配最多 180 个采样位置。45 分钟片按该公式约 108 个。[加载调度](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/storyboard/StoryboardEngine.kt#L521-L593)在播放繁忙或缓冲不足时让路，用户指定区域优先。 | [现有上限](../src/thumbnails/strip.rs)是 384 张，实际数量受关键帧与每轮 16 MiB 限制。优先改善光标附近的覆盖与缓冲调度，别再单靠加张数。 |
| 怎样找片段？ | [速览](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/RapidScrubPreview.kt#L93-L164)把画格排成可滚动的胶片条。[播放条](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/PlayerSeekBar.kt#L301-L319)亦有缓冲进度。 | **第一批**加共用缓存的速览、已缓冲区间和拖动偏移时间。开速览时沿用现有缩略图，点击才跳转，Esc 不改变位置。 |
| 如何稳定显示读取速度？ | [采样器](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/player/LoadingSpeedSampler.kt#L89-L121)排除初始查找及短暂探测，平滑速度，持续停顿才显示零速。[媒体准备](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/PlaybackSessionPreparer.kt#L660-L683)会按播放起点预读。 | [目前读速](../src/media.rs)已独立于缩略图。**第一批**分清连接、缓冲、停滞，避免数字闪动。比较首帧时间、跳转等候和预览空白比例。 |
| 弱网如何切画质？ | [自动画质循环](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/player/PlayerScreenState.kt#L2207-L2320)根据有效传输和缓冲调整，跳转后暂缓判断。[本地代理](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/proxy/PikoMediaProxy.kt#L35-L69)处理播放器的分段读取。 | **第二批**添加自选的自动画质模式和播放数据缓存。保留 [1080p 默认及手动选择](../src/media/quality.rs)。本地代理只适合播放，不应用于云端直转。 |

## 其他功能优先次序

- **文件库**先做[多标签页](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/PinnedTabs.kt)、[本地索引搜索](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/DriveTreeIndex.kt#L1398-L1432)和[跨文件夹查重](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/DuplicateScanner.kt#L117-L190)。索引按账号分隔，查重先列列表供人核对。
- **整理和传输**可加批量改名预览、[压缩文件浏览](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/ArchiveRepository.kt#L43-L88)、[传输队列暂停及恢复](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/download/PikoDownloadCoordinator.kt#L24-L82)。另可借镜 [PKP 的磁力及分享导入](https://github.com/tonyflux/pkp/blob/bae2eac46c3708d006a35f59f24d391a66825056/docs/USAGE.en.md#L103-L125)，让用户提交前选择文件。须先核实目前的 CLI 能否只提交所选项目。
- **分享和转出要分开。** Piko 的[分享还原](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/PikoDriveRepository.kt#L478-L488)以 PikPak 目的文件夹为目标，[WebDAV 设置](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/state/WebDavState.kt#L31-L45)管理 PikPak 访问。所查代码未见百度或阿里云端直转。Rust 版已有 [PikPak 分享转存和本地下载](../src/operations.rs)，跨平台转出应另设入口。

### 建议交付顺序

先用受控文件确认一条真正云端直转路径，再开放单文件、批量和文件夹。播放器可并行做速览和缓冲提示。自动画质及跨账号功能待量度结果和权限模型明确后再做。
