import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, rm, watch } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { chromium } from 'playwright';

// WebView2's profile override does not redirect Tauri's app data directory.
assert.equal(process.platform, 'win32');
assert.equal(process.env.RUNNER_ENVIRONMENT, 'github-hosted');
assert.ok(!existsSync(join(process.env.APPDATA, 'com.ririnto.agentdesk', 'workspace-v1.json')));

async function endpoint(profile, signal) {
  for await (const event of watch(profile, { recursive: true, signal })) {
    if (!event.filename?.endsWith('DevToolsActivePort')) continue;
    const file = join(profile, event.filename);
    const [port, path] = (await readFile(file, 'utf8')).trim().split(/\r?\n/);
    if (path?.startsWith('/devtools/browser/')) return `ws://127.0.0.1:${Number(port)}${path}`;
  }
  throw new Error('WebView2 closed before startup');
}

async function exercise(page, repository) {
  const button = name => page.getByRole('button', { name, exact: true });
  const folder = page.getByLabel('Git worktree folder');
  await folder.fill(repository);
  await folder.press('Enter');
  const draft = page.getByLabel('Request draft');
  await draft.fill('Verify the original checkout');
  await button('Save draft').press('Enter');
  await page.getByRole('status').getByText('Draft saved locally').waitFor();
  await page.getByRole('region', { name: 'Linked worktrees' }).getByRole('button', { name: /^review/ }).press('Enter');
  await page.getByRole('heading', { name: 'study', exact: true }).waitFor();
  assert.equal(await draft.inputValue(), '');
  await page.getByRole('navigation', { name: 'Worktrees' }).getByRole('button', { name: 'coast main', exact: true }).press('Enter');
  await page.getByRole('heading', { name: 'coast', exact: true }).waitFor();
  assert.equal(await draft.inputValue(), 'Verify the original checkout');
  await button('Settings').press('Enter');
  await page.getByLabel('Appearance').selectOption('dark');
  await page.waitForFunction(() => document.documentElement.dataset.appearance === 'dark');
  await page.getByLabel('Language').selectOption('korean');
  await page.getByRole('dialog', { name: '설정' }).waitFor();
  await page.keyboard.press('Escape');
  await button('저장소').press('Enter');
  await button('워크트리 지구').press('Enter');
  const district = page.getByRole('button', { name: /coast.*2개/ });
  await district.press('Enter');
  await page.getByRole('status').filter({ hasText: '저장소: coast' }).waitFor();
  assert.equal(await page.getByLabel('요청 초안').inputValue(), 'Verify the original checkout');
  console.log('WebView2: linked Git checkouts, draft isolation, dark appearance, Korean districts and keyboard navigation passed.');
}

const root = await mkdtemp(join(process.env.RUNNER_TEMP, 'agentdesk-window-'));
const profile = join(root, 'profile');
const repository = join(root, 'coast');
let app, browser;
try {
  await mkdir(profile);
  const git = (...args) => execFileSync('git', args, { cwd: root });
  git('init', '-q', '-b', 'main', repository);
  git('-C', repository, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'Initial fixture', '--allow-empty');
  git('-C', repository, 'worktree', 'add', '-qb', 'review', join(root, 'study'));
  const ready = endpoint(profile, AbortSignal.timeout(30_000));
  app = spawn(resolve('target/debug/agentdesk.exe'), [], {
    env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: profile, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=0' },
    stdio: 'inherit',
  });
  const ws = await Promise.race([ready, once(app, 'exit').then(([code]) => { throw new Error(`AgentDesk exited during startup: ${code}`); })]);
  browser = await chromium.connectOverCDP(ws, { timeout: 15_000 });
  const [context] = browser.contexts();
  const page = context.pages()[0] ?? await context.waitForEvent('page', { timeout: 15_000 });
  await exercise(page, repository);
} finally {
  await browser?.close();
  if (app?.pid && app.exitCode === null && app.signalCode === null) {
    const closed = once(app, 'exit');
    app.kill();
    await closed;
  }
  await rm(root, { recursive: true, force: true, maxRetries: 5 });
}
