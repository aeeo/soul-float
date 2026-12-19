#!/usr/bin/env node
/**
 * 前后端接线检查：不启动浏览器，只读源码，核对“名字对得上”。
 *
 * 1. 前端 invoke 的命令名和参数名，Rust 侧都有注册；
 * 2. Rust Snapshot 的字段，浏览器测试的默认 get_state 夹具都带着。
 *
 * 只查接线，不测具体行为；浏览器测试里的假后端接受任何名字，这里补的就是它发现不了的那部分。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PROJECT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const APP_JS = path.join(PROJECT, 'web', 'app.js');
const APP_RS = path.join(PROJECT, 'src-tauri', 'src', 'app.rs');
const GUI_CHECK = path.join(PROJECT, 'scripts', 'gui-check.mjs');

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
    console.error(`  ${typeof detail === 'string' ? detail : JSON.stringify(detail)}`);
  }
}

function lineOf(text, index) {
  return text.slice(0, index).split('\n').length;
}

/** 找到与 source[openIndex] 配对的右括号；跳过字符串和注释。 */
function balancedEnd(source, openIndex) {
  let depth = 0;
  let quote = null;
  let lineComment = false;
  let blockComment = false;
  for (let i = openIndex; i < source.length; i += 1) {
    const c = source[i];
    const next = source[i + 1];
    if (lineComment) {
      if (c === '\n') lineComment = false;
      continue;
    }
    if (blockComment) {
      if (c === '*' && next === '/') {
        blockComment = false;
        i += 1;
      }
      continue;
    }
    if (quote) {
      if (c === '\\') {
        i += 1;
        continue;
      }
      if (c === quote) quote = null;
      continue;
    }
    if (c === '/' && next === '/') {
      lineComment = true;
      i += 1;
      continue;
    }
    if (c === '/' && next === '*') {
      blockComment = true;
      i += 1;
      continue;
    }
    if (c === "'" || c === '"' || c === '`') {
      quote = c;
      continue;
    }
    if (c === '(' || c === '{' || c === '[') depth += 1;
    else if (c === ')' || c === '}' || c === ']') {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

/** 按顶层分隔符切开，括号 / 字符串里的不算。angles 用于 Rust 泛型参数。 */
function splitTopLevel(source, separator = ',', angles = false) {
  const parts = [];
  let start = 0;
  let depth = 0;
  let quote = null;
  let lineComment = false;
  let blockComment = false;
  for (let i = 0; i < source.length; i += 1) {
    const c = source[i];
    const next = source[i + 1];
    if (lineComment) {
      if (c === '\n') lineComment = false;
      continue;
    }
    if (blockComment) {
      if (c === '*' && next === '/') {
        blockComment = false;
        i += 1;
      }
      continue;
    }
    if (quote) {
      if (c === '\\') {
        i += 1;
        continue;
      }
      if (c === quote) quote = null;
      continue;
    }
    if (c === '/' && next === '/') {
      lineComment = true;
      i += 1;
      continue;
    }
    if (c === '/' && next === '*') {
      blockComment = true;
      i += 1;
      continue;
    }
    if (c === '"' || c === '`' || (!angles && c === "'")) {
      quote = c;
      continue;
    }
    if (c === '(' || c === '{' || c === '[' || (angles && c === '<')) depth += 1;
    else if (c === ')' || c === '}' || c === ']' || (angles && c === '>')) depth -= 1;
    else if (c === separator && depth === 0) {
      parts.push(source.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(source.slice(start));
  return parts;
}

function stringValue(text) {
  const trimmed = text.trim();
  if (trimmed.length < 2) return null;
  const quote = trimmed[0];
  if (quote !== "'" && quote !== '"') return null;
  if (trimmed[trimmed.length - 1] !== quote) return null;
  if (trimmed.slice(1, -1).includes(quote)) return null;
  return trimmed.slice(1, -1);
}

function objectKeys(text) {
  const trimmed = text.trim();
  if (!trimmed.startsWith('{')) return null;
  const end = balancedEnd(trimmed, 0);
  if (end !== trimmed.length - 1) return null;
  const parts = splitTopLevel(trimmed.slice(1, -1));
  const keys = [];
  for (const part of parts) {
    const item = part.trim();
    if (!item || item.startsWith('...')) continue;
    const match = /^(?:['"]([^'"]+)['"]|([A-Za-z_$][\w$]*))\s*(?::|$)/.exec(item);
    if (match) keys.push(match[1] || match[2]);
  }
  return keys;
}

function literalInvokes(source) {
  const calls = [];
  const re = /\binvoke\s*\(/g;
  let match;
  while ((match = re.exec(source))) {
    const open = source.indexOf('(', match.index);
    const close = balancedEnd(source, open);
    if (close < 0) continue;
    const parts = splitTopLevel(source.slice(open + 1, close));
    const command = stringValue(parts[0]);
    if (command === null) continue;
    let keys = [];
    let argsKnown = true;
    if (parts.length > 1) {
      const parsed = objectKeys(parts[1]);
      if (parsed === null) argsKnown = false;
      else keys = parsed;
    }
    calls.push({
      command,
      keys,
      argsKnown,
      line: lineOf(source, match.index),
    });
  }
  return calls;
}

function hooksActionCalls(source) {
  const calls = [];
  const re = /\bhooksAction\s*\(\s*(['"])([A-Za-z_$][\w$]*)\1/g;
  let match;
  while ((match = re.exec(source))) {
    calls.push({ command: match[2], line: lineOf(source, match.index) });
  }
  return calls;
}

function camelCase(name) {
  return name.replace(/_([a-z0-9])/g, (_, letter) => letter.toUpperCase());
}

function rustFiles(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...rustFiles(full));
    else if (entry.name.endsWith('.rs')) out.push(full);
  }
  return out;
}

function rustString(text) {
  return text.replace(/\\/g, '\\\\').replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function commandParams(rust, name) {
  const matches = [...rust.matchAll(new RegExp(`\\bfn\\s+${rustString(name)}\\s*\\(`, 'g'))];
  if (matches.length === 0) return null;
  const params = [];
  for (const match of matches) {
    const open = rust.indexOf('(', match.index);
    let depth = 0;
    let close = -1;
    for (let i = open; i < rust.length; i += 1) {
      if (rust[i] === '(') depth += 1;
      else if (rust[i] === ')') {
        depth -= 1;
        if (depth === 0) {
          close = i;
          break;
        }
      }
    }
    if (close < 0) continue;
    for (const raw of splitTopLevel(rust.slice(open + 1, close), ',', true)) {
      const param = raw.trim();
      if (!param) continue;
      const colon = param.indexOf(':');
      if (colon < 0) continue;
      const rawName = param.slice(0, colon).trim().replace(/^mut\s+/, '');
      const type = param.slice(colon + 1).trim();
      if (/^(?:tauri::)?(?:AppHandle|State|Window|WebviewWindow|Webview)\b/.test(type)) continue;
      params.push({
        name: camelCase(rawName),
        required: !/^Option\s*</.test(type),
      });
    }
  }
  const merged = new Map();
  for (const param of params) {
    const previous = merged.get(param.name);
    merged.set(param.name, {
      name: param.name,
      required: (previous?.required ?? false) || param.required,
    });
  }
  return [...merged.values()];
}

function snapshotFields(rust) {
  const start = rust.indexOf('pub struct Snapshot');
  if (start < 0) return null;
  const open = rust.indexOf('{', start);
  if (open < 0) return null;
  let depth = 0;
  let close = -1;
  for (let i = open; i < rust.length; i += 1) {
    if (rust[i] === '{') depth += 1;
    else if (rust[i] === '}') {
      depth -= 1;
      if (depth === 0) {
        close = i;
        break;
      }
    }
  }
  if (close < 0) return null;
  const fields = [];
  for (const match of rust.slice(open + 1, close).matchAll(/^\s*pub\s+([a-z_][a-z0-9_]*)\s*:/gm)) {
    fields.push(match[1]);
  }
  return fields;
}

function stateFixtureKeys(source) {
  const match = /\bconst\s+STATE\s*=\s*\{/.exec(source);
  if (!match) return null;
  const open = source.indexOf('{', match.index);
  const close = balancedEnd(source, open);
  if (close < 0) return null;
  return objectKeys(source.slice(open, close + 1));
}

const appJs = fs.readFileSync(APP_JS, 'utf8');
const appRs = fs.readFileSync(APP_RS, 'utf8');
const rust = rustFiles(path.join(PROJECT, 'src-tauri', 'src'))
  .map((file) => fs.readFileSync(file, 'utf8'))
  .join('\n');
const guiCheck = fs.readFileSync(GUI_CHECK, 'utf8');

const handler = /generate_handler!\s*\[([\s\S]*?)\]/.exec(appRs)?.[1] || '';
const registered = new Set(
  handler
    .split(',')
    .map((item) => item.trim())
    .filter((item) => /^[A-Za-z_][\w$]*$/.test(item)),
);
const calls = literalInvokes(appJs);
const hookCalls = hooksActionCalls(appJs);
const unknown = [...calls.map((call) => call.command), ...hookCalls.map((call) => call.command)]
  .filter((command) => !registered.has(command));
const commandProblem = calls.length === 0
  ? '没有解析到字面量 invoke 调用（可能前端改成了变量，或扫描规则失效）'
  : registered.size === 0
    ? 'Rust 注册表为空（generate_handler 没解析出来）'
    : unknown.length
      ? [...new Set(unknown)].join('、')
      : undefined;
ok(
  calls.length > 0 && registered.size > 0 && unknown.length === 0,
  '前端 invoke 的命令名都在 Rust 注册表里',
  commandProblem,
);

const paramProblems = [];
for (const call of calls) {
  if (!registered.has(call.command) || !call.argsKnown) continue;
  const params = commandParams(rust, call.command);
  if (params === null) {
    paramProblems.push(`第 ${call.line} 行 ${call.command}：找不到 Rust 函数签名`);
    continue;
  }
  const allowed = new Set(params.map((param) => param.name));
  const provided = new Set(call.keys);
  const extra = call.keys.filter((key) => !allowed.has(key));
  const missing = params
    .filter((param) => param.required && !provided.has(param.name))
    .map((param) => param.name);
  if (extra.length || missing.length) {
    const bits = [];
    if (extra.length) bits.push(`前端多传 ${extra.join('、')}`);
    if (missing.length) bits.push(`必填参数漏传 ${missing.join('、')}`);
    paramProblems.push(`第 ${call.line} 行 ${call.command}：${bits.join('；')}`);
  }
}
ok(
  paramProblems.length === 0,
  '前端 invoke 的参数名与 Rust 命令签名一致',
  paramProblems.join('\n'),
);

const fields = snapshotFields(rust);
const fixtureKeys = stateFixtureKeys(guiCheck);
const missingFields = fields && fixtureKeys ? fields.filter((field) => !fixtureKeys.includes(field)) : [];
ok(
  Array.isArray(fields) && Array.isArray(fixtureKeys) && fields.length > 0 && fixtureKeys.length > 0 && missingFields.length === 0,
  '浏览器测试的 get_state 夹具覆盖 Rust Snapshot 的全部字段',
  !Array.isArray(fields) || !Array.isArray(fixtureKeys)
    ? '解析不到 Snapshot 或 gui-check 的 STATE'
    : missingFields.length
      ? `STATE 缺字段：${missingFields.join('、')}`
      : '字段列表为空',
);

console.log(`\n${checks - failed}/${checks} 通过`);
process.exit(failed ? 1 : 0);
