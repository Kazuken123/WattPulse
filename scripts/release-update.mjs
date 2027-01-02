import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';

const read = (file) => JSON.parse(readFileSync(file, 'utf8'));
const version = read('src-tauri/tauri.conf.json').version;
const tag = 'v' + version;
const stage = 'release-staging';
const output = 'src-tauri/target';
const win = 'WattPulse_' + version + '_x64-setup.exe';
const linux = 'WattPulse_' + version + '_amd64.AppImage';
const deb = 'WattPulse_' + version + '_amd64.deb';
const mac = 'WattPulse_' + version + '_universal.dmg';
const portable = 'WattPulse-' + tag + '-Windows-x64-Portable.exe';
const targets = {
  'windows-x86_64-nsis': win,
  'linux-x86_64-appimage': linux,
};

function validateContext() {
  const signed = process.env.SIGNED_UPDATER;
  if (signed !== 'true' && signed !== 'false') {
    throw new Error('Invalid signed updater release mode.');
  }
  if (signed === 'true' && (process.env.EVENT_NAME !== 'workflow_dispatch'
      || process.env.REF !== 'refs/heads/main')) {
    throw new Error('Signed updater release requires an explicit main-branch workflow dispatch.');
  }
}

function validateVersion(expected) {
  const cargo = readFileSync('src-tauri/Cargo.toml', 'utf8').match(/^version = "([^"]+)"/m)?.[1];
  const lock = readFileSync('src-tauri/Cargo.lock', 'utf8').match(/^name = "wattpulse"\r?\nversion = "([^"]+)"/m)?.[1];
  if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version) || expected !== tag
      || [read('package.json').version, read('package-lock.json').version, cargo, lock].some((candidate) => candidate !== version)) {
    throw new Error('Release tag must match all stable WattPulse versions.');
  }
}

function copy(path, name = basename(path)) {
  mkdirSync(stage, { recursive: true });
  copyFileSync(path, join(stage, name));
}

function configure() {
  const key = process.env.WATTPULSE_UPDATER_PUBLIC_KEY?.trim() ?? '';
  const decoded = Buffer.from(key, 'base64').toString('utf8');
  if (key.length > 1024 || !/^untrusted comment: [^\r\n]+\r?\nRW[A-Za-z0-9+/=]+(?:\r?\n)?$/.test(decoded)) {
    throw new Error('The updater public key is missing or invalid.');
  }
  const nsis = process.platform === 'win32' ? {
    windows: { nsis: { installMode: 'currentUser', installerHooks: 'installer/update-channel.nsh' } },
  } : {};
  writeFileSync('tauri.updater.conf.json', JSON.stringify({
    build: { beforeBuildCommand: null },
    bundle: { createUpdaterArtifacts: true, ...nsis },
    plugins: { updater: { pubkey: key, requireSignedVersion: true, windows: { installMode: 'passive' } } },
  }));
}

function keyId(signatureOrKey, length) {
  const text = Buffer.from(signatureOrKey, 'base64').toString('utf8');
  const bytes = Buffer.from(text.split(/\r?\n/)[1] ?? '', 'base64');
  if (bytes.length !== length) throw new Error('Invalid Tauri key or signature envelope.');
  return bytes.subarray(2, 10).toString('hex');
}

function copyBundle(path, signed) {
  if (signed) {
    const publicKey = read('tauri.updater.conf.json').plugins.updater.pubkey;
    const signature = readFileSync(path + '.sig', 'utf8').trim();
    if (keyId(publicKey, 42) !== keyId(signature, 74)) {
      throw new Error('The updater signature does not match the configured public key.');
    }
    copy(path + '.sig');
  }
  copy(path);
}

function releaseNotes() {
  const notes = process.env.RELEASE_NOTES?.trim() ?? '';
  if (!notes || Buffer.byteLength(notes, 'utf8') > 4096
      || /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/.test(notes)) {
    throw new Error('Supply Vietnamese plain-text release notes up to 4096 UTF-8 bytes.');
  }
  return notes;
}

function writeManifest(directory) {
  const notes = releaseNotes();
  const platforms = {};
  const signingKeys = new Set();
  for (const [target, name] of Object.entries(targets)) {
    if (!existsSync(join(directory, name))) throw new Error('Missing updater asset for ' + target);
    const signature = readFileSync(join(directory, name + '.sig'), 'utf8').trim();
    signingKeys.add(keyId(signature, 74));
    const decoded = Buffer.from(signature, 'base64').toString('utf8');
    const trustedComment = decoded.split(/\r?\n/)[2]?.split('\t');
    if (signature.length > 2048 || !decoded.startsWith('untrusted comment: ')
        || !trustedComment?.includes('version:' + version)
        || !trustedComment.includes('file:' + name)) {
      throw new Error('Missing version-bound Tauri signature for ' + target);
    }
    platforms[target] = {
      url: 'https://github.com/Kazuken123/WattPulse/releases/download/' + tag + '/' + name,
      signature,
    };
  }
  if (signingKeys.size !== 1) throw new Error('Updater platforms use different signing keys.');
  writeFileSync(join(directory, 'latest.json'), JSON.stringify({
    version, notes, pub_date: new Date().toISOString(), platforms,
  }, null, 2) + '\n', { flag: 'wx' });
}

const [command, argument] = process.argv.slice(2);
switch (command) {
  case 'validate-context':
    validateContext();
    break;
  case 'validate':
    validateVersion(argument);
    break;
  case 'configure':
    configure();
    break;
  case 'validate-notes':
    releaseNotes();
    break;
  case 'windows-portable':
    copy(join(output, 'release', 'wattpulse.exe'), portable);
    break;
  case 'windows':
    copyBundle(join(output, 'release', 'bundle', 'nsis', win), argument === 'true');
    break;
  case 'linux-deb':
    copy(join(output, 'release', 'bundle', 'deb', deb));
    break;
  case 'linux-appimage':
    copyBundle(join(output, 'release', 'bundle', 'appimage', linux), argument === 'true');
    break;
  case 'macos':
    copy(join(output, 'universal-apple-darwin', 'release', 'bundle', 'dmg', mac));
    break;
  case 'manifest':
    writeManifest(argument);
    break;
  default:
    throw new Error('Unknown release operation.');
}
