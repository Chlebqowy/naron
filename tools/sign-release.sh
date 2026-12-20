#!/usr/bin/env bash
# Package the stable checkout's Gradle output, keeping signing material local.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/.." && pwd)
source_dir=$(realpath "${1:?Pass the stable checkout directory}")
keys="${NARON_SIGNING_DIR:-$HOME/.local/share/naron-signing}"
package=io.github.chlebqowy.naron
recipe="$root/docs/fdroid/$package.yml"
apk="$source_dir/android/app/build/outputs/apk/native/release/app-native-release-unsigned.apk"
listing="$source_dir/fastlane/metadata/android/en-US"
name=naron-release.apk
version=$(sed -n "s/^CurrentVersion: '\(.*\)'$/\1/p" "$recipe")
code=$(sed -n 's/^CurrentVersionCode: //p' "$recipe")
[[ $code =~ ^[0-9]+$ && $version =~ ^[0-9.]+(\+[0-9]+)?$ ]]
badging=$(aapt dump badging "$apk")
grep -F "package: name='$package' versionCode='$code' versionName='$version'" <<<"$badging"
grep -F "native-code: 'arm64-v8a' 'x86_64'" <<<"$badging"
if grep -q '^application-debuggable' <<<"$badging"; then
    echo "Refusing to sign a debug build" >&2
    exit 1
fi

work=$(mktemp -d)
cd "$work"
mkdir -p repo "metadata/$package"
cp "$recipe" metadata/
cp -R "$listing" "metadata/$package/en-US"
cp "$listing/images/icon.png" icon.png
apksigner sign --ks "$keys/naron.p12" --ks-key-alias naron \
    --ks-pass "file:$keys/naron.pass" --v4-signing-enabled false --out "repo/$name" "$apk"
apksigner verify --print-certs "repo/$name" | grep -F 'certificate SHA-256 digest: d30d60df91c980c056ead90c82be0f0848be79e95204126fff726e493f669928'
keytool -exportcert -alias fdroid -keystore "$keys/fdroid.p12" -storepass:file "$keys/fdroid.pass" |
    sha256sum | grep '^0cabc5ede9f33f3a178fbb8af36aa9fd9cc2f36df0fd2ba576a23fa5cd474e12 '
cat >config.yml <<'YAML'
repo_url: https://chlebqowy.github.io/naron/fdroid/repo
repo_name: Naron
repo_description: Stable releases signed and published by the Naron developer.
repo_keyalias: fdroid
keystore: {env: REPO_KEYSTORE}
keystorepass: {env: REPO_PASSWORD}
keypass: {env: REPO_PASSWORD}
YAML
REPO_KEYSTORE="$keys/fdroid.p12" REPO_PASSWORD="$(cat "$keys/fdroid.pass")" fdroid update
test -s repo/entry.jar && test -s repo/index-v1.jar || exit 1
grep -Fq "$package" repo/index-v2.json
zip -qr fdroid.zip repo -x '*.apk' 'repo/status/*'
sha256sum "repo/$name" fdroid.zip
echo "Release assets: $work/repo/$name and $work/fdroid.zip"
