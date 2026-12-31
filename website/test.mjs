import test from 'node:test';
import assert from 'node:assert/strict';
import { detectDevice, identify } from './public/platform.mjs';
import { readRelease, repository } from './release.mjs';
import { render } from './page.mjs';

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
    assets: names.map(name => ({
      name, state: 'uploaded', size: 12345678,
      browser_download_url: `${repository}/releases/download/v1.2.3/${name}`,
    })),
  };
}

test('both static pages link directly to every installer and checksum file', () => {
  const data = release();
  const info = readRelease(data);
  for (const lang of ['en', 'zh-Hant']) {
    const html = render(info, lang);
    assert.ok(html.includes(`<html lang="${lang}">`));
    assert.equal(html.match(/class="file"/g).length, 6);
    for (const { browser_download_url } of data.assets) {
      assert.ok(html.includes(`href="${browser_download_url}"`));
    }
    assert.ok(html.includes(lang === 'en' ? 'href="./zh-Hant/"' : 'href="../"'));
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
