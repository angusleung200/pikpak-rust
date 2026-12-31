# PikPak Rust 0.8.5 功能評估與雲端直轉

[English](piko-review.md) | **繁體中文** | [简体中文](piko-review.zh-Hans.md) · 2026 年 12 月 28 日

**建議先驗證 115、123 雲盤能否直接接收 PikPak 原檔，並以 pCloud 做技術對照。** 百度網盤和阿里雲盤仍是目標平台，但現有公開資料不足以承諾直轉。播放器最值得先做的是共用縮圖的「速覽」和緩衝範圍顯示。

本文比較 [Piko 原始碼 114a491](https://github.com/NihilDigit/piko/tree/114a491b86af1ffda794eade53ba42df3e247fd0) 和本機 PikPak Rust 0.8.5 工作樹，另參考 [PKP 使用指南](https://github.com/tonyflux/pkp/blob/bae2eac46c3708d006a35f59f24d391a66825056/docs/USAGE.en.md)。以下是實作建議，未執行 Piko 或向外部供應商提交檔案。原始碼中的效能註解不能當作相同環境下的實測結果。

## 從 PikPak 轉出

只接受目的地服務自行透過 HTTPS 讀取原始檔。應用程式只處理授權、檔案資料、任務及狀態。**任何需要 Ubuntu、NAS 或自架代理接收影片再上傳的路徑，都不符合這項要求。** 檔案內容不經本機，仍會有少量控制請求。PikPak 也可能扣除[下行流量配額](https://mypikpak.com/zh-TW/help-center/transfer_quota/transfer_quota_basics/why-limit)。

### 平台選擇

| 目的地 | 建議 | 依據及尚待驗證事項 |
| --- | --- | --- |
| 115 雲盤 | 優先驗證 | [開放平台文件鏡像](https://github.com/truewhile/MeBox/blob/0b7023af5aec52c677430dd29e0c53f2d259b647/115doc/115%E5%BC%80%E6%94%BE%E5%B9%B3%E5%8F%B0/API%E5%88%97%E8%A1%A8/%E4%BA%91%E4%B8%8B%E8%BD%BD/%E6%B7%BB%E5%8A%A0%E4%BA%91%E4%B8%8B%E8%BD%BD%E9%93%BE%E6%8E%A5%E4%BB%BB%E5%8A%A1.md)記錄批量 HTTPS 雲下載和任務配額。先向[官方開放平台](https://open.115.com/)確認應用權限，再驗證 PikPak 直鏈、目標資料夾及逐項結果。 |
| 123 雲盤 | 優先驗證 | [社群 SDK](https://github.com/okatu-loli/go-123pan/blob/98a4bed5695d02751ddb3e3d5490bc22dad149e8/offline.go)有 HTTP／HTTPS 離線下載、任務 ID 和進度查詢。先核實開發者資格、檔案大小和目的資料夾限制。 |
| pCloud | 最適合做首個技術驗證 | [官方文件](https://docs.pcloud.com/methods/file/downloadfile.html)列出由網址存入指定資料夾、進度和逐檔狀態。先測試重新導向、檔名及任務中途關閉視窗的行為。 |
| Dropbox | 優先測試較小檔案 | [Save URL](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/save-url) 和[查詢結果](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/save-url-check-job-status)有正式文件。每次轉存須在 15 分鐘內完成。10 GiB 的影片需要平均約 11.4 MiB/s，尚未計入其他開銷。 |
| 百度網盤 | 保留需求，暫不列為已支援 | [開放能力](https://yun.baidu.com/union/openAbility)涵蓋檔案傳輸及管理，未確認現行第三方接口可由百度伺服器抓取任意外部 HTTPS 原檔。百度分享轉存或客戶端的離線任務不足以證明這條路徑可用。 |
| 阿里雲盤（個人版） | 保留需求，暫不列為已支援 | [阿里雲盤開放平台說明](https://terms.alicdn.com/legal-agreement/terms/c_end_product_protocol/20230417091441833/20230417091441833.html)列出上傳、下載和檔案管理。未確認個人版能透過第三方接口直接拉取 PikPak 網址。阿里雲 OSS 及企業版是不同產品。 |

上述平台均未完成 PikPak 到目的地的端對端驗證。前兩項有中文平台需求，但證據來自第三方。目的地接受 HTTPS 網址，只能證明值得測試。若 PikPak 的簽署連結已過期、限制來源 IP 或要求額外驗證，目的地仍可能無法下載。

### 如何驗收

1. 用自有測試檔，透過現有 [Cloud::sources](../src/cloud.rs) 取得短期原檔下載網址。[官方 CLI](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md)可只回傳網址。不要使用 360p 預覽、1080p 播放串流或分享網頁。
2. 提交前列出目的帳戶、目標資料夾、檔案數和總大小。告知使用者目的地將獲得臨時讀取權。只有確認後才把網址交給所選服務。不要把網址或授權資料寫入日誌、歷史或通知。
3. 先用同一個小檔測試，再用多 GiB 檔、重名檔、含中文及空格的檔名、過期連結和無配額帳戶測試。檢查網絡記錄，確認轉出流程沒有讀取原檔內容、分段或預覽。
4. 以來源帳戶、檔案 ID、版本、目的地及任務 ID 保存狀態。受理後仍須查詢完成結果，再核對目的檔大小和可取得的檔案摘要。確認中途結束應用後，目的地仍會完成任務，重開時不會重複建立。
5. 逾時或結果不明時先核對既有任務。禁止默默切換成本機中轉。預設保留來源、跳過同名檔，資料夾按檔案逐一排程，記錄部分失敗，只重試未完成項目。

## Piko 的播放器設計

| 問題 | Piko 的做法 | PikPak Rust 的決定 |
| --- | --- | --- |
| 如何快速顯示時間軸預覽？ | [來源篩選](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/storyboard/StoryboardModels.kt#L175-L221)優先採用不高於 480p 的最低合資格轉碼。[時間軸](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/PlayerSeekBar.kt#L373-L390)通知引擎游標焦點，從[記憶體快取](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/ScrubFrameCache.kt#L111-L130)按實際畫格時間查找。 | [現有時間軸](../src/workspace/timeline.rs)已支援附近畫格、靜止後再取得精確畫格。保留 1080p 主畫面和獨立低畫質預覽。可加「預覽最高 480p」，沒有合適來源時只顯示時間，避免改讀原檔。 |
| 要增加縮圖上限嗎？ | [規劃器](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/storyboard/StoryboardModels.kt#L231-L278)按片長分配最多 180 個取樣位置。45 分鐘片按該公式約 108 個。[載入排程](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/storyboard/StoryboardEngine.kt#L521-L593)在播放繁忙或緩衝不足時讓路，使用者指定區域優先。 | [現有上限](../src/thumbnails/strip.rs)是 384 張，實際數量受關鍵影格與每輪 16 MiB 限制。優先改善游標附近的覆蓋與緩衝調度，別再單靠加張數。 |
| 怎樣找片段？ | [速覽](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/RapidScrubPreview.kt#L93-L164)把畫格排成可捲動的膠片條。[播放條](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/ui-player/src/commonMain/kotlin/dev/piko/ui/screens/player/PlayerSeekBar.kt#L301-L319)亦有緩衝進度。 | **第一批**加共用快取的速覽、已緩衝區間和拖動偏移時間。開速覽時沿用現有縮圖，點選才跳播，Esc 不改變位置。 |
| 如何穩定顯示讀取速度？ | [取樣器](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/player/LoadingSpeedSampler.kt#L89-L121)排除初始查詢及短暫探測，平滑速度，持續停頓才顯示零速。[媒體準備](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/PlaybackSessionPreparer.kt#L660-L683)會按播放起點預讀。 | [目前讀速](../src/media.rs)已獨立於縮圖。**第一批**分清連線、緩衝、停滯，避免數字閃動。比較首幀時間、跳播等候和預覽空白比例。 |
| 弱網如何切畫質？ | [自動畫質迴圈](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/player/PlayerScreenState.kt#L2207-L2320)根據有效傳輸和緩衝調整，跳播後暫緩判斷。[本機代理](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/media/proxy/PikoMediaProxy.kt#L35-L69)處理播放器的分段讀取。 | **第二批**新增自選的自動畫質模式和播放資料快取。保留 [1080p 預設及手動選擇](../src/media/quality.rs)。本機代理只適合播放，不應用於雲端直轉。 |

## 其他功能優先次序

- **檔案庫**先做[多分頁](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/PinnedTabs.kt)、[本機索引搜尋](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/DriveTreeIndex.kt#L1398-L1432)和[跨資料夾查重](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/DuplicateScanner.kt#L117-L190)。索引按帳戶分隔，查重先列清單供人核對。
- **整理和傳輸**可加批次改名預覽、[壓縮檔瀏覽](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/ArchiveRepository.kt#L43-L88)、[傳輸佇列暫停及恢復](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/download/PikoDownloadCoordinator.kt#L24-L82)。另可借鏡 [PKP 的磁力及分享匯入](https://github.com/tonyflux/pkp/blob/bae2eac46c3708d006a35f59f24d391a66825056/docs/USAGE.en.md#L103-L125)，讓使用者提交前揀檔。須先核實目前的 CLI 能否只提交所選項目。
- **分享和轉出要分開。** Piko 的[分享還原](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/data/PikoDriveRepository.kt#L478-L488)以 PikPak 目的資料夾為目標，[WebDAV 設定](https://github.com/NihilDigit/piko/blob/114a491b86af1ffda794eade53ba42df3e247fd0/shared/src/commonMain/kotlin/dev/piko/shared/state/WebDavState.kt#L31-L45)管理 PikPak 存取。所查程式碼未見百度或阿里雲端直轉。Rust 版已有 [PikPak 分享轉存和本機下載](../src/operations.rs)，跨平台轉出應另設入口。

### 建議交付順序

先用受控檔案確認一條真正雲端直轉路徑，再開放單檔、批量和資料夾。播放器可並行做速覽和緩衝提示。自動畫質及跨帳戶功能待量度結果和權限模型明確後再做。
