<h1 align="center">
  <img src="assets/pikpak.png" width="64" height="64" alt=""><br>
  PikPak Rust
</h1>

<p align="center">
  <a href="README.md" lang="en">English</a> | <strong>中文</strong>
</p>

<p align="center">
  <strong>Ubuntu 上的非官方 PikPak 桌面用戶端</strong><br>
  瀏覽檔案時，可以在側欄播放影片，也能從瀏覽器傳送磁力連結到 PikPak。
</p>

<p align="center">
  <a href="#快速開始">快速開始</a> ·
  <a href="docs/guide.zh-Hant.md">使用指南</a> ·
  <a href="#參與開發">參與開發</a>
</p>

![PikPak Rust 顯示資料夾封面和六部影片，右側播放器從 0:29 繼續播放《Still Water》](docs/images/pikpak-rust.png)

*[示範資料庫](docs/guide.zh-Hant.md#致謝)中的《Still Water》從 0:29 續播。按兩下影片即可開啟獨立視窗。*

## 主要功能

- **忘記檔名也能找到影片。** 瀏覽資料夾封面，或按[片長、解像度和副檔名篩選](docs/guide.zh-Hant.md#搜尋與排序)。
- **跳播前先預覽畫面。** 將滑鼠游標停在時間軸上即可預覽。把 SRT 或 WebVTT 檔案拖到影片上即可載入字幕。
- **接續上次的播放進度。** 在 **Continue watching** 選擇未看完的影片，或依資料夾的排序連續播放。可選擇 0.5 至 2 倍速。
- **批次新增雲端下載。** 貼上多個連結或拖入 `.torrent` 檔案。確認儲存位置和重複項目後再送出。下載完成後可從通知直接開啟檔案。
- **管理雲端檔案。** 上傳或下載整個資料夾、還原已刪除的檔案，或[只轉存分享中的指定項目](docs/guide.zh-Hant.md#檔案與分享)。

## 快速開始

請先準備 Ubuntu 桌面環境、PikPak 帳戶、[Rust 1.95 或更新版本](https://rustup.rs/) 和 [PikPak 官方命令列工具](https://mypikpak.com/en-US/cli)。

下載或複製這個儲存庫，然後在專案根目錄執行以下指令，安裝相依套件、編譯並啟動程式。

```bash
sudo apt update
sudo apt install build-essential pkg-config libglib2.0-dev libfontconfig-dev \
	libxkbcommon-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
	gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
	gstreamer1.0-libav glib-networking ca-certificates ffmpeg libnotify-bin \
	desktop-file-utils xdg-utils
cargo build --release --locked
./target/release/pikpak-rust
```

1. 選擇 **Sign in with PikPak**，在瀏覽器中授予讀取權限。
2. 在 **My Drive** 按一下影片縮圖上的播放按鈕，播放器便會在側欄開啟。
3. 如需管理檔案、分享或雲端下載，請在 **Account** 選擇 **Authorize file management and cloud downloads**。如果是操作途中收到授權提示，請在授權後重試該操作。

程式使用獨立的命令列工具設定。如果找不到 `pikpak`，請[指定執行檔路徑](docs/guide.zh-Hant.md#命令列工具與本機資料)。

### 選擇是否安裝到桌面

直接執行程式會保留現有的桌面預設設定。安裝腳本會把 **PikPak Rust** 加入應用程式選單，並**設為目前 Ubuntu 帳戶開啟磁力連結的預設程式**。如需這兩項功能，請以目前登入桌面的使用者執行以下指令。

```bash
bash install.sh
```

如果要在 Ubuntu amd64 建立 Debian 安裝套件，請在編譯完成後執行 `bash package.sh`。腳本會將 `.deb` 檔案存放在 `target/`。安裝套件後，可以自行[設定開啟磁力連結的預設程式](docs/guide.zh-Hant.md#從瀏覽器開啟磁力連結)。

## 參與開發

回報問題時，請提供 Ubuntu 版本、重現步驟和預期結果。請先移除帳戶資料、含簽章的網址、分享密碼和私人追蹤器連結。

本程式使用 Rust、Slint 和 GStreamer 開發。本機測試會模擬 PikPak 命令列工具，無需登入真實帳戶。

```bash
cargo fmt --all -- --check
cargo test --locked
```

[開發指南](AGENTS.md)列出原始碼位置和媒體整合測試的執行方式。

如果 PikPak Rust 對你有幫助，歡迎在 GitHub 上給這個專案一顆星。
