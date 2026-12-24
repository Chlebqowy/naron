# Stable Android distribution

[The Naron site](https://chlebqowy.github.io/naron/) offers Obtainium, the developer’s
[F-Droid repository](https://chlebqowy.github.io/naron/fdroid/repo/) and a direct download.
All use the same release-signed `naron-release.apk`. Obtainium filters GitHub assets by
name, verifies the signing certificate, and normalizes tag names (such as `v3.2.0` to `3.2`)
to match Android’s `versionName`. F-Droid checks its own signed index.
The official F-Droid catalog is separate. This setup uses static GitHub Pages hosting.

The stable release is 3.3.2+1 at `v3.3.2+1`. Preview releases stay off both channels.
The initial debug builds of 3.2 use a different key. Back up data before uninstalling them.
Subsequent release builds can update each other across these channels.

## Signing and publishing a stable release

Keep the APK and repository PKCS12 keys and password files outside Git. Back up
`~/.local/share/naron-signing/` securely, including both .p12 and .pass pairs.
The aliases and filenames are naron and fdroid. Never regenerate keys for an update.
The APK certificate SHA-256 is `d30d60df91c980c056ead90c82be0f0848be79e95204126fff726e493f669928`.
The F-Droid repository fingerprint is `0CABC5EDE9F33F3A178FBB8AF36AA9FD9CC2F36DF0FD2BA576A23FA5CD474E12`.

1. Prepare and tag the stable release per README. Keep Fastlane metadata and the
   changelog for the native versionCode in that tag. In the publishing checkout,
   update the recipe here to the latest stable version and full tagged commit hash.
   Preview tags are excluded from update checks.
2. Build from a clean checkout of the stable tag with JDK 17, Gradle 8.11.1, the
   Android SDK and NDK r30, Rust Android targets and cargo-ndk. Set ANDROID_HOME
   and ANDROID_NDK_HOME, put SDK build-tools on PATH and run from the tag root.

   ```sh
   (cd android-egui && cargo ndk -t arm64-v8a -t x86_64 -P 26 -o ../android/app/src/native/jniLibs build --release --lib --locked)
   (cd android && gradle :app:assembleNativeRelease)
   ```

3. In the publishing checkout run `tools/sign-release.sh /path/to/stable-checkout`
   with fdroidserver 2.4.6, qrcode, Pillow and zip installed. The script signs
   locally and prints the two asset paths. Inspect the results and test the APK.
4. Attach both `naron-release.apk` and `fdroid.zip` to the draft stable GitHub
   release before publishing. The ZIP contains only the public repository data
   without the APK. The Pages workflow assembles both, verifies the APK hash and
   publishes the site. To retry, run `gh workflow run pages.yml` on main.
5. Check the live APK hash against the signed index, scan the QR code, and
   confirm that Obtainium selects the stable APK. No signing secrets go to CI.

## Official F-Droid submission

The YAML recipe builds the native flavor from source on both ABIs. It records
the agents’ network dependencies and optional proprietary CLI installers as
NonFreeNet and NonFreeAdd. Before submitting to [fdroiddata](https://gitlab.com/fdroid/fdroiddata),
review the [inclusion policy](https://f-droid.org/en/docs/Inclusion_Policy/),
test the build and investigate reproducible builds to keep the signing identity.
