import test from 'node:test';
import assert from 'node:assert/strict';
import { detectDevice, identify } from './public/platform.mjs';
import { readRelease, repository, updateFeed } from './release.mjs';
import { render } from './page.mjs';
import { locales, alternates, sitemap } from './locales.mjs';
import { site } from './release.mjs';

for (const [platform, os] of [['Windows', 'windows'], ['macOS', 'macos'], ['Linux', 'ubuntu']]) {
  for (const [architecture, arch] of [['x86', 'x64'], ['arm', 'arm64']]) {
    test(`client hints select ${os} ${arch}`, async () => {
      const device = await detectDevice({
        userAgentData: { platform, getHighEntropyValues: async () => ({ architecture, bitness: '64' }) },
      });
      assert.deepEqual(device, { os, arch });
    });
  }
}

test('legacy browsers need explicit CPU evidence', () => {
  assert.deepEqual(identify({ userAgent: 'Windows NT 10.0; Win64; x64' }), { os: 'windows', arch: 'x64' });
  assert.deepEqual(identify({ platform: 'Linux aarch64' }), { os: 'ubuntu', arch: 'arm64' });
  assert.deepEqual(identify({ platform: 'Win32' }), { os: 'windows' });
  assert.deepEqual(identify({ platform: 'MacIntel', userAgent: 'Macintosh; Intel Mac OS X 10_15_7' }), { os: 'macos' });
});

test('unknown, mobile and tablet browsers keep all choices', () => {
  for (const device of [
    {}, { userAgent: 'Linux; Android 14' }, { userAgent: 'iPhone' },
    { userAgent: 'X11; CrOS x86_64', platform: 'Linux x86_64' },
    { platform: 'MacIntel', maxTouchPoints: 5 },
  ]) assert.deepEqual(identify(device), {});
});

test('denied hints and unsupported CPUs do not select a file', async () => {
  assert.deepEqual(await detectDevice({
    platform: 'Win32', userAgent: 'Windows NT 10.0; Win64; x64',
    userAgentData: { platform: 'Windows', getHighEntropyValues: async () => { throw Error('denied'); } },
  }), { os: 'windows' });
  for (const hints of [{ architecture: 'arm', bitness: '32' }, { architecture: 'riscv' }]) {
    assert.deepEqual(identify({ platform: 'Linux' }, hints), { os: 'ubuntu' });
  }
});

function release() {
  const names = [
    'pikpak-rust-1.2.3-windows-x86_64.zip', 'pikpak-rust-1.2.3-windows-arm64.zip',
    'pikpak-rust-1.2.3-macos-arm64.dmg', 'pikpak-rust-1.2.3-macos-x86_64.dmg',
    'pikpak-rust_1.2.3_amd64.deb', 'pikpak-rust_1.2.3_arm64.deb', 'SHA256SUMS',
  ];
  return {
    tag_name: 'v1.2.3',
    assets: names.map((name, index) => ({
      name, state: 'uploaded', size: 12345678 + index, digest: 'sha256:' + String(index).repeat(64),
      browser_download_url: `${repository}/releases/download/v1.2.3/${name}`,
    })),
  };
}

test('desktop update feed maps all six exact sizes and digests within the legacy limit', () => {
  const source = release();
  const body = updateFeed(readRelease(source));
  assert.ok(Buffer.byteLength(body) <= 1024);
  const { version, packages } = JSON.parse(body);
  assert.equal(version, '1.2.3');
  const keys = ['windows-x64','windows-arm64','macos-arm64','macos-x64','ubuntu-x64','ubuntu-arm64'];
  assert.equal(Object.keys(packages).length, keys.length);
  keys.forEach((key, i) => assert.deepEqual(packages[key], {
    bytes: source.assets[i].size, sha256: source.assets[i].digest.slice(7),
  }));
  for (const digest of [undefined, 'md5:abc', 'sha256:' + 'z'.repeat(64)]) {
    source.assets[1].digest = digest;
    assert.throws(() => readRelease(source), /SHA-256/);
  }
});

test('every translation links to all installers, checksums and alternate languages', () => {
  const data = release();
  const info = readRelease(data);
  for (const lang of ['en', 'zh-Hant', 'zh-Hans']) {
    const html = render(info, lang);
    assert.ok(html.includes(`<html lang="${lang}">`));
    assert.equal(html.match(/class="file"/g).length, 6);
    for (const { browser_download_url } of data.assets) {
      assert.ok(html.includes(`href="${browser_download_url}"`));
    }
    assert.ok(!html.includes('undefined'));
    assert.ok(html.includes(`rel="canonical" href="${site}${locales[lang].path}"`));
    for (const [alternate, url] of alternates) {
      assert.ok(html.includes(`rel="alternate" hreflang="${alternate}" href="${url}"`));
      if (alternate === lang || alternate === 'x-default') continue;
      const base = lang === 'en' ? './' : '../';
      assert.ok(html.includes(`href="${base}${locales[alternate].path}" hreflang="${alternate}"`));
    }
    const structured = JSON.parse(html.match(/<script type="application\/ld\+json">(.*?)<\/script>/s)[1]);
    assert.equal(structured.inLanguage, lang);
    assert.equal(structured.softwareVersion, '1.2.3');
  }
});

test('Ubuntu 26.04 is offered only with compatible DEBs and keeps both CPU links', () => {
  const info = readRelease(release());
  for (const lang of ['en', 'zh-Hant', 'zh-Hans']) {
    for (const tag of ['v0.17.0', 'v0.17.1', 'v0.18.0', 'v1.0.0']) {
      const html = render({ ...info, tag }, lang);
      assert.equal(html.includes('Ubuntu 24.04 / 26.04'), tag !== 'v0.17.0');
      assert.ok(html.includes('Ubuntu 24.04'));
      for (const arch of ['x64', 'arm64']) {
        assert.ok(html.includes(info.packages[`ubuntu-${arch}`].url));
      }
    }
  }
});

test('the download instructions change only when the bundled release is published', () => {
  const releaseInfo = readRelease(release());
  for (const [lang, text] of [
    ['en', 'The official PikPak CLI is included'],
    ['zh-Hant', '已內置 PikPak 官方命令列工具'],
    ['zh-Hans', '已内置 PikPak 官方命令行工具'],
  ]) {
    for (const tag of ['v0.13.0', 'v0.14.0', 'v1.0.0']) {
      const html = render({ ...releaseInfo, tag }, lang);
      assert.equal(html.includes(text), tag !== 'v0.13.0');
      assert.equal(html.includes('https://mypikpak.com/en-US/cli'), tag === 'v0.13.0');
    }
  }
});

test('each sitemap entry includes all three languages and the default', () => {
  const xml = sitemap();
  assert.equal(xml.match(/<loc>/g).length, 3);
  assert.equal(xml.match(/<xhtml:link/g).length, 12);
  for (const data of Object.values(locales)) {
    assert.ok(xml.includes(`<loc>${site}${data.path}</loc>`));
  }
});

test('never publish partial, pre-release or redirected assets', () => {
  const data = release();
  for (const changes of [{ draft: true }, { prerelease: true }, { tag_name: 'latest' }, { assets: data.assets.slice(1) }]) {
    assert.throws(() => readRelease({ ...data, ...changes }));
  }
  data.assets[0].browser_download_url = 'https://example.invalid/installer.zip';
  assert.throws(() => readRelease(data));
});
