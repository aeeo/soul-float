#!/usr/bin/env bash
# 组装可运行的 SoulFloat.app：release 二进制 + Info.plist + 应用图标 + ad-hoc 签名。
# 不联网、不安装依赖；先跑 `npm run build`（或 cargo build --release）。
#
# 用法：scripts/build-app.sh
# 环境变量：
#   SOULFLOAT_BIN=...     要打包的二进制（默认 src-tauri/target/release/soul-float）
#   SOULFLOAT_VERSION=... 覆盖 CFBundleShortVersionString（默认取 package.json 的 version）
#   BUILD_NUMBER=...      覆盖 CFBundleVersion
set -euo pipefail

cd "$(dirname "$0")/.."

BIN="${SOULFLOAT_BIN:-src-tauri/target/release/soul-float}"
APP="build/SoulFloat.app"
VERSION="${SOULFLOAT_VERSION:-$(node -p "require('./package.json').version")}"

if [[ ! -x "$BIN" ]]; then
  echo "缺少 $BIN；先运行：npm run build" >&2
  exit 1
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp "$BIN" "$APP/Contents/MacOS/soul-float"
chmod +x "$APP/Contents/MacOS/soul-float"
cp src-tauri/Info.plist "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"
cp Resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"

plutil -replace CFBundleShortVersionString -string "$VERSION" "$APP/Contents/Info.plist"
if [[ -n "${BUILD_NUMBER:-}" ]]; then
  plutil -replace CFBundleVersion -string "$BUILD_NUMBER" "$APP/Contents/Info.plist"
fi
plutil -replace CFBundleIconFile -string AppIcon "$APP/Contents/Info.plist"

# 预览构建没有 Developer ID，也不做公证：这里只做 ad-hoc 签名，让 codesign --verify 通过。
codesign --force --sign - --identifier space.soul.float "$APP"
codesign --verify --strict --verbose=2 "$APP"

# build/ 只是开发副本：Spotlight 由 .metadata_never_index 挡住；
# 启动台 / Finder 的图标来自 LaunchServices 登记，要显式注销，免得到处都是重复图标。
: > build/.metadata_never_index
LSREGISTER=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
if [[ -x "$LSREGISTER" ]]; then
  "$LSREGISTER" -u "$APP" >/dev/null 2>&1 || echo "warn: LaunchServices 注销失败（不影响构建）" >&2
fi

echo "$APP"
