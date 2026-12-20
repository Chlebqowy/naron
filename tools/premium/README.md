# Private Premium preview

Run from the repository root with Node 22+ and the native Rust toolchain.
Normal builds have no Premium screen, verification or feature gates.

## Issue gifts

Run `node tools/premium/keys.mjs init` once on your trusted computer.
Back up ~/.config/naron-issuer/issuer.pem securely. Never ship it or share it.
The command refuses to overwrite an existing key. Set NARON_ISSUER_DIR to
use a separate directory for testing. Each invocation below prints one unique gift.

```sh
node tools/premium/keys.mjs issue lifetime
node tools/premium/keys.mjs issue 2030-01-01
```

The date is the first day without access at midnight UTC. Share only the
issued string. Copy it into Gift key and tap Redeem in a preview built with
the matching public key. The app stores the longest grant in its private
data directory. Gifts are offline bearer credentials. Copies work on multiple
devices, expiration relies on device time and there is no remote revocation.
Replacing the issuer invalidates old gifts in builds using the replacement.

## Optional Stripe sandbox

With STRIPE_TEST_KEY available only to the setup process, run
`node tools/premium/stripe.mjs` once. Save and run the two printed export
commands before compiling. Reuse those links on subsequent builds. Stripe
may create duplicates if setup is repeated after its idempotency window.
Without links the checkout buttons are disabled.

```sh
export NARON_PUBLIC_KEY="$(node tools/premium/keys.mjs public)"
cd android-egui
cargo run --features premium-preview --bin naron-egui-desktop
```

For Android add `--features premium-preview` to the cargo ndk build in
ARCHITECTURE.md and use an isolated jniLibs directory for preview packaging.
Close preview returns to the regular app until restart.

The links open hosted test checkout for USD 3 monthly or USD 60 once.
Checkout does not grant access. Before launch, implement trusted server-side
payment verification, purchaser identity, entitlement delivery, subscription
renewal and cancellation, refunds and restore. Keep signing and Stripe
secrets out of the app. No live payments are supported in this preview.

## Agent-assisted redemption

In the preview build only, close the preview and send
`Redeem my gift key <key>` in an existing idle chat, replacing the placeholder
with the signed gift. The app checks it locally and asks the selected agent
to echo a random one-use code. A matching final reply in the same session
within two minutes activates the gift immediately and celebrates it over
the chat without opening the preview. Chat redemption only takes gift keys. Stop or send another
message to cancel. Use manual redemption if the agent replies with extra
text. Never paste gifts into ordinary builds or other clients.
