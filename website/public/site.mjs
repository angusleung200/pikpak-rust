import { detectDevice } from './platform.mjs';

const primary = document.querySelector('#primary');
const platform = document.querySelector('#platform');
const lang = document.documentElement.lang;
const languages = document.querySelector('.language');
const tip = document.querySelector('.install-tip');
tip.querySelector('button').addEventListener('click', () => { tip.hidden = true; });

detectDevice(navigator).then(({ os, arch }) => {
  const group = document.querySelector(`[data-os="${os}"]`);
  if (!group) return;
  group.classList.add('matched');
  const file = group.querySelector(`[data-arch="${arch}"]`);
  const system = group.querySelector('h3 span').textContent;
  primary.querySelector('svg').replaceWith(group.querySelector('svg').cloneNode(true));
  if (!file) {
    primary.href = `#${group.id}`;
    const prompt = {
      en: [`Choose ${system} build`, 'Select your processor'],
      'zh-Hant': [`選擇 ${system} 版本`, '請選擇處理器類型'],
      'zh-Hans': [`选择 ${system} 版本`, '请选择处理器类型'],
    };
    [primary.querySelector('span').textContent, platform.textContent] = prompt[lang];
    return;
  }
  primary.href = file.href;
  primary.download = '';
  primary.querySelector('span').textContent = group.dataset.action;
  primary.setAttribute('aria-label', file.getAttribute('aria-label'));
  file.classList.add('matched');
  platform.textContent = [
    os === 'ubuntu' ? system : '',
    file.querySelector('strong').textContent,
    group.querySelector('small').textContent,
    file.querySelector('span').textContent,
  ].filter(Boolean).join(' · ');
});

const toggle = document.querySelector('.menu-toggle');
const nav = document.querySelector('#navigation');
function setMenu(open) {
  toggle.setAttribute('aria-expanded', String(open));
  nav.classList.toggle('open', open);
}
toggle.addEventListener('click', event => {
  const open = !nav.classList.contains('open');
  setMenu(open);
  if (open && event.detail === 0) nav.querySelector('a').focus();
});
document.addEventListener('click', event => {
  if (!toggle.contains(event.target)) setMenu(false);
  if (!languages.contains(event.target)) languages.open = false;
  if (event.target.closest('a[download]')) tip.hidden = false;
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && languages.open) {
    languages.open = false;
    languages.querySelector('summary').focus();
  }
  if (event.key === 'Escape') tip.hidden = true;
  if (event.key === 'Escape' && nav.classList.contains('open')) {
    setMenu(false);
    toggle.focus();
  }
});

const demo = document.querySelector('dialog');
const video = demo.querySelector('video');
document.querySelector('.demo-button').addEventListener('click', event => {
  if (!demo.showModal || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  demo.showModal();
  video.play().catch(() => { /* The native controls remain available. */ });
});
demo.addEventListener('click', event => {
  if (event.target === demo) demo.close();
});
demo.addEventListener('close', () => {
  video.pause();
  video.currentTime = 0;
});
