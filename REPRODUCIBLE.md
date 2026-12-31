# Rebuilding release files

Check out the exact release commit with LF line endings. Run from the repository root with Bash and Python 3.12.10. Replace the example label with the published tag. Earlier releases made before this workflow used different inputs.

| Host | Command |
| --- | --- |
| Linux x86_64 with Docker, file and binutils | `bash scripts/reproduce linux v0.2.3` |
| Windows x64 with Git Bash, Visual Studio 2022 C++ tools, Windows SDK and NASM 2.16.03 | `bash scripts/reproduce windows v0.2.3` |
| Apple Silicon with Xcode command line tools | `bash scripts/reproduce macos v0.2.3` |

On Windows and macOS install Rust with `rustup toolchain install 1.101.0 --profile minimal`. Linux uses the Rust 1.101.0 Alpine image pinned by digest and SHA-256 checked kernel headers. Both full Dockerfiles use the same release build script. The compact Dockerfiles consume existing binaries. Container timestamps and image metadata are outside the binary comparison.

The command builds twice with separate Cargo target directories and compares the complete archives. A mismatch stops the release. Inspect `target-rebuild.*` for both outputs. Compare `dist-client/` and `dist-server/` with the published checksums. For example, on Linux run `sha256sum dist-client/* dist-server/*` and compare each basename with the same entry in SHA256SUMS.txt. To isolate compression differences, compare the extracted binaries too.

Cargo uses committed lockfiles. The packaging script fixes member names, order, permissions, owner IDs and timestamps. It excludes machine-specific file metadata. Use the same Python and zlib versions when checking the compressed bytes. Run `python3 scripts/test_package.py` to test metadata independence.

## Embedded JavaScript

Cargo release builds use the locked Rust Oxc toolchain to minify the four client scripts. Debug builds and files served from `--web-dir` stay unchanged. Each minified script links to the matching GitHub release asset, for example `https://github.com/encrypted-collaboration/encollab/releases/download/v0.2.4/app.js.map` for tag `v0.2.4`.

The tag affects the client binary. The release workflows and `scripts/reproduce` set `ENCOLLAB_RELEASE_TAG` automatically. For direct Cargo or Gradle builds, export it before building if the tag differs from the default `v<Cargo package version>`.

Compare `sha256sum dist-maps/*.js.map` with the client checksums after running `scripts/reproduce`. The release workflow checks that all platforms produce identical maps. Each map includes its original source. If DevTools blocks the cross-origin download, download the matching map from the same release, open the minified script in Chrome DevTools Sources, right-click the editor and choose **Add source map** with the local file URL.

## Android

Follow [Android setup](android/README.md) and the [Android workflow](.github/workflows/android.yml). The release label and the commit timestamp are version inputs. Use increasing commit timestamps for successive releases. The workflow builds both ABIs twice with fresh Rust targets and clean Gradle outputs. It compares unsigned APKs and reports their SHA-256 hashes in the run summary before signing. Debug keystores and production signatures are outside this comparison.

## Independent verification

The automated comparisons detect variation across clean builds on a single runner. They cannot guarantee identical results on another machine with different native tools. Match the release runner's SDK, compiler, linker and compression library versions. Windows, macOS and Android runners still receive updates. Signing a release and verifying its provenance are separate from reproducing its bytes.
