#!/usr/bin/env bash
# 打开发预览包：dist/SoulFloat-<版本>-universal.zip、同名 .dmg 与 SHA256SUMS。
#
# 前置：npm run build -- --universal（或自行构建并组装 build/SoulFloat.app）。
# 产物是 ad-hoc 签名、未公证的 app；首次打开需要“仍要打开”。
#
# 环境变量：
#   EXPECTED_VERSION=...  与 package.json 的 version 不一致时失败（发布 tag 校验用）
set -euo pipefail

cd "$(dirname "$0")/.."

APP="build/SoulFloat.app"
BIN="$APP/Contents/MacOS/soul-float"
VERSION="$(node -p "require('./package.json').version")"

if [[ -n "${EXPECTED_VERSION:-}" && "$EXPECTED_VERSION" != "$VERSION" ]]; then
  echo "error: 期望版本 $EXPECTED_VERSION，与 package.json 的 $VERSION 不一致" >&2
  exit 1
fi

if [[ ! -x "$BIN" ]]; then
  echo "error: $BIN 不存在；先运行 npm run build -- --universal" >&2
  exit 1
fi

ARCHS="$(lipo -archs "$BIN")"
case " $ARCHS " in
  *" arm64 "*) ;;
  *) echo "error: 产物缺 arm64：$ARCHS" >&2; exit 1 ;;
esac
case " $ARCHS " in
  *" x86_64 "*) ;;
  *) echo "error: 产物缺 x86_64：$ARCHS" >&2; exit 1 ;;
esac

rm -rf dist
mkdir -p dist

ZIP="dist/SoulFloat-${VERSION}-universal.zip"
DMG="dist/SoulFloat-${VERSION}-universal.dmg"

ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
ditto "$APP" "$STAGE/SoulFloat.app"
ln -s /Applications "$STAGE/Applications"
hdiutil create \
  -volname "SoulFloat" \
  -srcfolder "$STAGE" \
  -ov -format UDZO \
  "$DMG" >/dev/null

(
  cd dist
  shasum -a 256 ./*.zip ./*.dmg > SHA256SUMS
)

echo "packaged ${VERSION}（${ARCHS}）"
ls -lh dist
echo "note: ad-hoc 签名，未公证；首次打开需在系统设置里放行一次。"
