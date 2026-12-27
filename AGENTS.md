Please split large files into multiple files, one per part
Please try to minimise redundancy, reuse functions, generalise them if needed
Please try to make all the UI consistent, maintain an aesthetic.
Read ARCHITECTURE.md first and use it as the main guide to structure, data flow, build/test commands and decisions; follow its source references instead of broadly exploring. Keep it accurate and concise.
Follow AESTHETIC.md
Every tab and mode must look like Files, Editor and Shell (this has gone wrong repeatedly): paint its background only with `fx::work_surface`, which picks the colour itself (never add a colour parameter, never use another fill), keep the `terminal::toolbar` pills, `toolbar_gap` and 10 pt inside the surface, and centre empty and loading messages in the free space. Before committing, take a screenshot of it and of the Files tab with the same size and theme, and compare them
Don't create custom UI types without the approval of the owner of the repo, reuse existing ones instead
Test on a real phone if present, in a VM only when planning a new release or when it's not present
Include support for aarch64 and x86_64
Commit and push regularly with every feature, adding yourself as a co-author; if co-author trailers are unsupported, add `(AI)` to the commit message instead
Make sure everything you do is completely legal and follows the ToS of the agents
Versions are A.B.C+D, not SemVer (see "Version numbers" in README.md): the biggest change in a release picks the part. When bumping, update android-egui/Cargo.toml (and Cargo.lock), bridge/package.json (and package-lock.json), the native versionName and versionCode (A*1000000+B*10000+C*100+D) in android/app/build.gradle.kts, a fastlane changelog named after the versionCode, and docs/fdroid
When a change breaks the connection or adds a feature to it, raise the matching `B` or `P` number (README "Version numbers"). `P` is shared with Acrux: raise `PEER_COMPAT` both in `android-egui/src/version.rs` and in `src/lib.rs` of the `acrux` repo (`~/sol` on the phone) to the same number, and commit and push both. Never change one side only
Keep the Naron skills (`bridge/naron-skills/*.md`, agent-facing guides to the app) true to the UI: a change to a command, setting, screen or flow updates the matching skill in the same commit, and every version bump reviews them all against what changed in that release. Run `node tools/naron-skills-test.mjs`
