import { icon } from './icons.mjs';
import { repository, site } from './release.mjs';

export function render({ tag, packages, notes, sums }, language) {
  const zh = language === 'zh-Hant';
  const t = (english, chinese) => zh ? chinese : english;
  const base = zh ? '../' : './';
  const canonical = zh ? site + 'zh-Hant/' : site;
  const guide = `${repository}/blob/main/docs/guide${zh ? '.zh-Hant' : ''}.md`;
  const cli = 'https://mypikpak.com/en-US/cli';
  const requirement = t(
    `Before signing in, install the <a href="${cli}">official PikPak CLI ${icon('external')}</a> separately.`,
    `登入前請另行安裝 <a href="${cli}">PikPak 官方命令列工具 ${icon('external')}</a>。`
  );
  const title = t('PikPak Rust — Desktop client for Windows, macOS and Ubuntu', 'PikPak Rust — Windows、macOS 與 Ubuntu 桌面版');
  const description = t(
    'Browse files, stream videos and manage cloud downloads with this unofficial, open-source PikPak client.',
    '瀏覽雲端檔案、串流播放影片、管理下載任務。PikPak Rust 是免費開源的非官方用戶端。'
  );
  const nav = `
    <a href="#features">${t('Features', '功能')}</a>
    <a href="#downloads">${t('Downloads', '下載')}</a>
    <a href="${guide}">${t('User guide', '使用指南')} ${icon('external')}</a>`;
  const brand = `<a class="brand" href="#top"><img src="${base}icon.png" width="36" height="36" alt="">PikPak Rust</a>`;

  const features = [
    ['folders', t('Browse in tabs', '分頁瀏覽'), t(
      'Keep several folders open. Find videos by cover, duration or resolution, even if you forget the filename.',
      '同時開啟多個資料夾。即使忘了檔名，也可以透過封面、片長或解像度找到影片。'
    ), t('tabs-and-local-search', '分頁與本機搜尋')],
    ['film', t('Watch as you browse', '邊看邊找'), t(
      'Play a video in the sidebar, preview scenes on the timeline and pick up where you left off.',
      '在側欄播放影片，沿時間軸預覽片段。下次開啟時，從上次停下的位置繼續觀看。'
    ), t('preview-a-scene', '預覽影片片段')],
    ['cloud', t('Queue cloud downloads', '批次雲端下載'), t(
      'Paste a list of links or drop a torrent file. Check for duplicates and choose a folder before you start.',
      '貼上多個連結或拖入種子檔，先檢查重複項目，再選擇儲存位置並開始下載。'
    ), t('cloud-downloads', '雲端下載')],
  ];
  const platforms = [
    ['windows', 'Windows', 'ZIP', t('Extract the full ZIP and run <code>pikpak-rust.exe</code>.', '完整解壓縮 ZIP 後，開啟 <code>pikpak-rust.exe</code>。')],
    ['macos', 'macOS', 'DMG', t('Open the DMG and drag PikPak Rust to Applications.', '開啟 DMG，將 PikPak Rust 拖入「應用程式」。')],
    ['ubuntu', 'Ubuntu 24.04', 'DEB', t('Open the DEB in App Center and choose Install.', '在應用程式中心開啟 DEB，然後選擇「安裝」。')],
  ];

  function packageLinks([os, name, format, install]) {
    const cpu = os === 'macos'
      ? { arm64: t('Apple silicon', 'Apple 晶片'), x64: 'Intel' }
      : { x64: 'x64', arm64: 'ARM64' };
    const action = t(`Download for ${os === 'ubuntu' ? 'Ubuntu' : name}`, `下載 ${os === 'ubuntu' ? 'Ubuntu' : name} 版`);
    return `<article class="package" id="pkg-${os}" tabindex="-1" data-os="${os}" data-action="${action}">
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
    [t('What do I need to sign in?', '登入前要準備甚麼？'),
      t(`You need a PikPak account and the <a href="${cli}">official PikPak CLI</a>. Install it separately, open PikPak Rust and choose <strong>Sign in with PikPak</strong>. Approve read access in your browser. File changes and cloud downloads require separate permission.`,
        `你需要 PikPak 帳戶，並另行安裝 <a href="${cli}">PikPak 官方命令列工具</a>。開啟 PikPak Rust，選擇 <strong>Sign in with PikPak</strong>，再於瀏覽器授予讀取權限。修改檔案和雲端下載需要額外授權。`)],
    [t('Which build fits my computer?', '如何選擇適合的版本？'),
      t('On a Mac, check About This Mac for an Apple chip or Intel processor. On Windows, check System type under Settings → System → About. Choose x64 for Intel or AMD, and ARM64 for Arm. On Ubuntu 24.04, <code>uname -m</code> shows <code>x86_64</code> for x64 or <code>aarch64</code> for ARM64.',
        '在 Mac 上，請從「關於這台 Mac」查看是 Apple 晶片還是 Intel 處理器。Windows 請到「設定 → 系統 → 關於」查看系統類型。Intel 或 AMD 請選 x64，Arm 請選 ARM64。在 Ubuntu 24.04 執行 <code>uname -m</code>，<code>x86_64</code> 對應 x64，<code>aarch64</code> 對應 ARM64。')],
    [t('Why might I see a security warning?', '為何安裝時會出現安全提示？'),
      t(`The Windows and macOS builds are experimental. Windows packages are unsigned. The Mac app has an ad hoc signature and no Apple notarization, so macOS may block it. Compare your download with the <a href="${sums}">release checksums</a> and keep system protections enabled.`,
        `Windows 和 macOS 版本仍在測試。Windows 套件未經簽署。Mac 版採用臨時簽章，未經 Apple 公證，macOS 可能會阻止啟動。請核對<a href="${sums}">發佈版本校驗碼</a>，並保持系統安全防護開啟。`)],
    [t('Is this an official PikPak app?', '這是 PikPak 官方程式嗎？'),
      t(`PikPak Rust is an independent, open-source project. You can inspect the <a href="${repository}">source code on GitHub</a> and read how it handles <a href="${guide}#cli-and-local-data">local data</a>.`,
        `PikPak Rust 是獨立開發的非官方開源專案。你可以在 <a href="${repository}">GitHub 查看原始碼</a>，或了解程式如何處理<a href="${guide}#命令列工具與本機資料">本機資料</a>。`)],
  ];
  const alt = t('PikPak Rust showing cloud folders and videos while Still Water plays in the sidebar.', 'PikPak Rust 顯示雲端資料夾和影片，側欄正在播放 Still Water。');
  return `<!doctype html>
<html lang="${language}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>${title}</title>
  <meta name="description" content="${description}">
  <meta name="theme-color" content="#fff7e8">
  <link rel="canonical" href="${canonical}">
  <link rel="alternate" hreflang="en" href="${site}">
  <link rel="alternate" hreflang="zh-Hant" href="${site}zh-Hant/">
  <link rel="alternate" hreflang="x-default" href="${site}">
  <meta property="og:type" content="website">
  <meta property="og:title" content="${title}">
  <meta property="og:description" content="${description}">
  <meta property="og:url" content="${canonical}">
  <meta property="og:image" content="${site}app.png">
  <meta property="og:image:alt" content="${alt}">
  <meta property="og:locale" content="${t('en_US', 'zh_HK')}">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" type="image/png" href="${base}icon.png">
  <link rel="preload" as="font" type="font/woff2" href="${base}fonts/plus-jakarta-sans.woff2" crossorigin>
  <link rel="stylesheet" href="${base}style.css">
  <script type="module" src="${base}site.mjs"></script>
</head>
<body id="top">
  <a class="skip" href="#downloads">${t('Skip to downloads', '前往下載區')}</a>
  <div class="intro">
    <header class="wrap">
      ${brand}
      <nav id="navigation" aria-label="${t('Main', '主選單')}">${nav}</nav>
      <div class="tools">
        <a class="language" href="${t('./zh-Hant/', '../')}" hreflang="${t('zh-Hant', 'en')}" lang="${t('zh-Hant', 'en')}">${icon('globe')}${t('繁體中文', 'English')}</a>
        <a class="github-link" href="${repository}" aria-label="${t('Star on GitHub', '在 GitHub 加星')}">${icon('github')}<span>${t('Star on GitHub', '在 GitHub 加星')}</span></a>
        <button class="menu-toggle" aria-controls="navigation" aria-expanded="false" aria-label="${t('Menu', '選單')}">${icon('menu')}${icon('close')}</button>
      </div>
    </header>
  </div>
  <main>
    <div class="showcase">
      <section class="hero" aria-labelledby="headline">
        <div class="sky">
          <a class="release" href="${notes}"><span>${tag}</span>${t('What’s new', '更新內容')} ${icon('arrow')}</a>
          <h1 id="headline">${t('PikPak for&nbsp;desktop', 'PikPak 桌面版')}<span>.</span></h1>
          <p class="lead">${description}</p>
          <div class="actions">
            <a id="primary" class="cta" href="#downloads">${icon('download')}<span>${t('Download PikPak Rust', '下載 PikPak Rust')}</span></a>
            <a class="cta demo-button" href="${base}demo.mp4">${icon('play')}${t('Watch demo', '觀看示範')}</a>
          </div>
          <div class="availability">
            <span id="platform">Windows · macOS · Ubuntu</span>
            <a href="#downloads">${t('All downloads', '所有版本')} ${icon('down')}</a>
          </div>
        </div>
        <a class="preview" href="${base}app.png" aria-label="${t('Open full-size screenshot', '開啟完整截圖')}">
          <img width="1364" height="838" src="${base}app.png" alt="${alt}" fetchpriority="high">
        </a>
      </section>
      <section class="features wrap" id="features" aria-label="${t('Features', '功能')}">
        ${features.map(([glyph, heading, text, hash]) => `<article>
          ${icon(glyph)}
          <h2><a href="${guide}#${hash}">${heading} ${icon('external')}</a></h2>
          <p>${text}</p>
        </article>`).join('')}
      </section>
    </div>
    <section class="wrap downloads" id="downloads" aria-labelledby="download-title">
      <h2 id="download-title">${t('Download PikPak Rust', '下載 PikPak Rust')}</h2>
      <p>${requirement}</p>
      <div class="packages">${platforms.map(packageLinks).join('')}</div>
      <div class="release-links"><a href="${notes}">${tag} ${t('release notes', '發佈說明')} ${icon('external')}</a>
        <a href="${sums}">${t('SHA-256 checksums', 'SHA-256 校驗碼')} ${icon('download')}</a>
      </div>
    </section>
    <section class="wrap faq" id="faq" aria-labelledby="faq-title">
      <h2 id="faq-title">${t('Getting started', '開始使用')}</h2>
      <div>${questions.map(([q, a]) => `<details><summary>${q}${icon('down')}</summary><p>${a}</p></details>`).join('')}</div>
    </section>
  </main>
  <footer class="wrap">
    <div>${brand}<p>${t('An unofficial PikPak client built with Rust.', '以 Rust 開發的非官方 PikPak 用戶端。')}</p></div>
    <div class="footer-links">
      <a href="${guide}">${t('User guide', '使用指南')}</a>
      <a href="${repository}/issues">${t('Report an issue', '回報問題')}</a>
      <a href="${guide}#${t('credits', '致謝')}">${t('Credits', '致謝')}</a>
      <a href="${repository}/blob/main/LICENSE">${t('MIT license', 'MIT 授權')}</a>
    </div>
  </footer>
  <aside class="install-tip" hidden>
    <p role="status">${requirement}</p>
    <button aria-label="${t('Dismiss', '關閉提示')}">${icon('close')}</button>
  </aside>
  <dialog aria-labelledby="demo-title">
    <div><span id="demo-title">${t('Ubuntu demo', 'Ubuntu 操作示範')} · v0.8.1 · 0:16</span>
      <form method="dialog"><button aria-label="${t('Close', '關閉')}" autofocus>${icon('close')}</button></form>
    </div>
    <video controls playsinline preload="none" src="${base}demo.mp4" aria-label="${t('Resuming a video, previewing scenes and switching views in a sample library', '示範繼續播放影片、預覽片段和切換檢視模式')}"></video>
  </dialog>
</body>
</html>
`;
}
