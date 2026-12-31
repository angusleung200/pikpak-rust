import { site } from './release.mjs';

export const locales = {
  en: { label: 'English', path: '', locale: 'en_US' },
  'zh-Hant': { label: '繁體中文', path: 'zh-Hant/', locale: 'zh_HK' },
  'zh-Hans': { label: '简体中文', path: 'zh-Hans/', locale: 'zh_CN' },
};

export const alternates = Object.entries(locales).map(([lang, { path }]) => [lang, site + path]);
alternates.push(['x-default', site]);

export function sitemap() {
  const links = alternates.map(([lang, href]) =>
    `    <xhtml:link rel="alternate" hreflang="${lang}" href="${href}"/>`).join('\n');
  const entries = Object.values(locales).map(({ path }) =>
    `  <url>\n    <loc>${site}${path}</loc>\n${links}\n  </url>`).join('\n');
  return `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">
${entries}
</urlset>
`;
}
