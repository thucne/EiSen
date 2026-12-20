import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');

async function source(relativePath) {
  return readFile(resolve(repoRoot, relativePath), 'utf8');
}

test('privacy policy describes local macOS and Windows behavior', async () => {
  const privacy = await source('PRIVACY.md');

  assert.match(privacy, /local macOS and Windows app/);
  assert.match(privacy, /%TEMP%\\eisen%?/);
  assert.match(privacy, /Windows\.Media\.Ocr/);
  assert.match(privacy, /Screen Recording.*macOS/s);
  assert.match(privacy, /Windows.*without a special capture-permission prompt/s);
  assert.doesNotMatch(privacy, /local macOS app/);
  assert.doesNotMatch(privacy, /What EiSen stores on this Mac/);
  assert.doesNotMatch(privacy, /Recognized text stays on this Mac/);
});

test('README backend and development prerequisites are platform-scoped', async () => {
  const readme = await source('README.md');

  assert.match(readme, /platform adapters/);
  assert.match(readme, /macOS development/);
  assert.match(readme, /Windows development/);
  assert.doesNotMatch(readme, /Backend:\*\* Rust, Tauri v2, `objc2` macOS AppKit bindings, system `screencapture` CLI/);
  assert.doesNotMatch(readme, /^Prerequisites:.*Xcode Command Line Tools.*Screen Recording permission for `tauri dev`\.$/m);
});

test('landing metadata is cross-platform', async () => {
  const seoHead = await source('landing/src/components/SeoHead.astro');

  assert.match(seoHead, /og:image:alt" content="EiSen — Screen Capture & Annotation for macOS & Windows"/);
});

test('static download redirects match release metadata', async () => {
  const metadata = JSON.parse(await source('landing/src/data/release-metadata.json'));
  const redirects = await source('landing/public/_redirects');
  const assetPath = (release) =>
    `/releases/download/v${release.version}/${release.assetName.replace('{version}', release.version)}`;

  for (const release of [metadata.mac, metadata.windowsStore, metadata.windowsDirect]) {
    assert.match(release.version, /^\d+\.\d+\.\d+$/);
  }
  assert.equal(typeof metadata.mac.sizeBytes, 'number');
  assert.equal(metadata.windowsStore.sizeBytes, null);
  assert.equal(typeof metadata.windowsDirect.sizeBytes, 'number');
  assert.ok(redirects.includes(assetPath(metadata.mac)), 'macOS redirect should use the metadata asset');
  assert.ok(redirects.includes(assetPath(metadata.windowsDirect)), 'Windows direct redirect should use the metadata asset');
  assert.ok(redirects.includes(`/releases/tag/v${metadata.mac.version}`));
});

test('landing release links and copy distinguish direct downloads from the Store version', async () => {
  const english = await source('landing/src/i18n/en.ts');
  const vietnamese = await source('landing/src/i18n/vi.ts');
  const changelog = await source('landing/src/i18n/changelog.ts');
  const seoHead = await source('landing/src/components/SeoHead.astro');
  const story = await source('landing/src/pages/story.astro');

  assert.match(english, /detailsWin: `Microsoft Store: version \$\{windowsStoreVersion\} • Direct installer: version \$\{windowsDirectVersion\}/);
  assert.match(vietnamese, /detailsWin: `Microsoft Store: phiên bản \$\{windowsStoreVersion\} • Bộ cài trực tiếp: phiên bản \$\{windowsDirectVersion\}/);
  assert.match(english, /value: formatArtifactSize\(releaseMetadata\.mac\.sizeBytes, "en"\)/);
  assert.match(vietnamese, /value: formatArtifactSize\(releaseMetadata\.mac\.sizeBytes, "vi"\)/);
  assert.match(seoHead, /softwareVersion: releaseMetadata\.mac\.version/);
  assert.match(seoHead, /formatByteCount\(releaseMetadata\.mac\.sizeBytes\)/);
  assert.match(seoHead, /formatByteCount\(releaseMetadata\.windowsDirect\.sizeBytes\)/);
  assert.match(changelog, /version: releaseMetadata\.mac\.version/);
  assert.match(changelog, /Microsoft Store v\$\{releaseMetadata\.windowsStore\.version\}/);
  assert.match(story, /releaseMetadata\.mac\.version/);
  assert.match(story, /releaseMetadata\.windowsDirect\.version/);
  assert.match(story, /releaseMetadata\.windowsStore\.version/);
  assert.match(story, /Apple Silicon only/);
  assert.doesNotMatch(story, /Apple Silicon\s*&amp;\s*Intel/);
  assert.match(changelog, /platform: 'macOS, Windows \(Microsoft Store v1\.0\.1 and direct download\)'/);
  assert.doesNotMatch(changelog, /Microsoft Store currently offers v1\.0\.0|Microsoft Store hiện vẫn cung cấp v1\.0\.0/);
  assert.match(changelog, /date: '2026-11-06'/);
  assert.match(english, /local Capture Library \(default 500 items, up to 5,000/);
  assert.match(vietnamese, /Thư viện ảnh chụp cục bộ \(mặc định 500 mục, tối đa 5\.000/);
  for (const locale of [english, vietnamese]) {
    assert.match(locale, /windowsStoreVersion === windowsDirectVersion/);
    assert.doesNotMatch(locale, /v1\.2\.1|up to 50 saved captures|tối đa 50 ảnh đã lưu/);
  }
  assert.match(changelog, /imports up to 50 newest EiSen_\*\.png files from the configured save folder/);
  assert.match(changelog, /Removing an item from History hides it from the gallery but leaves its PNG on disk/);
  assert.doesNotMatch(english, /History lives in memory|History is empty after a relaunch/);
  assert.doesNotMatch(vietnamese, /Lịch sử chỉ nằm trong bộ nhớ và trống sau khi mở lại/);
});

test('desktop app shell uses EiSen branding and cross-platform copy', async () => {
  const appHtml = await source('app/src/app.html');
  const english = await source('app/src/lib/i18n/en.ts');
  const vietnamese = await source('app/src/lib/i18n/vi.ts');

  assert.match(appHtml, /<title>EiSen — Screen Capture &amp; Annotation<\/title>/);
  assert.doesNotMatch(appHtml, /Tauri \+ SvelteKit \+ Typescript App/);
  assert.match(english, /tagline: "Fast Screen Capture for macOS & Windows"/);
  assert.match(vietnamese, /tagline: "Chụp màn hình nhanh cho Mac & Windows"/);
});

test('CleanShot alternative page exposes both installers and OCR engines', async () => {
  const page = await source('landing/src/pages/cleanshot-alternative.astro');

  assert.match(page, /Mac & Windows/);
  assert.match(page, /Windows\.Media\.Ocr/);
  assert.match(page, /microsoftStoreUrl/);
  assert.match(page, /exeDownloadPath/);
  assert.match(page, /Direct \.exe fallback/);
  assert.match(page, /downloadCopy\.windowsWarning/);
  assert.match(page, /Windows 10\/11/);
  assert.doesNotMatch(page, /CleanShot X Alternative for Mac \(2026\)/);
  assert.doesNotMatch(page, /Why do Mac users look/);
});

test('Story Demo identifies the macOS scene and advertises Windows support', async () => {
  const page = await source('landing/src/pages/story.astro');

  assert.match(page, /Native Screen Capture Story Demo for macOS & Windows/);
  assert.match(page, /WindowsIcon/);
  assert.match(page, /exeDownloadPath/);
  assert.match(page, /Mạnh Mẽ &amp; Thuần Native Cho Mac &amp; Windows/);
  assert.match(page, /Windows 10\/11/);
  assert.match(page, /Windows\.Media\.Ocr/);
  assert.doesNotMatch(page, /The Native macOS Screenshot Tool \(Story Demo\)/);
  assert.doesNotMatch(page, /Mạnh Mẽ &amp; Thuần Native Cho Mac<\/h2>/);
});

test('static setup mockup labels are explicitly macOS-specific', async () => {
  const setupGuide = await source('landing/src/components/SetupGuide.astro');

  assert.match(setupGuide, /macOS: Privacy &amp; Security → Screen Recording/);
  assert.match(setupGuide, /macOS: Default: ⌥⌥ \(Double Option\)/);
});

test('Windows public CTAs expose the live Store path and direct fallback', async () => {
  const utils = await source('landing/src/i18n/utils.ts');
  const hero = await source('landing/src/components/Hero.astro');
  const navbar = await source('landing/src/components/Navbar.astro');
  const downloadCta = await source('landing/src/components/DownloadCta.astro');
  const windowsPage = await source('landing/src/pages/windows.astro');
  const vietnameseWindowsPage = await source('landing/src/pages/vi/windows.astro');
  const alternativePage = await source('landing/src/pages/cleanshot-alternative.astro');
  const storyPage = await source('landing/src/pages/story.astro');
  const english = await source('landing/src/i18n/en.ts');
  const vietnamese = await source('landing/src/i18n/vi.ts');

  assert.match(utils, /microsoftStoreUrl = 'https:\/\/apps\.microsoft\.com\/detail\/9NRLQNXFVBF8'/);
  assert.match(hero, /microsoftStoreUrl/);
  assert.match(hero, /data-win-direct-url=\{exeUrl\}/);
  assert.match(hero, /id="hero-windows-fallback"/);
  assert.match(hero, /switchLink\.href = btn\.dataset\.winDirectUrl/);
  assert.match(navbar, /data-win-url=\{microsoftStoreUrl\}/);
  assert.match(downloadCta, /id="cta-win-store-btn"/);
  assert.match(downloadCta, /id="cta-win-direct-btn"/);
  assert.match(downloadCta, /href=\{microsoftStoreUrl\}/);
  assert.match(windowsPage, /id="windows-store-hero-btn"/);
  assert.match(windowsPage, /id="windows-direct-hero-btn"/);
  assert.match(windowsPage, /href=\{microsoftStoreUrl\}/);
  assert.match(vietnameseWindowsPage, /id="windows-store-hero-btn"/);
  assert.match(vietnameseWindowsPage, /id="windows-direct-hero-btn"/);
  assert.match(vietnameseWindowsPage, /href=\{microsoftStoreUrl\}/);
  assert.match(alternativePage, /href=\{microsoftStoreUrl\}/);
  assert.match(storyPage, /href=\{microsoftStoreUrl\}/);
  assert.match(english, /buttonWin: "Get from Microsoft Store"/);
  assert.match(english, /buttonWinDirect: "Use unsigned direct \.exe fallback"/);
  assert.match(vietnamese, /buttonWin: "Tải từ Microsoft Store"/);
  assert.match(vietnamese, /buttonWinDirect: "Dùng bản \.exe trực tiếp chưa ký số"/);
  assert.match(english, /Microsoft Store version is the recommended Windows install/);
  assert.match(vietnamese, /Bản Microsoft Store là lựa chọn cài đặt chính cho Windows/);
  assert.doesNotMatch(english, /certification pending|coming soon|currently undergoing certification/);
  assert.doesNotMatch(vietnamese, /đang chờ certification|sắp có/);
  assert.match(english, /automatically switches to Ctrl \+ Shift \+ 5/);
  assert.match(vietnamese, /tự chuyển sang Ctrl \+ Shift \+ 5/);
});
