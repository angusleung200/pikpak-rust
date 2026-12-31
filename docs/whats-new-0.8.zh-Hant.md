# PikPak Rust 0.8 新功能

[English](whats-new-0.8.md) | **繁體中文** | [简体中文](whats-new-0.8.zh-Hans.md) · [使用指南](guide.zh-Hant.md) · [快速開始](../README.zh-Hant.md#快速開始)

## 播放器

| 目標 | 操作 |
| --- | --- |
| 繼續播放 | 重新開啟影片或在 **Continue watching** 選擇影片。按 **Start over** 可從頭播放。你可以移除個別項目或清除所有記錄。 |
| 選擇另一集 | 開啟 **Playlist**，依資料夾的排序查看影片和音訊。 |
| 自動連播或循環播放 | 在 **Settings** 選擇 **Auto next**、**Stop after item**、**Repeat one** 或 **Loop playlist**。在五秒倒數期間，可取消或立即播放下一項。 |
| 調整速度 | 在 **Settings** 選擇 0.5×、0.75×、1×、1.25×、1.5× 或 2×。程式會按帳戶記住速度、播放模式和畫面比例。 |
| 加入外掛字幕 | 將 UTF-8 編碼的 SRT 或 WebVTT 檔案拖到影片上，或在 **Settings** 選擇 **Load SRT or VTT…**。跳播時字幕會同步更新，切換影片後會卸載。 |
| 切換畫質 | 0.8.5 會優先以 **1080p** 播放。如 PikPak 提供原畫，仍可選擇 **Original**。在 **Settings** 選擇解像度後即可在原來的位置直接切換，無需再次確認。預覽會優先使用最低可用解像度。 |
| 載入畫面 | 載入時可先顯示封面或附近影格，並在資料可用時顯示緩衝進度和讀取速度。 |
| 調整畫面 | 影片可保持比例、裁切填滿或拉伸。使用滾輪或按鈕縮放圖片，拖曳即可平移。每次旋轉 90 度，按縮放百分比可還原大小。 |

**Allow full temporary downloads** 預設關閉，開啟另一個檔案時會重設。啟用後，如果所選串流無法直接跳播，播放器可以將整部影片以該畫質下載到私人暫存資料夾，再由 FFmpeg 重新封裝，無需重新編碼。選擇 **Cancel** 可中途停止。正常關閉播放器或切換檔案時，程式會移除暫存副本。

## 搜尋與常用位置

- 開啟篩選選單，按名稱搜尋整個硬碟或目前資料夾及其子資料夾。將名稱留空可篩選目前資料夾。可同時設定檔案類型、片長、解像度和副檔名，例如 `mp4, mkv`。缺少片長或解像度資料的檔案不會符合該項最低要求。
- 用滑鼠右鍵按一下資料夾，選擇 **Pin folder** 即可釘選。按捷徑旁的 × 可取消釘選。儲存位置選單會保留最近使用的六個資料夾。

## 下載與分享

- 在 **Cloud download** 每行貼上一個磁力連結、HTTP 或 HTTPS 網址。送出前請檢查儲存位置，以及標示為重複或無效的行號。如果只有部分項目成功，表單會保留其餘連結，方便重試。
- 選擇 **Add .torrent…**、將種子檔拖到主視窗，或在 Ubuntu 中用 PikPak Rust 開啟檔案。程式會在本機建立磁力連結。送出前請檢查連結是否含有私人追蹤器通行碼。能否取得內容取決於格式和來源。
- 在完成通知中選擇 **Open**，或在 **Downloads** 選擇 **Details** 查看個別檔案的進度及儲存位置。同一批任務只會顯示一則摘要。關閉程式後會暫停檢查進度，重新登入同一帳戶時會繼續檢查。
- 在 **My shares** 選擇 **Save a share**，輸入分享連結和所需密碼。按 **Browse and select files…** 可跨資料夾和分頁勾選項目，也可選擇 **Save all**。開啟 **Saved history** 即可查看轉存記錄。

[官方命令列工具指南](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md)列出了檔案和分享操作。逐一選取檔案的功能適用於分享轉存。種子下載則受 [PikPak 的任務規則](https://mypikpak.com/en-US/help-center/save_files/torrent_magnet/selected_download)限制。
