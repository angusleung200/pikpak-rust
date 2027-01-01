<h1 align="center">
  <img src="assets/pikpak.png" width="64" height="64" alt=""><br>
  PikPak Rust
</h1>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/angusleung200/pikpak-rust?color=blue" alt="MIT 授權條款"></a>
  <a href="https://github.com/angusleung200/pikpak-rust/releases/latest"><img src="https://img.shields.io/github/v/release/angusleung200/pikpak-rust?label=pikpak-rust&amp;color=blue" alt="PikPak Rust 最新版本"></a>
  <a href="https://github.com/angusleung200/pikpak-rust/actions/workflows/desktop.yml?query=branch%3Amain+event%3Apush"><img src="https://img.shields.io/github/actions/workflow/status/angusleung200/pikpak-rust/desktop.yml?branch=main&amp;event=push&amp;label=CI%20%28main%29&amp;logo=github" alt="main 分支桌面版建置狀態"></a>
</p>

<p align="center">
  <a href="README.md" lang="en">English</a> | <strong>繁體中文</strong> | <a href="README.zh-Hans.md" lang="zh-Hans">简体中文</a>
</p>

<p align="center">
  <strong>非官方 PikPak 桌面用戶端</strong><br>
  Windows · macOS · Ubuntu 24.04 / 26.04<br>
  在側欄播放影片時，仍可瀏覽其他資料夾。貼上連結或拖入種子檔即可新增雲端下載。
</p>

<p align="center">
  <a href="https://angusleung200.github.io/pikpak-rust/zh-Hant/"><strong>網站與下載</strong></a> ·
  <a href="https://angusleung200.github.io/pikpak-rust/demo.mp4">觀看 16 秒示範</a> ·
  <a href="#快速開始">快速開始</a> ·
  <a href="docs/guide.zh-Hant.md">使用指南</a> ·
  <a href="#參與開發">參與開發</a>
</p>

![PikPak Rust 顯示資料夾封面和六部影片，右側播放器從 0:29 繼續播放《Still Water》](docs/images/pikpak-rust.png)

*[示範資料庫](docs/guide.zh-Hant.md#致謝)中的《Still Water》從 0:29 續播。按兩下影片即可開啟獨立視窗。*

## 快速開始

**登入只需要 PikPak 帳戶和瀏覽器。** 由 v0.14.0 起，Windows、macOS 和 Ubuntu 安裝套件已內置 [PikPak 官方命令列工具](https://mypikpak.com/en-US/cli)及 GStreamer。無須另裝官方桌面程式，也無須在終端機執行指令。

### 下載安裝套件

[下載頁面](https://angusleung200.github.io/pikpak-rust/zh-Hant/)會根據瀏覽器提供的系統和處理器資料建議合適的套件。如需[自行選擇版本](https://angusleung200.github.io/pikpak-rust/zh-Hant/#downloads)，Intel 或 AMD 處理器請選 **x64**，Arm 處理器請選 **ARM64**。Mac 用戶可先查看「關於這台 Mac」，再選 **Apple 晶片** 或 **Intel**。

Windows 和 macOS 版本仍在測試。Windows 執行檔未經簽署。Mac 版採用臨時簽章，未經 Apple 公證。

| 選擇系統 | 安裝方式 |
| --- | --- |
| [Windows](https://angusleung200.github.io/pikpak-rust/zh-Hant/#pkg-windows) | 將整個 ZIP 解壓縮到新資料夾。所有 DLL 和 `runtime` 資料夾須與 `pikpak-rust.exe` 放在同一目錄。 |
| [macOS](https://angusleung200.github.io/pikpak-rust/zh-Hant/#pkg-macos) | 開啟 DMG，將 **PikPak Rust** 拖入「應用程式」。 |
| [Ubuntu 24.04 / 26.04](https://angusleung200.github.io/pikpak-rust/zh-Hant/#pkg-ubuntu) | 在應用程式中心開啟 DEB，然後選擇「安裝」。安裝時可能需要連線取得系統相依套件。Ubuntu 26.04 請使用 v0.17.1 或更新版本。 |

如需其他版本或對應的 `SHA256SUMS` 校驗檔，請前往 [GitHub Releases](https://github.com/angusleung200/pikpak-rust/releases)。[套件選擇指南](docs/guide.zh-Hant.md#選擇安裝套件)列出六款套件的檔名結尾。

### 首次啟動

登入前，在右上角的 **Language** 選擇 **English**、**繁體中文** 或 **简体中文**。登入後，按頂部的 ⓘ 開啟 **關於**，即可更改 **語言**。變更即時生效，並會保存在這台電腦。

開啟 **PikPak Rust**。Windows 用戶請在解壓縮後的資料夾執行 `pikpak-rust.exe`。

1. 選擇 **Sign in with PikPak**，再於瀏覽器授予讀取權限。
2. 在 **My Drive** 按一下影片縮圖上的播放按鈕，播放器便會在側欄開啟。
3. 如需管理檔案、分享或雲端下載，請在 **Account** 選擇 **Authorize file management and cloud downloads**。授權後再試一次原來的操作。

如無法啟動命令列工具，請[檢查執行檔路徑](docs/guide.zh-Hant.md#無法啟動命令列工具)。如無法播放影片，請[檢查播放元件](docs/guide.zh-Hant.md#內置播放元件)。

### 版本更新

由 v0.16.0 起，按 **Update & restart** 即可自動下載、驗證及安裝新版，然後重新啟動 PikPak Rust。系統可能要求授權。如想稍後安裝，可按 **Download only**。舊版用戶可參閱[首次升級步驟](docs/guide.zh-Hant.md#檢查更新)。

## 主要功能

- **同時瀏覽多個資料夾。** [使用分頁及本機搜尋](docs/guide.zh-Hant.md#分頁與本機搜尋)，亦可跨資料夾[檢查重複檔案](docs/guide.zh-Hant.md#檢查重複檔案)。
- **快速尋找片段。** 按 **G** 開啟[膠片速覽](docs/guide.zh-Hant.md#速覽與播放快取)。時間軸會顯示快取範圍，也可啟用最高 1080p 的自動畫質。
- **忘記檔名也能找到影片。** 瀏覽資料夾封面，或按[片長、解像度和副檔名篩選](docs/guide.zh-Hant.md#搜尋與排序)。
- **跳播前先預覽畫面。** 影片預設以 **1080p** 播放，你仍可在播放器設定選擇 **Original** 原畫。[時間軸縮圖](docs/guide.zh-Hant.md#預覽影片片段)則優先從最低可用解像度載入，並按帳戶快取。把 SRT 或 WebVTT 檔案拖到影片上即可載入字幕。
- **接續上次的播放進度。** 在 **Continue watching** 選擇未看完的影片。跳播期間斷線，可按 [**Try again** 重試](docs/guide.zh-Hant.md#繼續播放與自動連播)。你可以依資料夾的排序連續播放，支援定位的串流可選擇 0.5 至 2 倍速。
- **批次新增雲端下載。** 貼上多個連結或拖入 `.torrent` 檔案。確認儲存位置和重複項目後再送出。下載完成後可從通知直接開啟檔案。
- **追蹤本機傳輸。** 在 [Transfers](docs/guide.zh-Hant.md#本機傳輸) 排隊上傳或下載多個檔案和資料夾，隨時暫停、繼續、重試失敗項目，或開啟已下載的檔案。
- **整理檔案。** 拖到資料夾或分頁、複製貼上、預覽批次改名，或一次還原多個已刪除項目。從[本機索引](docs/guide.zh-Hant.md#分頁與本機搜尋)找出已加星號和最近加入的檔案。
- **管理雲端檔案。** 上傳或下載整個資料夾、還原已刪除的檔案，或[只轉存分享中的指定項目](docs/guide.zh-Hant.md#檔案與分享)。

## 在 Ubuntu 編譯

如果已安裝 DEB 套件，請直接前往[首次啟動](#首次啟動)。

直接執行 Cargo 編譯的程式仍需[另行安裝命令列工具](https://mypikpak.com/en-US/cli)。打包腳本會下載並驗證官方工具。離線打包請參閱[打包說明](AGENTS.md#desktop-packages)。

請先安裝 [Rust 1.95 或更新版本](https://rustup.rs/)。

下載或複製這個儲存庫，然後在專案根目錄執行以下指令，安裝相依套件、編譯並啟動程式。

```bash
sudo apt update
sudo apt install curl ca-certificates build-essential pkg-config python3 dpkg-dev libglib2.0-dev libfontconfig-dev \
	libxkbcommon-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
	gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
	gstreamer1.0-libav gstreamer1.0-alsa libsoup-3.0-0 glib-networking ffmpeg libnotify-bin \
	desktop-file-utils xdg-utils
cargo build --release --locked
./target/release/pikpak-rust
```

### 選擇是否安裝到 Ubuntu 桌面

直接執行程式會保留現有的桌面預設設定。安裝腳本會把 **PikPak Rust** 加入應用程式選單，並**設為目前 Ubuntu 帳戶開啟磁力連結的預設程式**。如需這兩項功能，請以目前登入桌面的使用者執行以下指令。

```bash
bash install.sh
```

如果要在 Ubuntu amd64 或 arm64 建立 Debian 安裝套件，請在編譯完成後執行 `bash package.sh`。腳本會將 `.deb` 檔案存放在 `target/`。安裝套件後，可以自行[設定開啟磁力連結的預設程式](docs/guide.zh-Hant.md#從瀏覽器開啟磁力連結)。

安裝 Ubuntu 套件後，可執行 `pikpak-rust --check-bundle`，毋須登入即可檢查內置命令列工具及播放元件。

## 參與開發

請先建立分支副本（Fork），再向 `main` 提交合併請求（Pull Request）。只有儲存庫擁有者能直接推送或合併變更。

回報問題時，請提供作業系統版本、處理器架構、重現步驟和預期結果。請先移除帳戶資料、含簽章的網址、分享密碼和私人追蹤器連結。

本程式使用 Rust、Slint 和 GStreamer 開發。本機測試會模擬 PikPak 命令列工具，無需登入真實帳戶。

```bash
cargo fmt --all -- --check
cargo test --locked
```

[開發指南](AGENTS.md)列出原始碼位置和媒體整合測試的執行方式。長關鍵影格間距的跳播測試會自行產生 HEVC 傳輸串流，需要具備 `libx265` 的 FFmpeg、GStreamer 的 `tsdemux` 及 HEVC 解碼器。

如果 PikPak Rust 對你有幫助，歡迎在 GitHub 上給這個專案一顆星。

## 授權條款

PikPak Rust 的原創程式碼採用 [MIT 授權條款](LICENSE)。第三方套件、[PikPak 圖示及截圖中的相片](docs/guide.zh-Hant.md#致謝)仍受各自的授權條款規範。
