const paths = {
  globe: '<circle cx="12" cy="12" r="9.5"/><ellipse cx="12" cy="12" rx="4.2" ry="9.5"/><path d="M2.5 12h19"/>',
  arrow: '<path d="M5 12h14m-6-6 6 6-6 6"/>',
  external: '<path d="M5 19 19 5M6 5h13v13"/>',
  down: '<path d="m6 9 6 6 6-6"/>',
  download: '<path d="M12 3v12m-5-5 5 5 5-5M3 15v4a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-4"/>',
  play: '<path fill="currentColor" stroke="none" d="M6 4.6a1.6 1.6 0 0 1 2.4-1.38l12 7.4a1.6 1.6 0 0 1 0 2.76l-12 7.4A1.6 1.6 0 0 1 6 19.4Z"/>',
  close: '<path d="m6 6 12 12M6 18 18 6"/>',
  menu: '<path d="M3 6h18M3 12h18M3 18h18"/>',
  film: '<rect x="2" y="4" width="20" height="16" rx="3"/><path d="M6 4v16M18 4v16M2 9h4m-4 6h4m12-6h4m-4 6h4"/><path fill="currentColor" stroke="none" d="m10 9 5 3-5 3z"/>',
  folders: '<path d="M2 8h20l-2 11a2 2 0 0 1-2 1.5H5a2 2 0 0 1-2-1.8L2 8V5a2 2 0 0 1 2-2h5l2 2h8a2 2 0 0 1 2 2v1"/>',
  cloud: '<path d="M6 17a5 5 0 0 1-1-9.9 7 7 0 0 1 13.4 1.4A4.3 4.3 0 0 1 18 17M12 11v10m-4-4 4 4 4-4"/>',
  windows: '<path stroke="none" fill="currentColor" d="M1.5 1.5h10v10h-10zm11.3 0h10v10h-10zm0 11.3h10v10h-10zm-11.3 0h10v10h-10z"/>',
  macos: '<path fill="currentColor" stroke="none" d="M17.05.7c.1 1.43-.52 2.88-1.4 3.91-.89 1.06-2.35 1.9-3.78 1.78-.17-1.38.53-2.89 1.4-3.86C14.24 1.43 15.81.77 17.05.7Zm3.95 16c-.5 1.51-.76 2.2-1.51 3.31-1.07 1.63-2.57 3.67-4.44 3.46-1.67-.16-2.36-1.02-4.16-.99-1.79.04-2.32.97-3.96 1-1.88.06-3.32-1.81-4.4-3.44C-.46 15.48-.42 10.14 1.57 7.6c1.43-1.77 3.67-2.25 5.62-1.62 1.32.41 2.48 1.26 3.67 1.26 1.23 0 2.33-.83 4.02-1.29 1.77-.49 4.06-.33 5.85 1.82-4.83 2.65-3.6 8 .27 8.93Z" transform="translate(1 .1) scale(.98)"/>',
  ubuntu: '<g fill="currentColor" stroke="none"><circle cx="3" cy="12" r="2.3"/><circle cx="16.5" cy="4.2" r="2.3"/><circle cx="16.5" cy="19.8" r="2.3"/></g><path stroke-width="3.1" stroke-linecap="butt" d="M5 8.8A7.7 7.7 0 0 1 13.4 4.4M5 15.2a7.7 7.7 0 0 0 8.4 4.4m5.2-11.7a7.7 7.7 0 0 1 0 8.2"/>',
  github: '<path fill="currentColor" stroke="none" d="M12 .5a11.8 11.8 0 0 0-3.73 23c.59.11.8-.26.8-.57v-2.2c-3.28.72-3.97-1.4-3.97-1.4-.54-1.36-1.31-1.72-1.31-1.72-1.07-.74.08-.72.08-.72 1.19.08 1.81 1.22 1.81 1.22 1.06 1.8 2.78 1.28 3.46.98.11-.76.41-1.28.75-1.58-2.62-.3-5.37-1.31-5.37-5.83 0-1.29.46-2.35 1.22-3.17-.12-.3-.53-1.5.12-3.13 0 0 1-.32 3.25 1.21a11.33 11.33 0 0 1 5.91 0c2.25-1.53 3.24-1.21 3.24-1.21.66 1.63.25 2.83.13 3.13.76.82 1.21 1.88 1.21 3.17 0 4.53-2.76 5.52-5.38 5.82.42.37.8 1.09.8 2.2v3.23c0 .31.21.69.81.57A11.8 11.8 0 0 0 12 .5Z"/>',
};

export function icon(name) {
  if (!paths[name]) throw new Error(`Unknown icon: ${name}`);
  return `<svg aria-hidden="true" class="icon ${name}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${paths[name]}</svg>`;
}
