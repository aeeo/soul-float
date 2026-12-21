#!/usr/bin/env node
/**
 * 样式与静态检查：不跑界面、不碰用户目录。
 *
 * 检查 JSON 可解析、JS/MJS 语法、CSS 括号与自定义属性定义、index.html 引用文件存在，
 * 以及 Rust 的 rustfmt 与 clippy。输出与其它层一致：最后一行 `N/N 通过`。
 * 用法：node scripts/style-check.mjs
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PROJECT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const CARGO = process.env.CARGO || 'cargo';
const RUST_MANIFEST = 'src-tauri/Cargo.toml';

let checks = 0;
let failed = 0;

function ok(condition, message, detail) {
  checks += 1;
  if (condition) {
    console.log(`ok ${checks} - ${message}`);
    return;
  }
  failed += 1;
  console.error(`not ok ${checks} - ${message}`);
  if (detail !== undefined) {
    const text = typeof detail === 'string' ? detail : JSON.stringify(detail);
    console.error(`  ${text.split('\n').slice(0, 80).join('\n  ')}`);
  }
}

function walk(dir, predicate, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (['target', 'node_modules', 'build', '.git'].includes(entry.name)) continue;
      walk(full, predicate, out);
    } else if (predicate(full)) {
      out.push(full);
    }
  }
  return out;
}

function stripCssComments(text) {
  return text.replace(/\/\*[\s\S]*?\*\//g, '');
}

function balanced(text) {
  const pairs = { '{': '}', '(': ')' };
  const closes = new Set(Object.values(pairs));
  const stack = [];
  let quote = null;
  for (const ch of stripCssComments(text)) {
    if (quote) {
      if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (pairs[ch]) {
      stack.push(pairs[ch]);
    } else if (closes.has(ch)) {
      if (stack.pop() !== ch) return false;
    }
  }
  return stack.length === 0 && quote === null;
}

function cssDefinitions(text) {
  const defs = new Set();
  for (const m of stripCssComments(text).matchAll(/--([A-Za-z0-9_-]+)\s*:/g)) defs.add(m[1]);
  return defs;
}

function cssUses(text) {
  const out = new Set();
  for (const m of stripCssComments(text).matchAll(/var\(\s*--([A-Za-z0-9_-]+)/g)) out.add(m[1]);
  return out;
}

function missingCssVars(css, js) {
  const defs = cssDefinitions(css);
  for (const m of js.matchAll(/setProperty\(\s*['"]--([A-Za-z0-9_-]+)['"]/g)) defs.add(m[1]);
  const missing = [];
  for (const name of cssUses(css + '\n' + js)) {
    if (!defs.has(name)) missing.push(name);
  }
  return missing.sort();
}

function htmlReferences(text) {
  const refs = [];
  for (const m of text.matchAll(/\b(?:src|href)\s*=\s*["']([^"']+)["']/g)) {
    const value = m[1];
    if (/^(?:https?:|data:|#|mailto:)/i.test(value)) continue;
    if (value.includes('://')) continue;
    refs.push(value);
  }
  return refs;
}

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, 'utf8'));
}

// 自查：检查器自己必须能抓到反例，否则这一层可能永远是绿的。
ok(balanced('a { color: red; }') && !balanced('a { color: red;'), 'CSS 括号检查能识别未闭合');
ok(
  missingCssVars('.a { color: var(--missing); }', '').includes('missing') &&
    missingCssVars('.a { color: var(--known); }', 'x.style.setProperty("--known", "1")').length === 0,
  'CSS 变量检查能识别未定义运行时变量',
);
const jsonProbeDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soulfloat-style-'));
const badJsonFile = path.join(jsonProbeDir, 'bad.json');
fs.writeFileSync(badJsonFile, '{"a":');
let badJsonThrown = false;
try {
  readJson(badJsonFile);
} catch {
  badJsonThrown = true;
}
fs.rmSync(jsonProbeDir, { recursive: true, force: true });
ok(badJsonThrown, 'JSON 检查能识别坏输入');

const jsonFiles = [
  'package.json',
  'src-tauri/tauri.conf.json',
  'src-tauri/capabilities/default.json',
].map((p) => path.join(PROJECT, p));
for (const file of jsonFiles) {
  const rel = path.relative(PROJECT, file).split(path.sep).join('/');
  if (!fs.existsSync(file)) {
    ok(false, `JSON 存在：${rel}`, '文件不存在');
    continue;
  }
  try {
    readJson(file);
    ok(true, `JSON 可解析：${rel}`);
  } catch (error) {
    ok(false, `JSON 可解析：${rel}`, String(error));
  }
}

const jsFiles = [
  ...walk(path.join(PROJECT, 'scripts'), (f) => /\.(?:mjs|js)$/.test(f)),
  ...walk(path.join(PROJECT, 'web'), (f) => /\.(?:mjs|js)$/.test(f)),
  path.join(PROJECT, 'mcp', 'server.mjs'),
].filter((f) => fs.existsSync(f));
for (const file of jsFiles) {
  const rel = path.relative(PROJECT, file).split(path.sep).join('/');
  const result = spawnSync(process.execPath, ['--check', file], {
    cwd: PROJECT,
    encoding: 'utf8',
    timeout: 60_000,
    windowsHide: true,
  });
  ok(result.status === 0, `JS 语法：${rel}`, `${result.stdout || ''}${result.stderr || ''}`);
}

const cssFile = path.join(PROJECT, 'web', 'app.css');
const jsFile = path.join(PROJECT, 'web', 'app.js');
const css = fs.existsSync(cssFile) ? fs.readFileSync(cssFile, 'utf8') : '';
const js = fs.existsSync(jsFile) ? fs.readFileSync(jsFile, 'utf8') : '';
ok(balanced(css), 'CSS 括号配平：web/app.css');
const missing = missingCssVars(css, js);
ok(missing.length === 0, 'CSS 变量都有定义：web/app.css + web/app.js', missing);

const htmlFile = path.join(PROJECT, 'web', 'index.html');
if (fs.existsSync(htmlFile)) {
  const refs = htmlReferences(fs.readFileSync(htmlFile, 'utf8'));
  for (const ref of refs) {
    const target = path.resolve(path.dirname(htmlFile), ref.split(/[?#]/)[0]);
    ok(fs.existsSync(target), `index.html 引用存在：${ref}`);
  }
} else {
  ok(false, 'index.html 存在', '缺少 web/index.html');
}

function cargoCheck(label, args, timeout) {
  const result = spawnSync(CARGO, args, {
    cwd: PROJECT,
    encoding: 'utf8',
    timeout,
    windowsHide: true,
  });
  ok(
    result.status === 0 && !result.error,
    label,
    result.error ? String(result.error) : `${result.stdout || ''}${result.stderr || ''}`,
  );
}

cargoCheck(
  'Rust 格式：cargo fmt --check',
  ['fmt', '--manifest-path', RUST_MANIFEST, '--', '--check'],
  2 * 60 * 1000,
);
cargoCheck(
  'Rust lint：cargo clippy --all-targets -- -D warnings',
  ['clippy', '--manifest-path', RUST_MANIFEST, '--all-targets', '--', '-D', 'warnings'],
  10 * 60 * 1000,
);

if (checks === 0) {
  console.error('没有执行任何检查，拒绝判绿');
  process.exit(1);
}
if (failed > 0) {
  console.error(`\n${checks - failed}/${checks} 通过，${failed} 项失败`);
  process.exit(1);
}
console.log(`\n${checks}/${checks} 通过`);
