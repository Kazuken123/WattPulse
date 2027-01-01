// Offline rehearsal only. No installers run and no signing input comes from CI.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmdirSync, unlinkSync, writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const win = process.platform === 'win32';
if ((!win && process.platform !== 'linux') || process.arch !== 'x64') {
  throw new Error('Requires Windows or Linux x64.');
}
if (!existsSync('dist/index.html')) throw new Error('Run npm run build:renderer first.');
const cli = resolve('node_modules/@tauri-apps/cli/tauri.js');
const release = resolve('scripts/release-update.mjs');
const env = { ...process.env, CI: 'true' };
for (const name of Object.keys(env)) {
  if (/^(TAURI_SIGNING_|WATTPULSE_UPDATER_|TAURI_CONFIG|CARGO_TARGET_DIR)/i.test(name)) delete env[name];
}
mkdirSync('tmp', { recursive: true });
const lab = mkdtempSync(resolve('tmp/ab-'));
console.log('Disposable bundles only', lab);
env.CARGO_TARGET_DIR = join(lab, 'target');

function run(args, cwd = process.cwd(), variables = {}, quiet = false) {
  const result = spawnSync(process.execPath, args, {
    cwd, env: { ...env, ...variables }, stdio: quiet ? 'ignore' : 'inherit',
  });
  if (result.status !== 0) throw new Error('Failed to run ' + args[1]);
}

function disposablePair() {
  const dir = mkdtempSync(join(tmpdir(), 'wp-disposable-'));
  const key = join(dir, 'test.key');
  try {
    run([cli, 'signer', 'generate', '--ci', '-w', key], lab, {}, true);
    return {
      publicKey: readFileSync(key + '.pub', 'utf8').trim(),
      privateKey: readFileSync(key, 'utf8').trim(),
    };
  } finally {
    for (const file of [key, key + '.pub']) if (existsSync(file)) unlinkSync(file);
    rmdirSync(dir);
  }
}

const pair = disposablePair();
writeFileSync(join(lab, 'demo.pub'), pair.publicKey);
mkdirSync(join(lab, 'src-tauri'));
copyFileSync('src-tauri/tauri.conf.json', join(lab, 'src-tauri/tauri.conf.json'));
run([release, 'configure'], lab, { WATTPULSE_UPDATER_PUBLIC_KEY: pair.publicKey });
const configPath = join(lab, 'tauri.updater.conf.json');
const config = JSON.parse(readFileSync(configPath, 'utf8'));
const target = win ? 'windows-x86_64-nsis' : 'linux-x86_64-appimage';
const kind = win ? 'nsis' : 'appimage';
for (const version of ['2.2.1', '2.2.2']) {
  const file = 'WattPulse_' + version + (win ? '_x64-setup.exe' : '_amd64.AppImage');
  writeFileSync(configPath, JSON.stringify({ ...config, version }));
  const flags = ['--features', 'github-updater', '--config', configPath];
  run([cli, 'build', '--no-bundle', ...flags]);
  run([cli, 'bundle', '--bundles', kind, ...flags], process.cwd(), {
    TAURI_SIGNING_PRIVATE_KEY: pair.privateKey,
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: '',
  });
  const asset = join(env.CARGO_TARGET_DIR, 'release/bundle', kind, file);
  const signature = readFileSync(asset + '.sig', 'utf8').trim();
  const comment = Buffer.from(signature, 'base64').toString().split(/\r?\n/)[2].split('\t');
  if (!comment.includes('file:' + file) || !comment.includes('version:' + version)) {
    throw new Error('Incorrect signature binding.');
  }
  console.log(version, createHash('sha256').update(readFileSync(asset)).digest('hex'));
  copyFileSync(asset, join(lab, file));
  copyFileSync(asset + '.sig', join(lab, file + '.sig'));
  if (win) copyFileSync(join(env.CARGO_TARGET_DIR, 'release/wattpulse.exe'), join(lab, version + '.exe'));
  // Preserve the production URL contract in fixture data. The test reads local bytes only.
  const url = 'https://github.com/Kazuken123/WattPulse/releases/download/v' + version + '/' + file;
  writeFileSync(join(lab, version + '.json'), JSON.stringify({
    version, pub_date: new Date().toISOString(), notes: 'Kiểm thử ngoại tuyến',
    platforms: { [target]: { url, signature } },
  }));
}

const result = spawnSync('cargo', [
  'test', '--locked', '--manifest-path', 'src-tauri/Cargo.toml', '--features', 'github-updater',
  '--bin', 'wattpulse', 'updater_offline_bundles', '--', '--ignored',
], { stdio: 'inherit', env: { ...env, CARGO_TARGET_DIR: resolve('src-tauri/target'), WATTPULSE_TEST_BUNDLES: lab } });
if (result.status !== 0) throw new Error('Local bundle verification failed.');
