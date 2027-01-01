<h1 align="center">
  <img src="assets/pikpak.png" width="64" height="64" alt=""><br>
  PikPak Rust
</h1>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/angusleung200/pikpak-rust?color=blue" alt="MIT 许可协议"></a>
  <a href="https://github.com/angusleung200/pikpak-rust/releases/latest"><img src="https://img.shields.io/github/v/release/angusleung200/pikpak-rust?label=pikpak-rust&amp;color=blue" alt="PikPak Rust 最新版本"></a>
  <a href="https://github.com/angusleung200/pikpak-rust/actions/workflows/desktop.yml?query=branch%3Amain+event%3Apush"><img src="https://img.shields.io/github/actions/workflow/status/angusleung200/pikpak-rust/desktop.yml?branch=main&amp;event=push&amp;label=CI%20%28main%29&amp;logo=github" alt="main 分支桌面版建置状态"></a>
</p>

<p align="center">
  <a href="README.md" lang="en">English</a> | <a href="README.zh-Hant.md" lang="zh-Hant">繁體中文</a> | <strong>简体中文</strong>
</p>

<p align="center">
  <strong>非官方 PikPak 桌面客户端</strong><br>
  Windows · macOS · Ubuntu 24.04 / 26.04<br>
  在侧边栏播放视频时，仍可浏览其他文件夹。粘贴链接或拖入种子文件即可添加云端下载任务。
</p>

<p align="center">
  <a href="https://angusleung200.github.io/pikpak-rust/zh-Hans/"><strong>网站与下载</strong></a> ·
  <a href="https://angusleung200.github.io/pikpak-rust/demo.mp4">观看 16 秒演示</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="docs/guide.zh-Hans.md">使用指南</a> ·
  <a href="#参与开发">参与开发</a>
</p>

![PikPak Rust 显示文件夹封面和六部视频，右侧播放器从 0:29 继续播放《Still Water》](docs/images/pikpak-rust.png)

*[示例媒体库](docs/guide.zh-Hans.md#致谢)中的《Still Water》从 0:29 续播。双击视频即可打开独立窗口。*

## 快速开始

**登录只需 PikPak 账号和浏览器。** 从 v0.14.0 起，Windows、macOS 和 Ubuntu 安装包已内置 [PikPak 官方命令行工具](https://mypikpak.com/en-US/cli) 和 GStreamer。无需另装官方桌面客户端，也无需在终端运行命令。

### 下载安装包

[下载页面](https://angusleung200.github.io/pikpak-rust/zh-Hans/)会根据浏览器提供的系统和处理器信息推荐合适的安装包。如需[自行选择版本](https://angusleung200.github.io/pikpak-rust/zh-Hans/#downloads)，Intel 或 AMD 处理器请选 **x64**，Arm 处理器请选 **ARM64**。Mac 用户可先查看「关于这台 Mac」，再选 **Apple 芯片** 或 **Intel**。

Windows 和 macOS 版本仍在测试。Windows 可执行文件未经签名。Mac 版采用临时签名，未经 Apple 公证。

| 选择系统 | 安装方式 |
| --- | --- |
| [Windows](https://angusleung200.github.io/pikpak-rust/zh-Hans/#pkg-windows) | 将整个 ZIP 解压缩到新文件夹。所有 DLL 和 `runtime` 文件夹应与 `pikpak-rust.exe` 放在同一目录。 |
| [macOS](https://angusleung200.github.io/pikpak-rust/zh-Hans/#pkg-macos) | 打开 DMG，将 **PikPak Rust** 拖入「应用程序」。 |
| [Ubuntu 24.04 / 26.04](https://angusleung200.github.io/pikpak-rust/zh-Hans/#pkg-ubuntu) | 在应用中心打开 DEB，然后选择「安装」。安装时可能需要联网获取系统依赖项。Ubuntu 26.04 请使用 v0.17.1 或更高版本。 |

如需其他版本或对应的 `SHA256SUMS` 校验文件，请前往 [GitHub Releases](https://github.com/angusleung200/pikpak-rust/releases)。[安装包选择指南](docs/guide.zh-Hans.md#选择安装包)列出六款安装包的文件名后缀。

### 首次启动

登录前，在右上角的 **Language** 选择 **English**、**繁體中文** 或 **简体中文**。登录后，点击顶部的 ⓘ 打开 **关于**，即可更改 **语言**。更改立即生效，并保存在这台电脑上。

打开 **PikPak Rust**。Windows 用户请在解压后的文件夹中运行 `pikpak-rust.exe`。

1. 选择 **Sign in with PikPak**，然后在浏览器中授予读取权限。
2. 在 **My Drive** 点击视频缩略图上的播放按钮，播放器便会在侧边栏打开。
3. 如需管理文件、分享或云端下载，请在 **Account** 选择 **Authorize file management and cloud downloads**。授权后再试一次原来的操作。

如无法启动命令行工具，请[检查可执行文件路径](docs/guide.zh-Hans.md#无法启动命令行工具)。如无法播放视频，请[检查播放组件](docs/guide.zh-Hans.md#内置播放组件)。

### 版本更新

从 v0.16.0 起，点击 **Update & restart** 即可自动下载、验证并安装新版，然后重启 PikPak Rust。系统可能要求授权。如需稍后安装，可点击 **Download only**。旧版用户请参阅[首次升级步骤](docs/guide.zh-Hans.md#检查更新)。

## 主要功能

- **同时浏览多个文件夹。** [使用标签页及本地搜索](docs/guide.zh-Hans.md#标签页与本地搜索)，也可跨文件夹[检查重复文件](docs/guide.zh-Hans.md#检查重复文件)。
- **快速寻找片段。** 按 **G** 打开[胶片预览](docs/guide.zh-Hans.md#速览与播放缓存)。时间轴会显示缓存范围，也可启用最高 1080p 的自动画质。
- **忘记文件名也能找到视频。** 浏览文件夹封面，或按[时长、分辨率和扩展名筛选](docs/guide.zh-Hans.md#搜索与排序)。
- **跳转前预览画面。** 视频默认以 **1080p** 播放，你仍可在播放器设置选择 **Original** 原画。[时间轴缩略图](docs/guide.zh-Hans.md#预览视频片段)则优先从最低可用分辨率加载，并按账号缓存。把 SRT 或 WebVTT 文件拖到视频上即可加载字幕。
- **接续上次的播放进度。** 在 **Continue watching** 选择未看完的视频。跳转期间断线，可按 [**Try again** 重试](docs/guide.zh-Hans.md#继续播放与自动连播)。你可以按文件夹的排序连续播放，支持定位的流媒体可选择 0.5 至 2 倍速。
- **批量添加云端下载任务。** 粘贴多个链接或拖入 `.torrent` 文件。确认保存位置和重复项后再提交。下载完成后可从通知直接打开文件。
- **追踪本地传输。** 在 [Transfers](docs/guide.zh-Hans.md#本地传输) 排队上传或下载多个文件和文件夹，随时暂停、继续、重试失败项目，或打开已下载的文件。
- **整理文件。** 拖到文件夹或标签页、复制粘贴、预览批量改名，或一次还原多个已删除项目。从[本地索引](docs/guide.zh-Hans.md#标签页与本地搜索)找出已加星标和最近加入的文件。
- **管理云端文件。** 上传或下载整个文件夹、还原已删除的文件，或[只转存分享中的指定项目](docs/guide.zh-Hans.md#文件与分享)。

## 在 Ubuntu 编译

如果已通过 DEB 安装，请直接前往[首次启动](#首次启动)。

直接运行 Cargo 编译的程序仍需[单独安装命令行工具](https://mypikpak.com/en-US/cli)。打包脚本会下载并验证官方工具。离线打包请参阅[打包说明](AGENTS.md#desktop-packages)。

请先安装 [Rust 1.95 或更新版本](https://rustup.rs/)。

下载或克隆这个代码仓库，然后在项目根目录运行以下命令，安装依赖项、编译并启动应用。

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

### 选择是否安装到 Ubuntu 桌面

直接运行程序会保留现有的桌面默认设置。安装脚本会把 **PikPak Rust** 加入应用程序菜单，并**设为目前 Ubuntu 账号打开磁力链接的默认应用**。如需这两项功能，请以目前登录桌面的用户运行以下命令。

```bash
bash install.sh
```

如果要在 Ubuntu amd64 或 arm64 创建 Debian 安装包，请在编译完成后运行 `bash package.sh`。脚本会将 `.deb` 文件存放在 `target/`。安装完成后，可以自行[设置打开磁力链接的默认应用](docs/guide.zh-Hans.md#从浏览器打开磁力链接)。

安装 Ubuntu 软件包后，可运行 `pikpak-rust --check-bundle`，无需登录即可检查内置命令行工具和播放组件。

## 参与开发

请先创建分支副本（Fork），再向 `main` 提交合并请求（Pull Request）。只有代码仓库拥有者能直接推送或合并变更。

反馈问题时，请提供操作系统版本、处理器架构、重现步骤和预期结果。请先移除账号数据、含签名的网址、分享密码和私人追踪器链接。

本应用使用 Rust、Slint 和 GStreamer 开发。本地测试会模拟 PikPak 命令行工具，无需登录真实账号。

```bash
cargo fmt --all -- --check
cargo test --locked
```

[开发指南](AGENTS.md)列出源代码位置和媒体集成测试的运行方式。长关键帧间距的跳转测试会自行产生 HEVC 传输流，需要具备 `libx265` 的 FFmpeg、GStreamer 的 `tsdemux` 及 HEVC 解码器。

如果 PikPak Rust 对你有帮助，欢迎在 GitHub 上给这个项目一颗星。

## 许可协议

PikPak Rust 的原创代码采用 [MIT 许可协议](LICENSE)。第三方依赖项、[PikPak 图标及截图中的相片](docs/guide.zh-Hans.md#致谢)仍受各自的许可协议规范。
