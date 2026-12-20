import test from 'node:test';
import assert from 'node:assert/strict';
import { setup } from './stripe.mjs';

test('only sandbox prices and links', async () => {
  const calls = [];
  const mock = async (url, { body }) => {
    calls.push(Object.fromEntries(body));
    return { ok: true, json: async () => ({ livemode: false, id: 'price_' + calls.length,
      url: 'https://buy.stripe.com/test_' + calls.length }) };
  };
  await assert.rejects(setup('sk_live_fake', mock));
  assert.equal(calls.length, 0);
  const links = await setup('sk_test_fake', mock);
  assert.equal(calls[0].unit_amount, '300');
  assert.equal(calls[0]['recurring[interval]'], 'month');
  assert.equal(calls[2].unit_amount, '6000');
  assert.equal(calls[2]['recurring[interval]'], undefined);
  assert.equal(calls[3]['line_items[0][price]'], 'price_3');
  assert.equal(links.NARON_MONTHLY_URL, 'https://buy.stripe.com/test_2');
  assert.equal(links.NARON_LIFETIME_URL, 'https://buy.stripe.com/test_4');
});
