import { copyFileSync, cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readRelease } from './release.mjs';
import { render } from './page.mjs';

const release = readRelease(JSON.parse(readFileSync(process.argv[2] ?? 0, 'utf8')));
const root = fileURLToPath(new URL('../', import.meta.url));
const out = resolve(root, 'target/pages');
mkdirSync(resolve(out, 'zh-Hant'), { recursive: true });
cpSync(resolve(root, 'website/public'), out, { recursive: true });
copyFileSync(resolve(root, 'assets/pikpak.png'), resolve(out, 'icon.png'));
copyFileSync(resolve(root, 'docs/images/pikpak-rust.png'), resolve(out, 'app.png'));
writeFileSync(resolve(out, 'index.html'), render(release, 'en'));
writeFileSync(resolve(out, 'zh-Hant/index.html'), render(release, 'zh-Hant'));
console.log(`Built both languages for ${release.tag} in ${out}`);
