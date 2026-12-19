#!/usr/bin/env node
/**
 * 构建 SoulFloat。
 *
 *   npm run build                 当前平台、当前架构
 *   npm run build -- --universal  macOS：arm64 + x86_64 通用二进制并组装 .app
 *
 * macOS 会继续调用 scripts/build-app.sh，产出 build/SoulFloat.app；
 * Windows 只跑 cargo build，产物是 src-tauri/target/release/soul-float.exe。
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const MANIFEST = 'src-tauri/Cargo.toml';
const args = process.argv.slice(2);

if (args.includes('--help') || args.includes('-h')) {
  console.log('用法：npm run build [-- --universal]');
  console.log('  --universal  macOS 同时构建 arm64 与 x86_64（需要 rustup target add 两个目标）');
  process.exit(0);
}

const unknown = args.filter((arg) => arg !== '--universal');
if (unknown.length > 0) {
  console.error(`未知参数：${unknown.join(' ')}`);
  process.exit(2);
}

const universal = args.includes('--universal') || process.env.UNIVERSAL === '1';

function run(command, argv, options = {}) {
  const result = spawnSync(command, argv, {
    cwd: ROOT,
    stdio: 'inherit',
    ...options,
  });
  if (result.error) {
    console.error(`无法运行 ${command}：${result.error.message}`);
    process.exit(1);
  }
  if (result.status !== 0) process.exit(result.status ?? 1);
}

if (universal && process.platform !== 'darwin') {
  console.error('--universal 只适用于 macOS');
  process.exit(2);
}

if (process.platform === 'darwin') {
  let binary;
  if (universal) {
    const targets = ['aarch64-apple-darwin', 'x86_64-apple-darwin'];
    for (const target of targets) {
      run('cargo', ['build', '--release', '--manifest-path', MANIFEST, '--target', target]);
    }
    binary = path.join(ROOT, 'src-tauri', 'target', 'universal-apple-darwin', 'release', 'soul-float');
    fs.mkdirSync(path.dirname(binary), { recursive: true });
    run('lipo', [
      '-create',
      path.join(ROOT, 'src-tauri', 'target', 'aarch64-apple-darwin', 'release', 'soul-float'),
      path.join(ROOT, 'src-tauri', 'target', 'x86_64-apple-darwin', 'release', 'soul-float'),
      '-output',
      binary,
    ]);
  } else {
    run('cargo', ['build', '--release', '--manifest-path', MANIFEST]);
    binary = path.join(ROOT, 'src-tauri', 'target', 'release', 'soul-float');
  }
  run('bash', ['scripts/build-app.sh'], {
    env: { ...process.env, SOULFLOAT_BIN: binary },
  });
} else {
  run('cargo', ['build', '--release', '--manifest-path', MANIFEST]);
  if (process.platform === 'win32') {
    console.log('构建完成：src-tauri\\target\\release\\soul-float.exe');
  } else {
    console.log('构建完成：src-tauri/target/release/soul-float');
  }
}
