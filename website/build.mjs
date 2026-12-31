import { copyFileSync, cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readRelease } from './release.mjs';
import { render } from './page.mjs';
import { locales, sitemap } from './locales.mjs';

const release = readRelease(JSON.parse(readFileSync(process.argv[2] ?? 0, 'utf8')));
const root = fileURLToPath(new URL('../', import.meta.url));
const out = resolve(root, 'target/pages');
cpSync(resolve(root, 'website/public'), out, { recursive: true });
copyFileSync(resolve(root, 'assets/pikpak.png'), resolve(out, 'icon.png'));
copyFileSync(resolve(root, 'docs/images/pikpak-rust.png'), resolve(out, 'app.png'));
for (const [language, { path }] of Object.entries(locales)) {
  mkdirSync(resolve(out, path), { recursive: true });
  writeFileSync(resolve(out, path, 'index.html'), render(release, language));
}
writeFileSync(resolve(out, 'sitemap.xml'), sitemap());
writeFileSync(resolve(out, 'latest.json'), JSON.stringify({ version: release.tag.slice(1) }) + '\n');
console.log(`Built ${Object.keys(locales).length} languages for ${release.tag} in ${out}`);
