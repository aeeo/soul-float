#!/usr/bin/env node
/**
 * soul-float 的总检查入口。
 *
 * 一条命令：先增量构建 debug 二进制，再跑 Rust 单测、CLI、界面、hook 端到端、
 * MCP 和前后端接线。全部用临时目录，不打开真实窗口、不动真实配置。
 *
 * 正常只打印每层结果；失败才展开检查名和原因，完整输出写到 build/check/run.log。
 * 用法：在 soul-float 目录执行 npm run check
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PROJECT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const BIN = path.join(
  PROJECT,
  'src-tauri',
  'target',
  'debug',
  process.platform === 'win32' ? 'soul-float.exe' : 'soul-float',
);
const LOG_DIR = path.join(PROJECT, 'build', 'check');
const LOG_FILE = path.join(LOG_DIR, 'run.log');
const MAX_OUTPUT = 512 * 1024 * 1024;
const CARGO = process.env.CARGO || 'cargo';

fs.mkdirSync(LOG_DIR, { recursive: true });
fs.writeFileSync(LOG_FILE, '');

function appendLog(title, command, output) {
  fs.appendFileSync(LOG_FILE, `\n=== ${title} ===\n$ ${command}\n${output || ''}\n`);
}

function run(title, command, args, { timeout, env } = {}) {
  const started = Date.now();
  const result = spawnSync(command, args, {
    cwd: PROJECT,
    encoding: 'utf8',
    maxBuffer: MAX_OUTPUT,
    timeout,
    windowsHide: true,
    env: env || process.env,
  });
  const output = `${result.stdout || ''}${result.stderr || ''}`;
  appendLog(title, [command, ...args].join(' '), output);
  return {
    code: result.status,
    signal: result.signal,
    error: result.error,
    output,
    ms: Date.now() - started,
  };
}

function seconds(ms) {
  return `${(ms / 1000).toFixed(1)}s`;
}

function failed(result) {
  return result.code !== 0 || result.error;
}

function failureReason(result) {
  if (result.error && result.error.code === 'ETIMEDOUT') return '超时';
  if (result.error) return result.error.message;
  if (result.signal) return `被信号 ${result.signal} 结束`;
  return `退出码 ${result.code}`;
}

function countsFor(kind, output) {
  if (kind === 'cargo') {
    const re = /test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored/g;
    let match;
    let passed = 0;
    let failedCount = 0;
    let ignored = 0;
    let found = false;
    while ((match = re.exec(output))) {
      found = true;
      passed += Number(match[1]);
      failedCount += Number(match[2]);
      ignored += Number(match[3]);
    }
    return found ? { passed, total: passed + failedCount, ignored } : null;
  }
  const matches = [...output.matchAll(/^(\d+)\/(\d+) 通过\s*$/gm)];
  if (matches.length === 0) return null;
  const last = matches[matches.length - 1];
  return { passed: Number(last[1]), total: Number(last[2]) };
}

/** 只留下失败相关的行，正常通过的那几百行不进终端。 */
function failureLines(kind, output) {
  const lines = output.replace(/\r\n/g, '\n').split('\n');
  if (kind === 'cargo') {
    const at = lines.findIndex((line) => line.trim() === 'failures:');
    if (at >= 0) return lines.slice(at, at + 160);
    const picked = lines.filter((line) =>
      /^(error(\[|:)|test .* FAILED|FAILED|thread '.*' panicked)/.test(line.trim()),
    );
    return (picked.length ? picked : lines.slice(-40)).slice(-120);
  }
  const picked = [];
  for (let i = 0; i < lines.length; i += 1) {
    if (/^not ok\b/.test(lines[i])) {
      picked.push(lines[i]);
      let j = i + 1;
      while (j < lines.length && /^  /.test(lines[j])) {
        picked.push(lines[j]);
        j += 1;
      }
      i = j - 1;
    } else if (/^(?:Error|error):/.test(lines[i])) {
      picked.push(lines[i]);
    }
  }
  if (picked.length === 0) {
    const at = lines.findIndex((line) =>
      /triggerUncaughtException|TimeoutError|AssertionError|^Error:/.test(line),
    );
    if (at >= 0) return lines.slice(Math.max(0, at - 2), at + 80).slice(0, 120);
  }
  return (picked.length ? picked : lines.slice(-40)).slice(0, 120);
}

function printFailure(kind, result) {
  console.error(`  原因：${failureReason(result)}`);
  for (const line of failureLines(kind, result.output)) console.error(`  ${line}`);
  console.error(`  完整日志：${LOG_FILE}`);
}

console.log('soul-float 自动校验');
console.log(`二进制：${BIN}`);

const cargoCheck = spawnSync(CARGO, ['--version'], {
  cwd: PROJECT,
  encoding: 'utf8',
  timeout: 30000,
  windowsHide: true,
});
if (cargoCheck.error || cargoCheck.status !== 0) {
  console.error(`没有可用的 cargo：${cargoCheck.error?.message || cargoCheck.stderr.trim() || '命令失败'}`);
  console.error('先按仓库说明装好 Rust 工具链');
  process.exit(1);
}

const modules = [
  ['playwright-core', 'gui-check.mjs'],
  ['@modelcontextprotocol/client', 'mcp-check.mjs'],
  ['@modelcontextprotocol/server', 'mcp/server.mjs'],
];
const missingModules = modules.filter(([name]) => !fs.existsSync(path.join(PROJECT, 'node_modules', ...name.split('/'))));
if (missingModules.length > 0) {
  console.error(`node_modules 缺少：${missingModules.map(([name, usedBy]) => `${name}（${usedBy}）`).join('、')}`);
  console.error('先在项目根目录跑 npm ci');
  process.exit(1);
}

const build = run('准备：构建 debug 二进制', CARGO, [
  'build',
  '--manifest-path',
  'src-tauri/Cargo.toml',
], { timeout: 30 * 60 * 1000 });
if (failed(build)) {
  console.error(`构建失败（${seconds(build.ms)}）`);
  printFailure('cargo', build);
  process.exit(1);
}
console.log(`构建 debug 二进制：通过（${seconds(build.ms)}）`);

const childEnv = {
  ...process.env,
  SOULFLOAT_BIN: BIN,
};

const suites = [
  {
    id: 'S1',
    title: '样式与静态检查',
    kind: 'node',
    args: ['scripts/style-check.mjs'],
    timeout: 15 * 60 * 1000,
  },
  {
    id: 'L1',
    title: 'Rust 纯逻辑',
    kind: 'cargo',
    command: CARGO,
    args: ['test', '--manifest-path', 'src-tauri/Cargo.toml'],
    timeout: 10 * 60 * 1000,
    env: process.env,
  },
  {
    id: 'L2',
    title: 'CLI 与配置',
    kind: 'node',
    args: ['scripts/smoke.mjs'],
    timeout: 5 * 60 * 1000,
  },
  {
    id: 'L3',
    title: '侧栏界面',
    kind: 'node',
    args: ['scripts/gui-check.mjs'],
    timeout: 5 * 60 * 1000,
  },
  {
    id: 'L4',
    title: 'Agents hook 端到端',
    kind: 'node',
    args: ['scripts/e2e-agents.mjs'],
    timeout: 5 * 60 * 1000,
  },
  {
    id: 'L5',
    title: 'MCP',
    kind: 'node',
    args: ['scripts/mcp-check.mjs'],
    timeout: 5 * 60 * 1000,
  },
  {
    id: 'L6',
    title: '前后端接线',
    kind: 'node',
    args: ['scripts/wiring-check.mjs'],
    timeout: 5 * 60 * 1000,
  },
];

const results = [];
for (const suite of suites) {
  const command = suite.kind === 'node' ? process.execPath : suite.command;
  const args = suite.args;
  const result = run(
    `${suite.id} ${suite.title}`,
    command,
    args,
    {
      timeout: suite.timeout,
      env: suite.kind === 'node' ? childEnv : suite.env,
    },
  );
  const counts = countsFor(suite.kind, result.output);
  let ok = !failed(result) && counts && counts.total > 0 && counts.passed === counts.total;
  let note = '';
  if (!ok && !failed(result) && !counts) note = '没有找到检查数（可能测试没真正运行）';
  else if (!ok && !failed(result) && counts && counts.total === 0) note = '检查数为 0';
  results.push({ ...suite, result, counts, ok });
  if (ok) {
    const ignored = counts.ignored ? `，${counts.ignored} 忽略` : '';
    console.log(`${suite.id} ${suite.title}：通过（${counts.passed} 项${ignored}，${seconds(result.ms)}）`);
  } else {
    console.error(`${suite.id} ${suite.title}：失败（${seconds(result.ms)}）${note}`);
    printFailure(suite.kind, result);
  }
}

const failedSuites = results.filter((item) => !item.ok);
if (failedSuites.length > 0) {
  console.error(`未通过：${failedSuites.map((item) => item.id).join('、')}`);
  console.error(`完整日志：${LOG_FILE}`);
  process.exit(1);
}

const total = results.reduce((sum, item) => sum + (item.counts?.passed || 0), 0);
console.log(`全部通过：${results.length} 层，共 ${total} 项`);
console.log(`完整日志：${LOG_FILE}`);
