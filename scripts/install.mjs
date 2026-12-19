#!/usr/bin/env node
/**
 * 把 build/SoulFloat.app 安装到 /Applications 并启动（仅 macOS）。
 *
 *   node scripts/install.mjs [--dest <目录|SoulFloat.app>] [--no-open] [--authorize] [--dry-run]
 *
 * 默认装到 /Applications/SoulFloat.app 并启动；默认不动 TCC 授权。
 * --authorize 会执行 `tccutil reset`，之后 App 从「辅助功能」列表里消失，需要重新授权。
 * SOULFLOAT_INSTALL_DIR 也可以改安装位置（以 .app 结尾视为完整路径，否则视为目录）。
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const ROOT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const SOURCE = path.join(ROOT, 'build', 'SoulFloat.app');
const BUNDLE_ID = 'space.soul.float';
const SERVICES = ['Accessibility', 'ScreenCapture'];

const HELP = `用法：
  node scripts/install.mjs [--dest <目录|SoulFloat.app>] [--no-open] [--authorize] [--dry-run]

  --dest <路径>  安装位置；默认 /Applications/SoulFloat.app
  --no-open      只安装，不启动
  --authorize    强制 reset 辅助功能 / 屏幕录制授权（默认保留）
  --dry-run      只打印安装计划
  --help, -h     显示本帮助

环境变量：
  SOULFLOAT_INSTALL_DIR  与 --dest 相同（.app 结尾视为完整路径，否则视为目录）
`;

function expandHome(value) {
  if (value === '~') return os.homedir();
  if (value.startsWith('~/')) return path.join(os.homedir(), value.slice(2));
  return value;
}

const argv = process.argv.slice(2);
const options = { dest: process.env.SOULFLOAT_INSTALL_DIR || null, open: true, authorize: false, dryRun: false };
for (let i = 0; i < argv.length; i += 1) {
  const arg = argv[i];
  if (arg === '--help' || arg === '-h') {
    console.log(HELP);
    process.exit(0);
  } else if (arg === '--dest') {
    options.dest = argv[++i];
    if (options.dest === undefined) {
      console.error('--dest 缺少参数值');
      process.exit(2);
    }
  } else if (arg.startsWith('--dest=')) {
    options.dest = arg.slice('--dest='.length);
  } else if (arg === '--no-open') {
    options.open = false;
  } else if (arg === '--open') {
    options.open = true;
  } else if (arg === '--authorize') {
    options.authorize = true;
  } else if (arg === '--dry-run') {
    options.dryRun = true;
  } else {
    console.error(`未知参数：${arg}`);
    console.error(HELP);
    process.exit(2);
  }
}

if (process.platform !== 'darwin') {
  console.error('scripts/install.mjs 只支持 macOS；Windows 请直接运行构建出的 soul-float.exe');
  process.exit(1);
}

if (!fs.existsSync(path.join(SOURCE, 'Contents', 'Info.plist'))) {
  console.error('找不到 build/SoulFloat.app');
  console.error('先构建：npm run build');
  process.exit(1);
}

let destination;
if (!options.dest) {
  destination = '/Applications/SoulFloat.app';
} else {
  const resolved = path.resolve(expandHome(options.dest));
  destination = resolved.endsWith('.app') ? resolved : path.join(resolved, 'SoulFloat.app');
}

const plan = {
  source: SOURCE,
  destination,
  open: options.open,
  authorize: options.authorize,
  tccCommands: options.authorize ? SERVICES.map((s) => `tccutil reset ${s} ${BUNDLE_ID}`) : [],
};

if (options.dryRun) {
  console.log(`将安装：${plan.source} → ${plan.destination}`);
  console.log(`启动：${plan.open ? 'yes' : 'no'}`);
  console.log(`重置 TCC：${plan.authorize ? 'yes' : 'no'}`);
  for (const command of plan.tccCommands) console.log(`  ${command}`);
  process.exit(0);
}

const parent = path.dirname(destination);
try {
  fs.mkdirSync(parent, { recursive: true });
  fs.accessSync(parent, fs.constants.W_OK);
} catch {
  console.error(`没有写入 ${parent} 的权限；用 --dest 指定可写目录，或不要用 sudo 运行。`);
  process.exit(1);
}

// 先退出正在运行的旧实例，避免覆盖一个还在使用的 App。
spawnSync('pkill', ['-x', 'soul-float'], { stdio: 'ignore' });
Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 300);

const temporary = `${destination}.installing-${process.pid}`;
try {
  fs.rmSync(temporary, { recursive: true, force: true });
  fs.cpSync(SOURCE, temporary, { recursive: true, verbatimSymlinks: true });
  fs.rmSync(destination, { recursive: true, force: true });
  fs.renameSync(temporary, destination);
} catch (error) {
  fs.rmSync(temporary, { recursive: true, force: true });
  console.error(`安装失败：${error.message}`);
  process.exit(1);
}
console.log(`已安装：${destination}`);

if (options.authorize) {
  for (const service of SERVICES) {
    const result = spawnSync('tccutil', ['reset', service, BUNDLE_ID], { encoding: 'utf8' });
    if (result.error || result.status !== 0) {
      console.warn(`warn: ${plan.tccCommands[SERVICES.indexOf(service)]} 失败（可手动执行）`);
    }
  }
  console.log('已重置辅助功能 / 屏幕录制授权，打开后需要重新授权。');
} else {
  console.log('保留现有辅助功能 / 屏幕录制授权（需要清掉时加 --authorize）。');
}

if (options.open) {
  const opened = spawnSync('open', [destination], { stdio: 'ignore' });
  if (opened.error || opened.status !== 0) {
    console.warn(`App 已安装，但自动启动失败；手动打开：open "${destination}"`);
  } else {
    console.log('已启动。首次使用请在「系统设置 → 隐私与安全性 → 辅助功能」授权 SoulFloat。');
  }
}
