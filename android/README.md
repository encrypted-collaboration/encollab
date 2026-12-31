# Encollab for Android (development build)

One Android Activity loads the existing managed UI from an in-process Rust client. No desktop daemon is needed. The WebView talks to a random IPv4 loopback port with a process-specific HttpOnly cookie. The Rust client handles remote TLS, identity, encrypted sync, the local database and the file cache. Android keeps client data under noBackupFilesDir. The web client and onboarding assets are compiled into the native library.

## Build from the repository root

Use JDK 17, Gradle 8.9, the Android SDK (platform 35, build tools 35.0.0 and platform-tools), NDK r27c, Rust 1.101.0, CMake, Ninja, Perl and a C compiler. Set ANDROID_HOME and put Gradle, sdkmanager and adb on PATH. On Linux or macOS:

```sh
sdkmanager "platforms;android-35" "build-tools;35.0.0" "ndk;27.2.12479018" "platform-tools"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.2.12479018"
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version =4.1.2 --locked
gradle -p android :app:assembleDebug
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
```

The first build compiles the crypto dependencies for both ABIs. Android Studio can open this directory with a local Gradle 8.9 installation and the same environment. No release signing keys are needed for debug builds.

## GitHub releases

The Release workflow builds separate ARM64 and x86_64 APKs for `v*` tags and manual runs. The tag or manual label becomes the version name. The version code is the commit timestamp in Unix seconds minus 1,000,000,000. Release commits must have increasing timestamps. CI compares two clean builds of each unsigned APK before signing. Both APKs are in the `encollab-client-android` and combined client artifacts, and on tagged releases with the client and combined checksums.

Choose `-android-arm64-v8a.apk` for most phones or `-android-x86_64.apk` for x86_64 devices. Check with `adb shell getprop ro.product.cpu.abi`. Each APK installs independently. Android extracts the compressed native library on installation, which trades some installed storage for a smaller download. Build both locally with `gradle -p android :app:assembleRelease -PcompactApks`.

For installable APKs, create one single-key PKCS12 keystore locally. For example, run this outside the repository and use the same password for the store and key.

```sh
keytool -genkeypair -storetype PKCS12 -keystore encollab.p12 -alias encollab \
  -keyalg RSA -keysize 3072 -validity 10000
base64 < encollab.p12 | tr -d '\n' | gh secret set ANDROID_KEYSTORE_BASE64 --repo encrypted-collaboration/encollab
gh secret set ANDROID_KEYSTORE_PASSWORD --repo encrypted-collaboration/encollab
```

Back up the keystore and password securely. Android updates require the same signing key. Never commit either value. With both secrets absent, the workflow produces two `-unsigned.apk` files that require signing before installation. Partial or invalid credentials fail the release. Debug builds use a different key and cannot be upgraded directly to a release build. Preserve a recovery method before uninstalling.

## Smoke test

1. Launch on Android 8+ (arm64 phone or x86_64 emulator). Pair as a **new device** from an existing Encollab account or use an invite. Use the server's reachable HTTPS address. On the standard emulator, 10.0.2.2 reaches the development host. Use a hostname matching the server certificate when CA validation is enabled.
2. Send chat messages in both directions. Select an image with the system picker and preview it. Rotate and confirm the client reconnects. Force-stop and reopen to verify keystore persistence, then test lock/unlock.
3. Run `cargo test -p encollab-client android_tests` on the host to check that setup and fallback routes reject missing or incorrect credentials and unexpected hosts.

## Android alerts

In the web UI settings, open **OS Notifications → Android notifications and background connection**. The default is Off. Choose While open for native alerts while the Activity is visible, or Keep connected in background for a user-initiated foreground service. Grant notification permission on Android 13+. The persistent notification's Stop action returns to While open. Locking stops the background connection and clears notifications. Unlocking restores the selected mode.

Alerts show generic text for chat, reminders, inbox activity, security alerts and team removal. Tapping a chat alert opens its channel or reply thread. The embedded client reconnects and resyncs on return and network changes. Offline sync does not recreate missed OS alerts. There is no push provider, boot receiver or wake lock. Doze, force-stop, process death or vendor battery controls can interrupt delivery. Reopen the app to resume. The specialUse foreground service needs review for Google Play distribution.

Test with a second account on a device or emulator. Check that a focused channel stays quiet and a different channel produces a tappable alert. Switch apps in background mode, send another message, and tap the alert to return. Change networks and verify subsequent delivery. Check Stop, lock, permission denial and rotation for duplicate or lingering alerts.

## Scope

The runtime lives until process exit, including while the Activity is hidden. Leaving the app does not lock it. Use the existing lock command. Android can suspend or kill the process. There is no background delivery guarantee, biometric unlock, native download export, camera/mic permission handling or bundled Git executable. External navigation is blocked. WebView origin storage is port-specific and may reset on process restart. Uninstalling removes the local identity, so keep a recovery method.
