// OS and CPU are deliberately independent. For example, Safari can report
// "Intel Mac OS X" on Apple silicon, and Win32 is not a CPU architecture.
export function identify({ userAgent = '', platform = '', maxTouchPoints = 0 }, hints = {}) {
  const ua = userAgent;
  const osName = hints.platform || platform;
  if (hints.mobile || /Android|Mobile|iPhone|iPad|iPod|CrOS|Windows Phone/i.test(ua)
      || /Android|iOS|Chrome OS/i.test(osName)
      || (/Mac/i.test(platform) && maxTouchPoints > 1)) return {};

  let os;
  if (/^Win/i.test(osName) || /Windows NT/i.test(ua)) os = 'windows';
  else if (/^Mac/i.test(osName) || /Macintosh/i.test(ua)) os = 'macos';
  else if (/^Linux/i.test(osName) || /\bLinux\b/i.test(ua)) os = 'ubuntu';
  else return {};

  const cpu = hints.architecture?.toLowerCase();
  if (hints.bitness === '32' && !hints.wow64) return { os };
  if (cpu) {
    if (cpu === 'arm64' || (cpu === 'arm' && hints.bitness === '64')) return { os, arch: 'arm64' };
    if (cpu === 'x86_64' || (cpu === 'x86' && (hints.bitness === '64' || hints.wow64))) {
      return { os, arch: 'x64' };
    }
    return { os };
  }

  // Do not treat frozen x86 tokens as CPU evidence when hints are withheld.
  const legacy = `${ua} ${platform}`;
  if (/\b(arm64|aarch64)\b/i.test(legacy)) return { os, arch: 'arm64' };
  if (os !== 'macos' && !hints.platform && /\b(x86_64|amd64|x64|WOW64)\b/i.test(legacy)) {
    return { os, arch: 'x64' };
  }
  return { os };
}

export async function detectDevice(browser) {
  const hints = browser.userAgentData;
  if (!hints) return identify(browser);
  try {
    const info = await hints.getHighEntropyValues(['architecture', 'bitness', 'wow64']);
    return identify(browser, { platform: hints.platform, mobile: hints.mobile, ...info });
  } catch {
    return identify(browser, hints);
  }
}
