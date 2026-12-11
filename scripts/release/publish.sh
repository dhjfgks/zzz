#!/usr/bin/env bash
# scripts/release/publish.sh — 用 dist/ 里的产物创建 CNB Release。
#
#   scripts/release.sh publish 0.1.0                     # 用 dist/，说明取自 CHANGELOG.md
#   scripts/release.sh publish 0.1.0 out/ --notes notes.md
#   scripts/release.sh publish 0.1.0 --dry-run           # 只打印将要调用的接口，不碰任何东西
#
# 前提：CNB_TOKEN 或 CNB_TOKEN_FILE 指向一个有 repo-release:rw 的令牌，且
# tag 已推到远端。流程：先复核产物并写 SHA256SUMS，再创建 Release，然后对每个
# 归档逐个走 CNB 的预签名上传：GET 上传地址 → PUT 文件 → POST 确认。
# 已发布的 Release 视为不可变：检测到同 tag 的 Release 就拒绝，修复要发新版本。
set -euo pipefail
# shellcheck source-path=SCRIPTDIR
# shellcheck source=lib.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib.sh"

rel=""
out_dir=""
notes_file=""
preview=0
while [ $# -gt 0 ]; do
	case "$1" in
	--notes)
		notes_file="$2"
		shift 2
		;;
	--dry-run)
		preview=1
		shift
		;;
	-h | --help)
		sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
		exit 0
		;;
	-*)
		die "publish: unknown option $1"
		;;
	*)
		case "$rel$out_dir" in
		"") rel="$1" ;;
		*)
			if [ -n "$out_dir" ]; then die "publish: unexpected argument $1"; fi
			out_dir="$1"
			;;
		esac
		shift
		;;
	esac
done
[ -n "$rel" ] || die "usage: scripts/release.sh publish VERSION [DIST] [--notes FILE] [--dry-run]"
is_semver "$rel" || die "publish: '$rel' is not a semver version"
[ -n "$out_dir" ] || out_dir="$RELEASE_ROOT/dist"
[ -d "$out_dir" ] || die "publish: no directory at $out_dir"
tag="$(tag_of "$rel")"
repo="$(repo_slug)"

bash "$RELEASE_LIB_DIR/verify.sh" "$out_dir" --version "$rel"
shopt -s nullglob
write_sha256sums "$out_dir" >/dev/null
info "wrote $out_dir/SHA256SUMS"

if [ -z "$notes_file" ]; then
	notes_file="$(mktemp)"
	bash "$RELEASE_LIB_DIR/notes.sh" "$rel" >"$notes_file"
	info "rendered the notes from CHANGELOG.md into $notes_file"
fi
[ -s "$notes_file" ] || die "publish: notes file $notes_file is empty"

uploads=("$out_dir"/*.tar.gz "$out_dir/SHA256SUMS")
api="${CNB_API_ENDPOINT:-${CNB_API_URL:-https://api.cnb.cool}}"

if [ "$preview" -eq 1 ]; then
	info "dry run — would create release $tag in $repo with ${#uploads[@]} files via $api"
	printf 'POST %s/%s/-/releases\n' "$api" "$repo" >&2
	for asset in "${uploads[@]}"; do
		printf '  PUT %s  (then confirm)\n' "$(basename "$asset")" >&2
	done
	ok "dry run complete: $tag with ${#uploads[@]} files (nothing published)"
	exit 0
fi

if [ -n "${CNB_TOKEN_FILE:-}" ]; then
	[ -f "$CNB_TOKEN_FILE" ] || die "publish: no token file at $CNB_TOKEN_FILE"
	token="$(cat "$CNB_TOKEN_FILE")"
else
	token="${CNB_TOKEN:-${ZEROTH_CNB_TOKEN:-}}"
fi
[ -n "$token" ] || die "publish: no CNB token — set CNB_TOKEN or CNB_TOKEN_FILE"

# JSON 字符串转义：说明文字里可能有引号、反斜杠和换行。
json_string() { python3 -c 'import json,sys; print(json.dumps(sys.stdin.read()))'; }

if curl -fsS -H "Authorization: Bearer $token" -H "Accept: application/json" \
	"$api/$repo/-/releases/tags/$tag" >/dev/null 2>&1; then
	die "publish: $repo already has a release $tag — releases are immutable; cut a new version instead"
fi

# CNB 要求 target_commitish：tag 指向的提交；tag 还没在本地时用 HEAD。
target_commitish="$(git -C "$RELEASE_ROOT" rev-parse --verify "$tag^{commit}" 2>/dev/null || git -C "$RELEASE_ROOT" rev-parse HEAD 2>/dev/null || true)"
[ -n "$target_commitish" ] || die "publish: could not resolve the commit for $tag"

body_file="$(mktemp)"
python3 - "$tag" "$tag" "$notes_file" "$rel" "$target_commitish" >"$body_file" <<'PY'
import json, sys
tag, title, notes_file, version, target = sys.argv[1:6]
with open(notes_file, encoding='utf-8') as f:
    body = f.read()
print(json.dumps({
    "tag_name": tag,
    "name": title,
    "body": body,
    "target_commitish": target,
    "prerelease": "-" in version.lstrip('v'),
    "draft": False,
    "make_latest": "false" if "-" in version.lstrip('v') else "true",
}))
PY

info "creating release $tag"
release_json="$(curl -fsS -X POST -H "Authorization: Bearer $token" \
	-H 'Content-Type: application/json' -H 'Accept: application/json' \
	--data-binary "@$body_file" \
	"$api/$repo/-/releases")" || die "publish: could not create release $tag"
release_id="$(printf '%s\n' "$release_json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"

for asset in "${uploads[@]}"; do
	name="$(basename "$asset")"
	size="$(wc -c <"$asset" | tr -d ' ')"
	info "uploading $name ($size bytes)"
	url_json="$(curl -fsS -X POST -H "Authorization: Bearer $token" \
		-H 'Content-Type: application/json' -H 'Accept: application/json' \
		--data "{\"asset_name\":\"$name\",\"overwrite\":false,\"size\":$size}" \
		"$api/$repo/-/releases/$release_id/asset-upload-url")" ||
		die "publish: could not get an upload URL for $name"
	upload_url="$(printf '%s\n' "$url_json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["upload_url"])')"
	verify_url="$(printf '%s\n' "$url_json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["verify_url"])')"
	curl -fsS -X PUT -H 'Content-Type: application/octet-stream' \
		--data-binary "@$asset" "$upload_url" ||
		die "publish: PUT of $name failed"
	# verify_url 是完整地址（可能与 api 的 host 不同），直接从它取出
	# /.../asset-upload-confirmation/... 路径，仍带 Bearer 令牌确认。
	case "$verify_url" in
	*"/asset-upload-confirmation/"*) ;;
	*) die "publish: malformed verify_url for $name: $verify_url" ;;
	esac
	confirm_path="/${verify_url#*://*/}"
	curl -fsS -X POST -H "Authorization: Bearer $token" -H "Accept: application/json" "$api$confirm_path" >/dev/null ||
		die "publish: confirmation of $name failed"
	ok "$name"
done

ok "published $tag at https://cnb.cool/$repo/-/releases/tag/$tag"
