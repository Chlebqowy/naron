import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

/** `""` for Naron, `testing` for Naron Testing: a separate app with its own data (`NARON_INSTANCE`, set by its launcher). */
export const NARON_INSTANCE = (process.env.NARON_INSTANCE || '').replace(/[^a-z0-9-]/gi, '');
/** The name of the config, data and state folders, and of the older launcher folder in the home folder (`.naron`). */
export const NARON_DIR = NARON_INSTANCE ? `naron-${NARON_INSTANCE}` : 'naron';

function absoluteBase(variable, fallback) {
  const value = process.env[variable];
  return value && path.isAbsolute(value) ? value : fallback;
}

/**
 * The launcher folder (`start-bridge.sh`, `bridge/`, the setup status, locks). New installs use
 * `<data>/naron/launcher`; one whose launcher is already in the older `~/.naron` stays there.
 * The first of those holding `start-bridge.sh` wins and the folder is never mixed. The launcher
 * exports it as `NARON_HOME`, which wins here so the bridge always agrees with it. Keep in step
 * with `naron_resolve_home` in `naron-setup-lib.sh`.
 */
export function launcherDir(home, dataBase) {
  const given = process.env.NARON_HOME;
  if (given && path.isAbsolute(given)) return given;
  const xdg = path.join(dataBase, NARON_DIR, 'launcher');
  const candidates = [xdg, path.join(home, '.local', 'share', NARON_DIR, 'launcher'), legacyLauncher(home)];
  return candidates.find((dir) => fs.existsSync(path.join(dir, 'start-bridge.sh'))) ?? xdg;
}

/** The folder the apps used before the XDG ones. */
function legacyLauncher(home) {
  return path.join(home, `.${NARON_DIR}`);
}

export function storagePaths(home = os.homedir()) {
  const library = path.join(home, 'Library', 'Application Support');
  const configBase = process.platform === 'win32'
    ? absoluteBase('APPDATA', path.join(home, 'AppData', 'Roaming'))
    : process.platform === 'darwin'
      ? library
      : absoluteBase('XDG_CONFIG_HOME', path.join(home, '.config'));
  const dataBase = process.platform === 'win32'
    ? absoluteBase('LOCALAPPDATA', path.join(home, 'AppData', 'Local'))
    : process.platform === 'darwin'
      ? library
      : absoluteBase('XDG_DATA_HOME', path.join(home, '.local', 'share'));
  const stateBase = process.platform === 'win32'
    ? dataBase
    : process.platform === 'darwin'
      ? path.join(library, 'State')
      : absoluteBase('XDG_STATE_HOME', path.join(home, '.local', 'state'));
  return {
    config: path.join(configBase, NARON_DIR),
    state: path.join(stateBase, NARON_DIR),
    cloud: path.join(dataBase, NARON_DIR, 'cloud'),
    locations: path.join(dataBase, NARON_DIR, 'cloud-locations'),
    launcher: launcherDir(home, dataBase),
    legacyLauncher: legacyLauncher(home),
    configBase,
    dataBase,
    stateBase,
  };
}

function storageEntryExists(file) {
  return fs.lstatSync(file, { throwIfNoEntry: false }) !== undefined;
}

function moveStorageEntry(from, to) {
  if (from === to || !storageEntryExists(from)) return to;
  let backup;
  try {
    const parent = path.dirname(to);
    fs.mkdirSync(parent, { recursive: true, mode: 0o700 });
    if (storageEntryExists(to)) {
      if (fs.realpathSync(from) === fs.realpathSync(to)) return to;
      backup = fs.mkdtempSync(path.join(parent, 'legacy-backup-'));
    }
    const destination = backup ? path.join(backup, path.basename(from)) : to;
    fs.renameSync(from, destination);
    if (backup) console.warn(`Kept ${to} and moved the legacy copy to ${destination}`);
    return to;
  } catch (error) {
    if (backup) fs.rmdirSync(backup);
    if (!storageEntryExists(from)) return to; // Acrux or another bridge moved it.
    console.warn(`Could not move ${from} to ${to}: ${error.message}`);
    return storageEntryExists(to) ? to : from;
  }
}

function removeEmptyStorageDir(dir) {
  try {
    fs.rmdirSync(dir);
  } catch (error) {
    if (!['ENOENT', 'ENOTEMPTY', 'EEXIST'].includes(error.code)) throw error;
  }
}

export function migrateStorage(home = os.homedir()) {
  const storage = storagePaths(home);
  // A separate app starts empty: the legacy folders below belong to the regular Naron.
  if (NARON_INSTANCE) {
    const names = ['logs', 'sessions.json', 'usage-limits.json', 'tls-identity.json',
      'ORBIT_CAPABILITIES.md', 'setup.log', 'naron-shell.rc', 'bridge-update'];
    return { ...storage, files: Object.fromEntries(names.map((name) => [name, path.join(storage.state, name)])) };
  }
  const legacyConfigs = [
    path.join(storage.configBase, 'agy-pocket'),
    path.join(home, '.config', 'agy-pocket'),
    path.join(home, '.config', 'naron'),
  ];
  for (const oldConfig of legacyConfigs) {
    if (oldConfig === storage.config) continue;
    for (const entry of storageEntryExists(oldConfig) ? fs.readdirSync(oldConfig) : []) {
      moveStorageEntry(path.join(oldConfig, entry), path.join(storage.config, entry));
    }
    removeEmptyStorageDir(oldConfig);
  }
  const legacyStates = [
    path.join(storage.stateBase, 'agy-pocket'),
    path.join(home, '.agy-pocket'),
  ];
  const state = {};
  for (const name of ['logs', 'sessions.json', 'usage-limits.json', 'tls-identity.json',
    'ORBIT_CAPABILITIES.md', 'setup.log', 'naron-shell.rc', 'bridge-update']) {
    for (const oldState of legacyStates) {
      if (oldState === storage.state) continue;
      moveStorageEntry(path.join(oldState, name), path.join(storage.state, name));
    }
    // Files an older setup left in either launcher folder; the one in use is not touched otherwise.
    for (const dir of new Set([storage.legacyLauncher, storage.launcher])) {
      state[name] = moveStorageEntry(path.join(dir, name), path.join(storage.state, name));
    }
  }
  for (const oldState of legacyStates) {
    moveStorageEntry(path.join(oldState, 'orbit-shell.rc'), path.join(storage.state, 'naron-shell.rc'));
    if (oldState !== storage.state) removeEmptyStorageDir(oldState);
  }
  // PC installations can shed the directory completely. Termux still needs its launcher.
  removeEmptyStorageDir(storage.launcher);
  removeEmptyStorageDir(storage.legacyLauncher);
  moveStorageEntry(path.join(storage.dataBase, 'orbit', 'cloud'), storage.cloud);
  moveStorageEntry(path.join(storage.dataBase, 'orbit', 'cloud-locations'), storage.locations);
  removeEmptyStorageDir(path.join(storage.dataBase, 'orbit'));
  return {
    ...storage,
    files: state,
    cloud: moveStorageEntry(path.join(home, '.orbit-cloud'), storage.cloud),
    locations: moveStorageEntry(path.join(home, '.orbit-cloud-locations'), storage.locations),
  };
}
