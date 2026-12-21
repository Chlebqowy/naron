// The terminal QR encoder against matrices from the Rust `qrcode` crate (byte data, level L, the
// same mask), so what the bridge prints is what Naron's scanner (ZXing) reads.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import { qrModules, qrText } from '../bridge/qr.mjs';

const hash = (s) => crypto.createHash('sha256').update(qrModules(s).map((r) => r.map((b) => (b ? '1' : '0')).join('')).join('\n') + '\n').digest('hex').slice(0, 16);
const golden = { 100: '66a90c9d175eea65', 215: 'b37b325a6942cf15' }; // version 5 and 9: several blocks, alignment
for (const [n, expected] of Object.entries(golden)) assert.equal(hash('q'.repeat(Number(n))), expected, `${n} bytes`);
assert.equal(qrModules('hi').length, 21);
assert.equal(qrModules('q'.repeat(215)).length, 53);
assert.throws(() => qrModules('x'.repeat(5000)));
const lines = qrText('orbit://pair?url=x').split('\n');
assert.ok(lines.length > 10 && lines.every((l) => l.length === lines[0].length));
console.log('qr ok');
