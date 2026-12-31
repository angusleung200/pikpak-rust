export const repository = 'https://github.com/angusleung200/pikpak-rust';
export const site = 'https://angusleung200.github.io/pikpak-rust/';

// Build from one complete, published release. Keep the last successful site
// online if a release is still uploading or its packaging convention changes.
export function readRelease({ tag_name: tag, draft, prerelease, assets }) {
  if (draft || prerelease || !/^v\d+\.\d+\.\d+$/.test(tag)) {
    throw new Error('Expected a stable vX.Y.Z release');
  }
  const version = tag.slice(1);
  function file(name) {
    const asset = assets.find(item => item.name === name);
    const url = `${repository}/releases/download/${tag}/${name}`;
    if (asset?.state !== 'uploaded' || asset.browser_download_url !== url
        || !Number.isSafeInteger(asset.size) || asset.size <= 0) {
      throw new Error(`Missing or invalid release asset: ${name}`);
    }
    if (!/^sha256:[0-9a-f]{64}$/.test(asset.digest)) {
      throw new Error(`Missing or invalid SHA-256 for ${name}`);
    }
    return { url, size: `${(asset.size / 1e6).toFixed(1)} MB`, bytes: asset.size, sha256: asset.digest.slice(7) };
  }
  const packages = {};
  for (const arch of ['x64', 'arm64']) {
    const cpu = arch === 'x64' ? 'x86_64' : 'arm64';
    packages[`windows-${arch}`] = file(`pikpak-rust-${version}-windows-${cpu}.zip`);
    packages[`macos-${arch}`] = file(`pikpak-rust-${version}-macos-${cpu}.dmg`);
    packages[`ubuntu-${arch}`] = file(`pikpak-rust_${version}_${arch === 'x64' ? 'amd64' : arch}.deb`);
  }
  return { tag, packages, notes: `${repository}/releases/tag/${tag}`, sums: file('SHA256SUMS').url };
}

// v0.13 and v0.14 read the version here and reject responses over 1 KiB.
// Clients construct their own GitHub URLs. This feed contains no executable paths.
export function updateFeed({ tag, packages }) {
  const files = Object.fromEntries(Object.entries(packages).map(
    ([target, { bytes, sha256 }]) => [target, { bytes, sha256 }],
  ));
  const body = JSON.stringify({ version: tag.slice(1), packages: files }) + '\n';
  if (Buffer.byteLength(body) > 1024) throw new Error('Update feed exceeds the legacy size limit');
  return body;
}
