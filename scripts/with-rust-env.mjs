#!/usr/bin/env node
/**
 * 跨平台 Rust / Tauri 启动包装脚本（支持 macOS / Windows / Linux）：
 * 1. 若终端 PATH 中未包含 ~/.cargo/bin（或 Windows %USERPROFILE%\.cargo\bin），自动注入；
 * 2. 在 macOS 上，若系统默认指向未同意许可的 Xcode.app（exit code 69），
 *    且本机已安装 /Library/Developer/CommandLineTools，则自动切换 DEVELOPER_DIR。
 */

import { spawn, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { delimiter, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const rootDir = resolve(__dirname, '..');

const args = process.argv.slice(2);
if (args.length === 0) {
  console.error('Usage: node scripts/with-rust-env.mjs <tauri|cargo> [...args]');
  process.exit(1);
}

const env = { ...process.env };
const isWin = process.platform === 'win32';
const cargoBinName = isWin ? 'cargo.exe' : 'cargo';
const userCargoDir = join(homedir(), '.cargo', 'bin');
const localBinDir = join(rootDir, 'node_modules', '.bin');

const pathEntries = (env.PATH || '').split(delimiter).filter(Boolean);
if (existsSync(join(userCargoDir, cargoBinName)) && !pathEntries.includes(userCargoDir)) {
  pathEntries.unshift(userCargoDir);
}
if (existsSync(localBinDir) && !pathEntries.includes(localBinDir)) {
  pathEntries.unshift(localBinDir);
}
env.PATH = pathEntries.join(delimiter);

// macOS 下检测 cc 是否因 Xcode 许可未签署失败（code 69），若存在 CommandLineTools 则自动回退
if (process.platform === 'darwin' && !env.DEVELOPER_DIR) {
  const probe = spawnSync('cc', ['--version'], { env, stdio: 'pipe' });
  const cltDir = '/Library/Developer/CommandLineTools';
  if (probe.status !== 0 && existsSync(join(cltDir, 'usr', 'bin', 'clang'))) {
    env.DEVELOPER_DIR = cltDir;
  }
}

const [subcmd, ...rest] = args;
let bin = subcmd;
if (subcmd === 'tauri') {
  bin = join(localBinDir, isWin ? 'tauri.cmd' : 'tauri');
} else if (subcmd === 'cargo') {
  const candidate = join(userCargoDir, cargoBinName);
  if (existsSync(candidate)) {
    bin = candidate;
  }
}

const child = spawn(bin, rest, {
  cwd: rootDir,
  env,
  stdio: 'inherit',
  shell: isWin,
});

for (const sig of ['SIGINT', 'SIGTERM']) {
  process.on(sig, () => {
    if (!child.killed) {
      child.kill(sig);
    }
  });
}

child.on('error', (err) => {
  console.error(`[with-rust-env] 无法启动 ${bin}: ${err.message}`);
  console.error('请确认已安装 Rust 工具链（https://rustup.rs）。');
  process.exit(1);
});

child.on('exit', (code) => {
  process.exit(code ?? 0);
});
