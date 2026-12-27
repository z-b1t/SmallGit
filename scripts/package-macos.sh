#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin ]]; then
  echo "请在安装了 macOS SDK 和 aarch64-apple-darwin 目标的 Mac 上执行此脚本。" >&2
  exit 1
fi

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"
target=aarch64-apple-darwin
cargo build --release --locked --target "$target"
mkdir -p dist
stage="$(mktemp -d "$PWD/dist/.macos.XXXXXXXX")"
trap 'rm -rf -- "$stage"' EXIT
app="$stage/SmallGit.app"
zip="$stage/SmallGit-macOS-arm64.zip"

cargo metadata --format-version 1 --locked --filter-platform "$target" |
  python3 packaging/macos/bundle.py "$app" "$target"
plutil -lint "$app/Contents/Info.plist"
test "$(lipo -archs "$app/Contents/MacOS/SmallGit")" = arm64
xcrun swift packaging/macos/icon.swift "$stage/SmallGit.iconset"
iconutil -c icns "$stage/SmallGit.iconset" -o "$app/Contents/Resources/SmallGit.icns"

# Sign only after all files have been assembled. CI builds use ad hoc signing.
if [[ -n "${MACOS_SIGN_IDENTITY:-}" || -n "${MACOS_NOTARY_PROFILE:-}" ]]; then
  : "${MACOS_SIGN_IDENTITY:?Missing Developer ID Application identity}"
  : "${MACOS_NOTARY_PROFILE:?Missing notarytool keychain profile}"
  codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$app"
  ditto -c -k --keepParent "$app" "$stage/submit.zip"
  xcrun notarytool submit "$stage/submit.zip" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
  xcrun stapler staple "$app"
  xcrun stapler validate "$app"
else
  codesign --force --sign - "$app"
fi

ditto -c -k --keepParent "$app" "$zip"
ditto -x -k "$zip" "$stage/check"
restored="$stage/check/SmallGit.app"
test -x "$restored/Contents/MacOS/SmallGit"
test -s "$restored/Contents/Resources/SmallGit.icns"
for file in LICENSE README.md assets/smallgit.png docs/usage.md docs/screenshots/*.png; do
  cmp "$file" "$restored/Contents/Resources/$file"
done
test -s "$restored/Contents/Resources/licenses/dependencies.txt"
codesign --verify --strict --verbose=2 "$restored"
mv -f "$zip" dist/SmallGit-macOS-arm64.zip
shasum -a 256 dist/SmallGit-macOS-arm64.zip
