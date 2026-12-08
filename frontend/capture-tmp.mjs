// Captures before/after screenshots of the queue and thread detail views.
// Usage: node capture.mjs <baseURL> <outDir>
import { mkdir } from 'node:fs/promises';
import { chromium } from '@playwright/test';

const baseURL = process.argv[2];
const outDir = process.argv[3];
await mkdir(outDir, { recursive: true });

const unique = `${Date.now()}_${Math.floor(Math.random() * 100000)}`;
const user = {
  username: `shot_${unique}`,
  email: `shot_${unique}@example.com`,
  password: 'TestPass123!',
};

const cookieJar = new Map();
const cookieHeader = () => [...cookieJar.entries()].map(([k, v]) => `${k}=${v}`).join('; ');
const storeCookies = (res) => {
  const setCookies = res.headers.getSetCookie ? res.headers.getSetCookie() : [];
  for (const sc of setCookies) {
    const [pair] = sc.split(';');
    const idx = pair.indexOf('=');
    if (idx > 0) cookieJar.set(pair.slice(0, idx).trim(), pair.slice(idx + 1).trim());
  }
};
const api = async (path, { method = 'GET', token, csrf, body } = {}) => {
  const headers = { 'Content-Type': 'application/json' };
  if (token) headers['Authorization'] = `Bearer ${token}`;
  if (csrf) headers['X-CSRF-Token'] = csrf;
  if (cookieJar.size) headers['Cookie'] = cookieHeader();
  const res = await fetch(`${baseURL}${path}`, {
    method,
    headers,
    body: body ? JSON.stringify(body) : undefined,
  });
  storeCookies(res);
  const text = await res.text();
  let json = null;
  try { json = text ? JSON.parse(text) : null; } catch { /* non-JSON */ }
  if (!res.ok) throw new Error(`${method} ${path} -> ${res.status}: ${text.slice(0, 200)}`);
  return json;
};

const reg = await api('/api/v2/auth/register', { method: 'POST', body: user });
const login = await api('/api/v2/auth/login', { method: 'POST', body: { username: user.username, password: user.password } });
const token = login.access_token;
const csrfRes = await api('/api/v2/auth/csrf', { token });
const csrf = csrfRes.csrf_token;
console.log('registered user', user.username);

const threadIds = [];
for (let i = 0; i < 3; i += 1) {
  const t = await api('/api/v2/threads', {
    method: 'POST', token, csrf,
    body: { title: `Screenshot Fixture ${i + 1}`, issues_remaining: 10, total_issues: 10 },
  });
  const id = t?.thread?.id ?? t?.id ?? t?.data?.id;
  if (!id) throw new Error('thread id missing in response: ' + JSON.stringify(t).slice(0, 300));
  threadIds.push(id);
}
for (const id of threadIds) {
  await api(`/api/v2/threads/${id}/issues`, {
    method: 'POST', token, csrf,
    body: { issue_range: '1-10' },
  });
}
console.log('created threads', threadIds.join(','));

const browser = await chromium.launch();
for (const vp of [{ name: 'desktop', width: 1280, height: 900 }, { name: 'phone', width: 390, height: 844 }]) {
  const context = await browser.newContext({ viewport: { width: vp.width, height: vp.height } });
  await context.addInitScript((t) => {
    window.localStorage.setItem('auth_token', t);
    window.__COMIC_PILE_ACCESS_TOKEN = t;
  }, token);
  const page = await context.newPage();

  for (const [route, name] of [['/queue', 'queue'], [`/thread/${threadIds[0]}`, 'thread']]) {
    await page.goto(`${baseURL}${route}`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#root main, #root [data-app-shell-ready]', { timeout: 30000 }).catch(() => {});
    await page.waitForTimeout(2500);
    await page.screenshot({ path: `${outDir}/${name}-${vp.name}.png`, fullPage: false });
    console.log('captured', `${outDir}/${name}-${vp.name}.png`);
  }
  await context.close();
}
await browser.close();
