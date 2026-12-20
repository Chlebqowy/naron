import { pathToFileURL } from 'node:url';

export async function setup(secret, request = fetch) {
  if (!secret?.startsWith('sk_test_')) throw Error('Set STRIPE_TEST_KEY to a Stripe sandbox secret');
  const links = {};
  for (const [plan, cents] of [['MONTHLY', 300], ['LIFETIME', 6000]]) {
    async function create(resource, fields) {
      const result = await request('https://api.stripe.com/v1/' + resource, {
        method: 'POST',
        headers: { Authorization: 'Bearer ' + secret, 'Idempotency-Key': 'naron-v1-' + plan + '-' + resource },
        body: new URLSearchParams(fields),
      });
      const data = await result.json();
      if (!result.ok || data.livemode !== false) throw Error(data.error?.message || 'Expected a test object');
      return data;
    }
    const price = await create('prices', {
      currency: 'usd', unit_amount: cents, 'product_data[name]': 'Naron Premium ' + plan,
      ...(plan === 'MONTHLY' ? { 'recurring[interval]': 'month' } : {}),
    });
    const link = await create('payment_links', {
      'line_items[0][price]': price.id, 'line_items[0][quantity]': 1,
    });
    if (!/^https:\/\/buy\.stripe\.com\/test_\w+$/.test(link.url)) throw Error('Unexpected checkout URL');
    links['NARON_' + plan + '_URL'] = link.url;
  }
  return links;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  for (const [name, url] of Object.entries(await setup(process.env.STRIPE_TEST_KEY)))
    console.log('export ' + name + '=' + url);
}
