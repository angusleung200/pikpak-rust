import { icon } from './icons.mjs';
import { repository, site } from './release.mjs';

import { alternates, locales } from './locales.mjs';

export function render({ tag, packages, notes, sums }, language) {
  const t = (english, traditional, simplified) =>
    ({ en: english, 'zh-Hant': traditional, 'zh-Hans': simplified })[language];
  const { path, locale, label } = locales[language];
  const base = path ? '../' : './';
  const canonical = site + path;
  const guide = `${repository}/blob/main/docs/guide${path ? '.' + language : ''}.md`;
  const cli = 'https://mypikpak.com/en-US/cli';
  const [major, minor, patch] = tag.slice(1).split('.').map(Number);
  const supports2604 = major > 0 || minor > 17 || (minor === 17 && patch >= 1);
  const ubuntu = supports2604 ? 'Ubuntu 24.04 / 26.04' : 'Ubuntu 24.04';
  const bundled = major > 0 || minor >= 14;
  const requirement = bundled ? t(
    'The official PikPak CLI is included. Open PikPak Rust and sign in with your browser.',
    '已內置 PikPak 官方命令列工具。開啟 PikPak Rust，即可透過瀏覽器登入。',
    '已内置 PikPak 官方命令行工具。打开 PikPak Rust，即可通过浏览器登录。'
  ) : t(
    `Before signing in, install the <a href="${cli}">official PikPak CLI ${icon('external')}</a> separately.`,
    `登入前請另行安裝 <a href="${cli}">PikPak 官方命令列工具 ${icon('external')}</a>。`,
    `登录前请单独安装 <a href="${cli}">PikPak 官方命令行工具 ${icon('external')}</a>。`
  );
  const title = t('PikPak Rust — Desktop client for Windows, macOS and Ubuntu', 'PikPak Rust — Windows、macOS 與 Ubuntu 桌面版', 'PikPak Rust — Windows、macOS 与 Ubuntu 桌面版');
  const description = t(
    'Browse files, stream videos and manage cloud downloads with this unofficial, open-source PikPak client.',
    '瀏覽雲端檔案、串流播放影片、管理下載任務。PikPak Rust 是免費開源的非官方用戶端。',
    '浏览云端文件、在线观看视频、管理下载任务。PikPak Rust 是免费开源的非官方客户端。'
  );
  const nav = `
    <a href="#features">${t('Features', '功能', '功能')}</a>
    <a href="#downloads">${t('Downloads', '下載', '下载')}</a>
    <a href="${guide}">${t('User guide', '使用指南', '使用指南')} ${icon('external')}</a>`;
  const brand = `<a class="brand" href="#top"><img src="${base}icon.png" width="36" height="36" alt="">PikPak Rust</a>`;

  const features = [
    ['folders', t('Browse in tabs', '分頁瀏覽', '标签页浏览'), t(
      'Keep several folders open. Find videos by cover, duration or resolution, even if you forget the filename.',
      '同時開啟多個資料夾。即使忘了檔名，也可以透過封面、片長或解像度找到影片。',
    '同时打开多个文件夹。即使忘了文件名，也可以通过封面、时长或分辨率找到视频。'
    ), t('tabs-and-local-search', '分頁與本機搜尋', '标签页与本地搜索')],
    ['film', t('Watch as you browse', '邊看邊找', '边看边找'), t(
      'Play a video in the sidebar, preview scenes on the timeline and pick up where you left off.',
      '在側欄播放影片，沿時間軸預覽片段。下次開啟時，從上次停下的位置繼續觀看。',
    '在侧边栏播放视频，沿时间轴预览片段。下次打开时，从上次停下的位置继续观看。'
    ), t('preview-a-scene', '預覽影片片段', '预览视频片段')],
    ['cloud', t('Queue cloud downloads', '批次雲端下載', '批量云端下载'), t(
      'Paste a list of links or drop a torrent file. Check for duplicates and choose a folder before you start.',
      '貼上多個連結或拖入種子檔，先檢查重複項目，再選擇儲存位置並開始下載。',
    '粘贴多个链接或拖入种子文件，先检查重复项目，再选择保存位置并开始下载。'
    ), t('cloud-downloads', '雲端下載', '云端下载')],
  ];
  const platforms = [
    ['windows', 'Windows', 'ZIP', t('Extract the full ZIP and run <code>pikpak-rust.exe</code>.', '完整解壓縮 ZIP 後，開啟 <code>pikpak-rust.exe</code>。', '完整解压 ZIP 后，打开 <code>pikpak-rust.exe</code>。')],
    ['macos', 'macOS', 'DMG', t('Open the DMG and drag PikPak Rust to Applications.', '開啟 DMG，將 PikPak Rust 拖入「應用程式」。', '打开 DMG，将 PikPak Rust 拖入「应用程序」。')],
    ['ubuntu', 'Ubuntu', 'DEB', t(
      `On ${ubuntu}, open the DEB in App Center and choose Install.`,
      `適用於 ${ubuntu}。在應用程式中心開啟 DEB，選擇「安裝」。`,
      `适用于 ${ubuntu}。在应用中心打开 DEB，选择“安装”。`
    )],
  ];

  function packageLinks([os, name, format, install]) {
    const cpu = os === 'macos'
      ? { arm64: t('Apple silicon', 'Apple 晶片', 'Apple 芯片'), x64: 'Intel' }
      : { x64: 'x64', arm64: 'ARM64' };
    const action = t(`Download for ${name}`, `下載 ${name} 版`, `下载 ${name} 版`);
    return `<article class="package" id="pkg-${os}" tabindex="-1" data-os="${os}" data-action="${action}" data-system="${os === 'ubuntu' ? ubuntu : ''}">
      <h3>${icon(os)}<span>${name}</span><small>${format}</small></h3>
      <p>${install}</p>
      ${Object.entries(cpu).map(([arch, label]) => {
        const { url, size } = packages[`${os}-${arch}`];
        return `<a class="file" data-arch="${arch}" href="${url}" download
            aria-label="${label} ${size} · ${action} · ${format}">
          <strong>${label}</strong> <span>${size}</span>${icon('download')}
        </a>`;
      }).join('')}
    </article>`;
  }

  const questions = [
    [t('What do I need to sign in?', '登入前要準備甚麼？', '登录前要准备什么？'),
      t(
        `${requirement} Choose <strong>Sign in with PikPak</strong> and approve read access for your account. The official desktop app is optional. File changes and cloud downloads require separate permission.`,
        `${requirement} 選擇 <strong>Sign in with PikPak</strong>，再授予帳戶讀取權限。無須安裝官方桌面程式。修改檔案和雲端下載需要額外授權。`,
        `${requirement} 选择 <strong>Sign in with PikPak</strong>，然后授予账号读取权限。无需安装官方桌面客户端。修改文件和云端下载需要额外授权。`
      )],
    [t('How do I change the app language?', '如何切換程式語言？', '如何切换应用语言？'),
      t(
        'From v0.17.0, choose <strong>English</strong>, <strong>繁體中文</strong> or <strong>简体中文</strong> under <strong>Language</strong> on the sign-in screen. After signing in, open <strong>About</strong> using the ⓘ button. The app remembers your choice.',
        '由 v0.17.0 起，可在登入畫面右上角的 <strong>Language</strong> 選擇 <strong>English</strong>、<strong>繁體中文</strong> 或 <strong>简体中文</strong>。登入後，按頂部的 ⓘ 開啟「關於」即可切換。程式會記住你的選擇。',
        '从 v0.17.0 起，可在登录界面右上角的 <strong>Language</strong> 选择 <strong>English</strong>、<strong>繁體中文</strong> 或 <strong>简体中文</strong>。登录后，点击顶部的 ⓘ 打开“关于”即可切换。应用会记住你的选择。'
      )],
    [t('How do I check for an update?', '如何檢查更新？', '如何检查更新？'),
      t(
        'Open <strong>About</strong> and choose <strong>Check for updates</strong>. From v0.16.0, <strong>Update &amp; restart</strong> downloads, verifies and installs the new version, then reopens the app. Your system may ask for approval. On older versions, finish installation manually once.',
        '開啟 <strong>About</strong>，選擇 <strong>Check for updates</strong>。由 v0.16.0 起，按 <strong>Update &amp; restart</strong> 可自動下載、驗證、安裝新版及重新啟動。系統可能要求授權。舊版用戶首次升級仍需手動完成安裝。',
        '打开 <strong>About</strong>，选择 <strong>Check for updates</strong>。从 v0.16.0 起，点击 <strong>Update &amp; restart</strong> 即可自动下载、验证、安装新版并重启。系统可能要求授权。旧版用户首次升级仍需手动完成安装。'
      )],
    [t('Which build fits my computer?', '如何選擇適合的版本？', '如何选择适合的版本？'),
      t('On a Mac, check About This Mac for an Apple chip or Intel processor. On Windows, check System type under Settings → System → About. Choose x64 for Intel or AMD, and ARM64 for Arm. On Ubuntu, <code>uname -m</code> shows <code>x86_64</code> for x64 or <code>aarch64</code> for ARM64.',
        '在 Mac 上，請從「關於這台 Mac」查看是 Apple 晶片還是 Intel 處理器。Windows 請到「設定 → 系統 → 關於」查看系統類型。Intel 或 AMD 請選 x64，Arm 請選 ARM64。在 Ubuntu 執行 <code>uname -m</code>，<code>x86_64</code> 對應 x64，<code>aarch64</code> 對應 ARM64。', '在 Mac 上，请从「关于这台 Mac」查看是 Apple 芯片还是 Intel 处理器。Windows 请到「设置 → 系统 → 关于」查看系统类型。Intel 或 AMD 请选 x64，Arm 请选 ARM64。在 Ubuntu 运行 <code>uname -m</code>，<code>x86_64</code> 对应 x64，<code>aarch64</code> 对应 ARM64。')],
    [t('Why might I see a security warning?', '為何安裝時會出現安全提示？', '为何安装时会出现安全提示？'),
      t(`The Windows and macOS builds are experimental. Windows packages are unsigned. The Mac app has an ad hoc signature and no Apple notarization, so macOS may block it. Compare your download with the <a href="${sums}">release checksums</a> and keep system protections enabled.`,
        `Windows 和 macOS 版本仍在測試。Windows 套件未經簽署。Mac 版採用臨時簽章，未經 Apple 公證，macOS 可能會阻止啟動。請核對<a href="${sums}">發佈版本校驗碼</a>，並保持系統安全防護開啟。`, `Windows 和 macOS 版本仍在测试。Windows 安装包未经签名。Mac 版采用临时签名，未经 Apple 公证，macOS 可能会阻止启动。请核对<a href="${sums}">发布版本校验码</a>，并保持系统安全防护打开。`)],
    [t('Is this an official PikPak app?', '這是 PikPak 官方程式嗎？', '这是 PikPak 官方应用吗？'),
      t(`PikPak Rust is an independent, open-source project. You can inspect the <a href="${repository}">source code on GitHub</a> and read how it handles <a href="${guide}#cli-and-local-data">local data</a>.`,
        `PikPak Rust 是獨立開發的非官方開源專案。你可以在 <a href="${repository}">GitHub 查看原始碼</a>，或了解程式如何處理<a href="${guide}#命令列工具與本機資料">本機資料</a>。`, `PikPak Rust 是独立开发的非官方开源项目。你可以在 <a href="${repository}">GitHub 查看源代码</a>，或了解应用如何处理<a href="${guide}#命令行工具与本地数据">本地数据</a>。`)],
  ];
  const alt = t('PikPak Rust showing cloud folders and videos while Still Water plays in the sidebar.', 'PikPak Rust 顯示雲端資料夾和影片，側欄正在播放 Still Water。', 'PikPak Rust 显示云端文件夹和视频，侧边栏正在播放 Still Water。');
  return `<!doctype html>
<html lang="${language}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>${title}</title>
  <meta name="description" content="${description}">
  <meta name="theme-color" content="#fff7e8">
  <link rel="canonical" href="${canonical}">
  ${alternates.map(([lang, href]) => `<link rel="alternate" hreflang="${lang}" href="${href}">`).join('\n  ')}
  <link rel="sitemap" type="application/xml" href="${site}sitemap.xml">
  <meta name="robots" content="index,follow,max-image-preview:large">
  <script type="application/ld+json">${JSON.stringify({
    '@context': 'https://schema.org', '@type': 'SoftwareApplication',
    name: 'PikPak Rust', description, url: canonical, inLanguage: language,
    applicationCategory: 'MultimediaApplication', operatingSystem: `Windows, macOS, ${ubuntu}`,
    softwareVersion: tag.slice(1), downloadUrl: canonical + '#downloads',
    screenshot: site + 'app.png', image: site + 'icon.png', isAccessibleForFree: true,
    license: repository + '/blob/main/LICENSE', offers: { '@type': 'Offer', price: 0, priceCurrency: 'USD' },
  })}</script>
  <meta property="og:type" content="website">
  <meta property="og:title" content="${title}">
  <meta property="og:description" content="${description}">
  <meta property="og:url" content="${canonical}">
  <meta property="og:image" content="${site}app.png">
  <meta property="og:image:alt" content="${alt}">
  <meta property="og:locale" content="${locale}">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" type="image/png" href="${base}icon.png">
  <link rel="preload" as="font" type="font/woff2" href="${base}fonts/plus-jakarta-sans.woff2" crossorigin>
  <link rel="stylesheet" href="${base}style.css">
  <script type="module" src="${base}site.mjs"></script>
</head>
<body id="top">
  <a class="skip" href="#downloads">${t('Skip to downloads', '前往下載區', '前往下载区')}</a>
  <div class="intro">
    <header class="wrap">
      ${brand}
      <nav id="navigation" aria-label="${t('Main', '主選單', '主菜单')}">${nav}</nav>
      <div class="tools">
        <details class="language">
          <summary>${icon('globe')}<span>${label}</span>${icon('down')}</summary>
          <div>${Object.entries(locales).filter(([lang]) => lang !== language).map(([lang, other]) =>
            `<a href="${base}${other.path}" hreflang="${lang}" lang="${lang}">${other.label}</a>`).join('')}</div>
        </details>
        <a class="github-link" href="${repository}" aria-label="${t('Star on GitHub', '在 GitHub 加星', '在 GitHub 加星')}">${icon('github')}<span>${t('Star on GitHub', '在 GitHub 加星', '在 GitHub 加星')}</span></a>
        <button class="menu-toggle" aria-controls="navigation" aria-expanded="false" aria-label="${t('Menu', '選單', '菜单')}">${icon('menu')}${icon('close')}</button>
      </div>
    </header>
  </div>
  <main>
    <div class="showcase">
      <section class="hero" aria-labelledby="headline">
        <div class="sky">
          <a class="release" href="${notes}"><span>${tag}</span>${t('What’s new', '更新內容', '更新内容')} ${icon('arrow')}</a>
          <h1 id="headline">${t('PikPak for&nbsp;desktop', 'PikPak 桌面版', 'PikPak 桌面版')}<span>.</span></h1>
          <p class="lead">${description}</p>
          <div class="actions">
            <a id="primary" class="cta" href="#downloads">${icon('download')}<span>${t('Download PikPak Rust', '下載 PikPak Rust', '下载 PikPak Rust')}</span></a>
            <a class="cta demo-button" href="${base}demo.mp4">${icon('play')}${t('Watch demo', '觀看示範', '观看演示')}</a>
          </div>
          <div class="availability">
            <span id="platform">Windows · macOS · Ubuntu</span>
            <a href="#downloads">${t('All downloads', '所有版本', '所有版本')} ${icon('down')}</a>
          </div>
        </div>
        <a class="preview" href="${base}app.png" aria-label="${t('Open full-size screenshot', '開啟完整截圖', '打开完整截屏')}">
          <img width="1364" height="838" src="${base}app.png" alt="${alt}" fetchpriority="high">
        </a>
      </section>
      <section class="features wrap" id="features" aria-label="${t('Features', '功能', '功能')}">
        ${features.map(([glyph, heading, text, hash]) => `<article>
          ${icon(glyph)}
          <h2><a href="${guide}#${hash}">${heading} ${icon('external')}</a></h2>
          <p>${text}</p>
        </article>`).join('')}
      </section>
    </div>
    <section class="wrap downloads" id="downloads" aria-labelledby="download-title">
      <h2 id="download-title">${t('Download PikPak Rust', '下載 PikPak Rust', '下载 PikPak Rust')}</h2>
      <p>${requirement}</p>
      <div class="packages">${platforms.map(packageLinks).join('')}</div>
      <div class="release-links"><a href="${notes}">${tag} ${t('release notes', '發佈說明', '发布说明')} ${icon('external')}</a>
        <a href="${sums}">${t('SHA-256 checksums', 'SHA-256 校驗碼', 'SHA-256 校验码')} ${icon('download')}</a>
      </div>
    </section>
    <section class="wrap faq" id="faq" aria-labelledby="faq-title">
      <h2 id="faq-title">${t('Getting started', '開始使用', '开始使用')}</h2>
      <div>${questions.map(([q, a]) => `<details><summary>${q}${icon('down')}</summary><p>${a}</p></details>`).join('')}</div>
    </section>
  </main>
  <footer class="wrap">
    <div>${brand}<p>${t('An unofficial PikPak client built with Rust.', '以 Rust 開發的非官方 PikPak 用戶端。', '以 Rust 开发的非官方 PikPak 客户端。')}</p></div>
    <div class="footer-links">
      <a href="${guide}">${t('User guide', '使用指南', '使用指南')}</a>
      <a href="${base}sitemap.xml">${t('Sitemap', '網站地圖', '网站地图')}</a>
      <a href="${repository}/issues">${t('Report an issue', '回報問題', '反馈问题')}</a>
      <a href="${guide}#${t('credits', '致謝', '致谢')}">${t('Credits', '致謝', '致谢')}</a>
      <a href="${repository}/blob/main/LICENSE">${t('MIT license', 'MIT 授權', 'MIT 授权')}</a>
    </div>
  </footer>
  <aside class="install-tip" hidden>
    <p role="status">${requirement}</p>
    <button aria-label="${t('Dismiss', '關閉提示', '关闭提示')}">${icon('close')}</button>
  </aside>
  <dialog aria-labelledby="demo-title">
    <div><span id="demo-title">${t('Ubuntu demo', 'Ubuntu 操作示範', 'Ubuntu 操作演示')} · v0.13.0 · 0:16</span>
      <form method="dialog"><button aria-label="${t('Close', '關閉', '关闭')}" autofocus>${icon('close')}</button></form>
    </div>
    <video controls playsinline preload="none" src="${base}demo.mp4" aria-label="${t('Browsing cloud files, previewing scenes and jumping to a moment in the filmstrip', '示範瀏覽雲端檔案、預覽片段和使用膠片速覽跳播', '示范浏览云端文件、预览片段和使用胶片预览跳播')}"></video>
  </dialog>
</body>
</html>
`;
}
