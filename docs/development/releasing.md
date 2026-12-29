# Releasing

For maintainers. The Windows and Android apps have their own version numbers and can be released separately.

## Windows

The engine, the app and the extension always have the same version. A test fails if they differ.

1. On a branch such as `release/0.2.0`, change the version in:
   - `engine/Cargo.toml`
   - `app/src-tauri/Cargo.toml`
   - `extension/manifest.json`
   - the example command in `README.md` and `docs/getting-started.md`

   `tauri.conf.json` has no version on purpose.
2. Run `cargo check` in `engine`, `app/src-tauri` and `mobile/core`. This updates their `Cargo.lock` files.
3. Write both Rust license lists again, because they contain the engine's version. The commands are in [licenses/about.toml](../../licenses/about.toml) and [mobile/android/about.toml](../../mobile/android/about.toml).
4. Add the version to [CHANGELOG.md](../../CHANGELOG.md), in words that users understand. Record what was tested, and what wasn't, in [VERIFICATION.md](../../VERIFICATION.md).
5. Run [all tests](../../CONTRIBUTING.md#tests) and build the installer:

   ```powershell
   cd app
   npx @tauri-apps/cli@2 build --bundles nsis
   ```

6. Install it over the previous version. Check that the download list is still there, that the extension's popup shows **Connected** and the new version, and that a file and a video download.
7. Open a pull request, wait for the checks and merge it.
8. Create the release from `main` with the tag `v0.2.0`. Attach the installer and put its SHA-256 in the notes. Mark it as the latest release, because the download link in the README points there.
9. Download the installer from the release page and compare its SHA-256 with your build.

## Library updates

Once a month, Dependabot opens a pull request with the small updates of the Rust libraries. Merge it when the checks pass.

It doesn't propose larger jumps, such as reqwest 0.12 to 0.13, because those can need code changes. Look for them before a release (`cargo update --dry-run --verbose` lists them) and change the version in `engine`, `app/src-tauri` and `mobile/core` together. Then run all tests, and write the [license lists](../../CONTRIBUTING.md#new-libraries) again.

## Android

Follow [Making a release](../../mobile/README.md#making-a-release). Tags look like `mobile-v0.2.0`, and the release must **not** be marked as latest.

The signing key isn't in the repository. Android accepts an update only if it is signed with the same key, so only its owner can make a release. Never commit the key or its password.
