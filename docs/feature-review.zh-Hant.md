# PikPak Rust 0.7.0 功能對照

[English](feature-review.md) | **繁體中文** | [简体中文](feature-review.zh-Hans.md) · Ubuntu · 2026 年 12 月 28 日

> 本文記錄 0.7 版的功能差異。後續變更請參閱 [0.8 新功能](whats-new-0.8.zh-Hant.md)和[目前的使用指南](guide.zh-Hant.md)。

當時建議下一版優先加入**繼續上次播放**和**下載完成後直接開啟檔案**。前者讓使用者無需重新尋找播放位置。後者讓使用者從開啟磁力連結到播放影片，都能在同一個視窗完成。

## 0.7 版的功能差異

| 優先次序 | 功能 | 0.7 版的情況與建議 | 參考資料 |
| --- | --- | --- | --- |
| 高 | 完成通知與任務詳情 | 已支援新增、列出和取消任務。建議追蹤新提交的任務，顯示失敗原因和個別檔案的進度，並在完成後提供開啟檔案或所在資料夾的選項。 | [命令列工具的任務狀態、檔案 ID 和子任務](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md#cloud-download--cloud-add) |
| 高 | 在指定資料夾搜尋 | 原有搜尋涵蓋整個硬碟。建議加入目前資料夾及子資料夾的搜尋範圍，再按類型、片長、解像度或副檔名篩選結果。 | [官方搜尋示範](https://mypikpak.com/en-US/blog/file-search)和[命令列工具指南](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| 高 | 從分享中選取檔案 | 已支援建立和撤銷連結，以及轉存整份分享。建議加入目錄瀏覽、指定檔案轉存和轉存記錄。 | [分享操作指令](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| 中 | 播放模式 | 已支援上一項、下一項、音軌及內嵌字幕。建議加入循環播放、影片比例調整、圖片縮放和旋轉。 | [PikPak PC 2.3.2 播放器介紹](https://mypikpak.com/en-US/blog/pc-multimedia-mixed-player) |
| 中 | 畫質選擇 | 使用者可選擇串流或原始檔案。建議列出各個可用解像度，切換前先檢查片長和跳播功能。 | [命令列工具提供的媒體資料](https://github.com/pikcloud/skills/blob/main/skills/pikpak-cli/SKILL.md) |
| 待確認 | 本機種子檔 | 網頁版可加入檔案，0.7 版僅接受網址和磁力連結。當時本機命令列工具的 `task add` 只列出網址參數，仍需確認是否支援直接傳送種子檔。 | [官方新增任務說明](https://mypikpak.com/en-US/help-center/beginner_tutorial/save_content/margnet_link) |

分享轉存可以指定檔案。建立 BitTorrent 任務時，[PikPak 當時的任務說明](https://mypikpak.com/en-US/help-center/save_files/torrent_magnet/selected_download)指出，建立任務前無法逐一選取檔案。

## 其他建議

- 按帳戶、檔案 ID 和版本儲存播放位置，並提供續播、從頭播放和清除記錄的選項。
- 依資料夾排序自動播放下一項，加入可取消的倒數、播完停止和循環模式。
- 支援 0.5 至 2 倍速、本機 SRT 和 WebVTT 字幕，以及儲存偏好。測試跳播後的字幕同步情況。
- 釘選常用資料夾，記住最近的儲存位置，並保留每次提交磁力連結前的確認步驟。
- 支援批次加入磁力連結、標示重複項目和顯示單一摘要。

## 核對範圍

本次比較涵蓋[播放狀態](../src/workspace/playback.rs)、[雲端操作](../src/operations.rs)、[目錄搜尋](../src/cloud.rs)、[管理視窗](../src/workspace/manage.rs)、官方公開文件和本機命令列工具說明。比較時分別參考桌面版、網頁版和命令列工具的資料，未在 Windows 或 macOS 上逐項實機測試。
