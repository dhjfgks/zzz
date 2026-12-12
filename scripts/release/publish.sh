#!/usr/bin/env bash
# scripts/release/publish.sh — 用 dist/ 里的产物创建或追加 CNB Release。
#
#   scripts/release.sh publish 0.1.0                     # 用 dist/，说明取自 CHANGELOG.md
#   scripts/release.sh publish 0.1.0 out/ --notes notes.md
#   scripts/release.sh publish 0.1.0 --dry-run           # 只打印将要调用的接口，不碰任何东西
#   scripts/release.sh publish 0.1.0 --append            # Release 已存在时追加资产
#
# 前提：CNB_TOKEN 或 CNB_TOKEN_FILE 指向一个有 repo-release:rw 的令牌，且
# tag 已推到远端。流程：先复核产物并写 SHA256SUMS，再创建 Release，然后对每个
# 归档逐个走 CNB 的预签名上传：GET 上传地址 → PUT 文件 → POST 确认。
# 默认已发布的 Release 视为不可变：检测到同 tag 的 Release 就拒绝，修复要发新版本。
# --append 用于跨平台协作：CNB SaaS 上创建一个 Release（只含 Linux 产物），
# 其他平台的构建机随后用同一 tag 追加自己的归档。追加时先 GET 现有 Release 的
# 资产列表，同名资产拒绝覆盖；本地 SHA256SUMS 与线上版本合并后再上传，
# 保证安装器从一个文件里读到全部平台的校验和。
set -euo pipefail
# shellcheck source-path=SCRIPTDIR
# shellcheck source=lib.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib.sh"

rel=""
out_dir=""
notes_file=""
preview=0
append=0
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
	--append)
		append=1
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
[ -n "$rel" ] || die "usage: scripts/release.sh publish VERSION [DIST] [--notes FILE] [--append] [--dry-run]"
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

uploads=("$out_dir"/*.tar.gz)
api="${CNB_API_ENDPOINT:-${CNB_API_URL:-https://api.cnb.cool}}"
# Release 资产的公开下载地址走主站，和 install.sh 的 BASE_URL 保持一致；
# selftest 可把它指向替身服务器，不必碰真实网络。
web="${CNB_WEB_ENDPOINT:-${CNB_WEB_URL:-https://cnb.cool}}"

if [ "$preview" -eq 1 ]; then
	if [ "$append" -eq 1 ]; then
		info "dry run — would append to release $tag in $repo with ${#uploads[@]} archives and a merged SHA256SUMS via $api"
		printf 'GET %s/%s/-/releases/tags/%s\n' "$api" "$repo" "$tag" >&2
	else
		info "dry run — would create release $tag in $repo with $((${#uploads[@]} + 1)) files via $api"
		printf 'POST %s/%s/-/releases\n' "$api" "$repo" >&2
	fi
	for asset in "${uploads[@]}"; do
		printf '  PUT %s  (then confirm)\n' "$(basename "$asset")" >&2
	done
	printf '  PUT SHA256SUMS  (then confirm)\n' >&2
	ok "dry run complete: $tag (nothing published)"
	exit 0
fi

if [ -n "${CNB_TOKEN_FILE:-}" ]; then
	[ -f "$CNB_TOKEN_FILE" ] || die "publish: no token file at $CNB_TOKEN_FILE"
	token="$(cat "$CNB_TOKEN_FILE")"
else
	token="${CNB_TOKEN:-${ZEROTH_CNB_TOKEN:-}}"
fi
[ -n "$token" ] || die "publish: no CNB token — set CNB_TOKEN or CNB_TOKEN_FILE"

# 只重试尚未创建或尚未上传索引的 Release，不能重试已经开始的上传。
not_ready() {
	warn "publish: $tag is not ready on CNB — waiting for the initial release and SHA256SUMS"
	exit 75
}

existing_json=""
release_meta="$(mktemp)"
trap 'rm -f "$release_meta"' EXIT
status="$(curl -sS -o "$release_meta" -w '%{http_code}' -H "Authorization: Bearer $token" -H "Accept: application/json" \
	"$api/$repo/-/releases/tags/$tag")" || die "publish: release lookup failed"
case "$status" in
200)
	existing_json="$(cat "$release_meta")"
	[ -n "$existing_json" ] || die "publish: empty release response"
	;;
404) if [ "$append" -eq 1 ]; then not_ready; fi ;;
*) die "publish: release lookup returned HTTP $status" ;;
esac

if [ -n "$existing_json" ] && [ "$append" -eq 0 ]; then
	die "publish: $repo already has a release $tag — releases are immutable; cut a new version instead"
fi

if [ -n "$existing_json" ]; then
	release_id="$(printf '%s\n' "$existing_json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"
	[ -n "$release_id" ] || die "publish: existing release $tag has no id"
	info "reusing existing release $tag ($release_id)"

	# 同名资产一律拒绝：先读线上资产名，再检查本地归档。SHA256SUMS 例外，
	# 它是所有平台共用的索引，追加时必须合并后覆盖。
	asset_names="$(printf '%s\n' "$existing_json" | python3 -c '
import json, sys
for a in json.load(sys.stdin).get("assets") or []:
    print(a.get("name", ""))
')"
	for asset in "${uploads[@]}"; do
		name="$(basename "$asset")"
		if grep -Fxq "$name" <<<"$asset_names"; then
			die "publish: $name is already on release $tag — refusing to overwrite"
		fi
	done

	# 不要给 CNB 的下载路径发 Accept: application/octet-stream——它只认
	# JSON，会回 406，这里就会静默退回“本地索引”把别的平台的条目抹掉。
	# 2026-12-12 的 macOS 追加就这样只剩了两条 darwin 记录。
	sums_file="$out_dir/SHA256SUMS"
	grep -Fxq SHA256SUMS <<<"$asset_names" || not_ready
	remote_sums="$(mktemp)"
	trap 'rm -f "$release_meta" "$remote_sums" "$sums_file.new"' EXIT
	# 公开下载不携带 API 凭据，避免主站拒绝请求或重定向时泄漏。
	curl -fsSL --retry 2 \
		-o "$remote_sums" "$web/$repo/-/releases/download/$tag/SHA256SUMS" ||
		die "publish: could not read SHA256SUMS from $tag — refusing to overwrite the shared index"
	python3 - "$release_meta" "$remote_sums" "$sums_file" >"$sums_file.new" <<'PY'
import json, re, sys
with open(sys.argv[1], encoding="utf-8") as f:
    assets = {a["name"]: a for a in json.load(f)["assets"] if a["name"].endswith(".tar.gz")}
rows = {}
for path in sys.argv[2:]:
    with open(path, encoding="utf-8") as f:
        for line in f:
            parts = line.split()
            if len(parts) != 2 or not re.fullmatch(r"[0-9a-f]{64}", parts[0]) or parts[1] in rows:
                sys.exit("publish: invalid or duplicate SHA256SUMS entry")
            rows[parts[1]] = parts[0]
    if path == sys.argv[2]:
        if not assets or rows.keys() != assets.keys():
            sys.exit("publish: SHA256SUMS does not match existing archives")
        for name, asset in assets.items():
            if asset.get("hash_algo") == "sha256" and asset.get("hash_value") != rows[name]:
                sys.exit("publish: checksum mismatch for " + name)
for name in sorted(rows):
    print('%s  %s' % (rows[name], name))
PY
	mv "$sums_file.new" "$sums_file"
	info "merged SHA256SUMS from $tag and the local build"
else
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
fi

uploads=("${uploads[@]}" "$out_dir/SHA256SUMS")
for asset in "${uploads[@]}"; do
	name="$(basename "$asset")"
	size="$(wc -c <"$asset" | tr -d ' ')"
	overwrite=false
	if [ "$name" = SHA256SUMS ]; then overwrite=true; fi
	info "uploading $name ($size bytes)"
	url_json="$(curl -fsS -X POST -H "Authorization: Bearer $token" \
		-H 'Content-Type: application/json' -H 'Accept: application/json' \
		--data "{\"asset_name\":\"$name\",\"overwrite\":$overwrite,\"size\":$size}" \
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

ok "published $tag at $web/$repo/-/releases/tag/$tag"
