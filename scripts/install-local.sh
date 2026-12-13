#!/usr/bin/env bash
# scripts/install-local.sh — 把当前工作树按 dist profile 构建后装到本机。
#
#   scripts/install-local.sh                 # 构建 + 安装到 ~/.local/bin/zeroth
#   scripts/install-local.sh --no-build      # 只安装已有的 target/<host>/dist/zeroth
#   scripts/install-local.sh --dry-run       # 只打印会做什么
#   ZEROTH_INSTALL_DIR=/usr/local/bin scripts/install-local.sh
#
# 版本号来自 Cargo.toml；要在本地日期上开新的 dev 版本，先跑
# `scripts/release.sh prepare 0.0.0-dev.YYYYMMDD.1`。旧二进制默认备份成
# `<dir>/zeroth.bak-YYYYmmdd-HHMMSS`，哈希相同时跳过。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DO_BUILD=1
DO_BACKUP=1
DRY_RUN=0
INSTALL_DIR="${ZEROTH_INSTALL_DIR:-$HOME/.local/bin}"

usage() {
	awk 'NR > 1 && /^set -euo/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "${BASH_SOURCE[0]}"
}

die() {
	printf 'install-local: %s\n' "$*" >&2
	exit 1
}

hash_file() {
	if command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$1"
	elif command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$1"
	else
		die "need shasum or sha256sum to verify the install"
	fi | awk '{ print $1 }'
}

while [ $# -gt 0 ]; do
	case "$1" in
	--no-build) DO_BUILD=0 ;;
	--no-backup) DO_BACKUP=0 ;;
	--dry-run) DRY_RUN=1 ;;
	--install-dir)
		[ $# -ge 2 ] || die "--install-dir needs a path"
		INSTALL_DIR="$2"
		shift
		;;
	-h | --help)
		usage
		exit 0
		;;
	*)
		die "unknown option: $1 (try --help)"
		;;
	esac
	shift
done

command -v cargo >/dev/null 2>&1 ||
	die "cargo not on PATH — export PATH=\"\$HOME/.cargo/bin:\$PATH\" and retry"
command -v rustc >/dev/null 2>&1 ||
	die "rustc not on PATH — export PATH=\"\$HOME/.cargo/bin:\$PATH\" and retry"

HOST="$(rustc -vV | awk '/^host:/ { host = $2 } END { if (host) print host }')"
[ -n "$HOST" ] || die "could not read the host target from rustc -vV"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BUILT="$TARGET_DIR/$HOST/dist/zeroth"
DEST="$INSTALL_DIR/zeroth"

if [ "$DO_BUILD" -eq 1 ]; then
	if [ "$DRY_RUN" -eq 1 ]; then
		printf 'would run: bash %s/scripts/release.sh build\n' "$ROOT"
	else
		printf '· building dist profile for %s\n' "$HOST"
		bash "$ROOT/scripts/release.sh" build
	fi
elif [ ! -x "$BUILT" ]; then
	die "no built binary at $BUILT — run without --no-build first"
fi

if [ "$DRY_RUN" -eq 1 ]; then
	printf 'would install: %s -> %s\n' "$BUILT" "$DEST"
	[ "$DO_BACKUP" -eq 1 ] && printf 'would back up: %s -> %s.bak-<timestamp>\n' "$DEST" "$DEST"
	exit 0
fi

[ -x "$BUILT" ] || die "build finished without an executable at $BUILT"
VERSION="$("$BUILT" --version 2>/dev/null | awk '{ print $2 }')"
[ -n "$VERSION" ] || die "$BUILT --version printed nothing"

mkdir -p "$INSTALL_DIR"
if [ -f "$DEST" ] && cmp -s "$BUILT" "$DEST"; then
	printf '✔ %s is already this build (%s)\n' "$DEST" "$VERSION"
	exit 0
fi

if [ -f "$DEST" ] && [ "$DO_BACKUP" -eq 1 ]; then
	BACKUP="$DEST.bak-$(date +%Y%m%d-%H%M%S)"
	cp -p "$DEST" "$BACKUP"
	printf '· backed up %s -> %s\n' "$DEST" "$BACKUP"
fi

install -m 755 "$BUILT" "$DEST"
INSTALLED="$("$DEST" --version 2>/dev/null | awk '{ print $2 }')"
[ "$INSTALLED" = "$VERSION" ] || die "installed binary reports '$INSTALLED', expected '$VERSION'"

BUILD_HASH="$(hash_file "$BUILT")"
DEST_HASH="$(hash_file "$DEST")"
[ "$BUILD_HASH" = "$DEST_HASH" ] || die "hash mismatch after install"

printf '✔ installed %s\n' "$DEST"
printf '  version %s\n' "$VERSION"
printf '  sha256  %s\n' "$DEST_HASH"
ARCHIVE="$ROOT/dist/zeroth-v$VERSION-$HOST.tar.gz"
[ -f "$ARCHIVE" ] && printf '  archive %s\n' "$ARCHIVE"
