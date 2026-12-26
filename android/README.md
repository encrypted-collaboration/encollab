# Encollab for Android (development build)

One Android Activity loads the existing managed UI from an in-process Rust client. No desktop daemon is needed. The WebView talks to a random IPv4 loopback port with a process-specific HttpOnly cookie. The Rust client handles remote TLS, identity, encrypted sync, the local database and the file cache. Android keeps client data under noBackupFilesDir. The web client and onboarding assets are compiled into the native library.

## Build from the repository root

Use JDK 17, Gradle 8.9, the Android SDK (platform 35, build tools 35.0.0 and platform-tools), NDK r27c, stable Rust, CMake, Ninja, Perl and a C compiler. Set ANDROID_HOME and put Gradle, sdkmanager and adb on PATH. On Linux or macOS:

```sh
sdkmanager "platforms;android-35" "build-tools;35.0.0" "ndk;27.2.12479018" "platform-tools"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.2.12479018"
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --locked
gradle -p android :app:assembleDebug
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
```

The first build compiles the crypto dependencies for both ABIs. Android Studio can open this directory with a local Gradle 8.9 installation and the same environment. No release signing keys are needed for debug builds.

## Smoke test

1. Launch on Android 8+ (arm64 phone or x86_64 emulator). Pair as a **new device** from an existing Encollab account or use an invite. Use the server's reachable HTTPS address. On the standard emulator, 10.0.2.2 reaches the development host. Use a hostname matching the server certificate when CA validation is enabled.
2. Send chat messages in both directions. Select an image with the system picker and preview it. Rotate and confirm the client reconnects. Force-stop and reopen to verify keystore persistence, then test lock/unlock.
3. Run `cargo test -p encollab-client android_tests` on the host to check that setup and fallback routes reject missing or incorrect credentials and unexpected hosts.

## Scope

Foreground prototype. The runtime lives until process exit, including while the Activity is hidden. Leaving the app does not lock it. Use the existing lock command. Android can suspend or kill the process. There is no background delivery guarantee, native notification service, biometric unlock, native download export, camera/mic permission handling or bundled Git executable. External navigation is blocked. WebView origin storage is port-specific and may reset on process restart. Uninstalling removes the local identity, so keep a recovery method.
