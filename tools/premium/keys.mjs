import { generateKeyPairSync, createPublicKey, sign, randomUUID } from 'node:crypto';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

const dir = process.env.NARON_ISSUER_DIR || join(homedir(), '.config', 'naron-issuer');
const path = join(dir, 'issuer.pem');
const [command, until] = process.argv.slice(2);
if (command === 'init') {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const { privateKey } = generateKeyPairSync('ed25519');
  writeFileSync(path, privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600, flag: 'wx' });
}
const key = readFileSync(path);
if (command === 'init' || command === 'public') {
  console.log(createPublicKey(key).export({ format: 'jwk' }).x);
} else if (command === 'issue') {
  const expiry = until === 'lifetime' ? 0 : Date.parse(until + 'T00:00:00Z');
  if (expiry !== 0 && (!(expiry > Date.now()) || new Date(expiry).toISOString().slice(0, 10) !== until))
    throw Error('Expected lifetime or a future YYYY-MM-DD (exclusive UTC)');
  const body = ['naron1', expiry / 1000, randomUUID()].join('.');
  console.log(body + '.' + sign(null, Buffer.from(body), key).toString('base64url'));
} else throw Error('Use init, public or issue lifetime|YYYY-MM-DD');
