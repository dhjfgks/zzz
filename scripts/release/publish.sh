#!/usr/bin/env bash
# scripts/release/publish.sh — 用 dist/ 里的产物创建或追加 GitHub Release。
#
#   scripts/release.sh publish 0.1.0                     # 用 dist/，说明取自 CHANGELOG.md
#   scripts/release.sh publish 0.1.0 out/ --notes notes.md
#   scripts/release.sh publish 0.1.0 --dry-run           # 只打印将要调用的接口，不碰任何东西
#   scripts/release.sh publish 0.1.0 --append            # Release 已存在时追加资产
#
# 前提：GH_TOKEN 或 GITHUB_TOKEN（GitHub Actions 自动提供）指向一个有
# contents:write 的令牌，且 tag 已推到远端。流程：先复核产物并写 SHA256SUMS，再
# 创建 Release，然后对每个归档走 GitHub 的资产上传：
# POST /repos/{repo}/releases/{id}/assets?name=… 直接带文件体。
# 默认已发布的 Release 视为不可变：检测到同 tag 的 Release 就拒绝，修复要发新版本。
# --append 用于跨平台协作：release 工作流先建一个 Release（只含 Linux 产物），
# macOS job 随后用同一 tag 追加自己的归档。追加时先 GET 现有 Release 的
# 资产列表，同名资产拒绝覆盖；本地 SHA256SUMS 与线上版本合并后再上传（先删线上的
# 再传合并版），保证安装器从一个文件里读到全部平台的校验和。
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
[ -n "$rel" ] || die "publish: usage: scripts/release.sh publish VERSION [DIST] [--notes FILE] [--append] [--dry-run]"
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
api="${GITHUB_API_ENDPOINT:-${GITHUB_API_URL:-https://api.github.com}}"
# 资产上传在独立的 uploads host 上；selftest 把两个端点都指向替身服务器。
uploads_api="${GITHUB_UPLOADS_ENDPOINT:-https://uploads.github.com}"
# Release 资产的公开下载地址走主站，和 install.sh 的 BASE_URL 保持一致；
# selftest 可把它指向替身服务器，不必碰真实网络。
web="${GITHUB_WEB_ENDPOINT:-${GITHUB_WEB_URL:-https://github.com}}"

if [ "$preview" -eq 1 ]; then
	if [ "$append" -eq 1 ]; then
		info "dry run — would append to release $tag in $repo with ${#uploads[@]} archives and a merged SHA256SUMS via $api"
		printf 'GET %s/repos/%s/releases/tags/%s\n' "$api" "$repo" "$tag" >&2
	else
		info "dry run — would create release $tag in $repo with $((${#uploads[@]} + 1)) files via $api"
		printf 'POST %s/repos/%s/releases\n' "$api" "$repo" >&2
	fi
	for asset in "${uploads[@]}"; do
		printf '  POST %s  (asset upload)\n' "$(basename "$asset")" >&2
	done
	printf '  POST SHA256SUMS  (asset upload)\n' >&2
	ok "dry run complete: $tag (nothing published)"
	exit 0
fi

if [ -n "${GH_TOKEN_FILE:-}" ]; then
	[ -f "$GH_TOKEN_FILE" ] || die "publish: no token file at $GH_TOKEN_FILE"
	token="$(cat "$GH_TOKEN_FILE")"
else
	token="${GH_TOKEN:-${GITHUB_TOKEN:-}}"
fi
[ -n "$token" ] || die "publish: no GitHub token — set GH_TOKEN or GITHUB_TOKEN"

# GitHub REST 的通用头；资产上传另加 Content-Type。
auth=(-H "Authorization: Bearer $token" -H "Accept: application/vnd.github+json" -H "X-GitHub-Api-Version: 2022-11-28")

existing_json=""
release_meta="$(mktemp)"
if curl -fsS "${auth[@]}" \
	"$api/repos/$repo/releases/tags/$tag" >"$release_meta" 2>/dev/null; then
	existing_json="$(cat "$release_meta")"
fi
rm -f "$release_meta"

if [ -n "$existing_json" ] && [ "$append" -eq 0 ]; then
	die "publish: $repo already has a release $tag — releases are immutable; cut a new version instead"
fi

sums_asset_id=""
if [ -n "$existing_json" ]; then
	release_id="$(printf '%s\n' "$existing_json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"
	[ -n "$release_id" ] || die "publish: existing release $tag has no id"
	info "reusing existing release $tag ($release_id)"

	# 同名资产一律拒绝：先读线上资产名，再检查本地归档。SHA256SUMS 例外，
	# 它是所有平台共用的索引，追加时必须合并后覆盖（GitHub 不允许同名，
	# 先按 id 删掉线上的那份再传）。
	asset_names="$(printf '%s\n' "$existing_json" | python3 -c '
import json, sys
for a in json.load(sys.stdin).get("assets") or []:
    print(a.get("name", ""))
')"
	sums_asset_id="$(printf '%s\n' "$existing_json" | python3 -c '
import json, sys
for a in json.load(sys.stdin).get("assets") or []:
    if a.get("name") == "SHA256SUMS":
        print(a.get("id", ""))
')"
	for asset in "${uploads[@]}"; do
		name="$(basename "$asset")"
		if grep -Fxq "$name" <<<"$asset_names"; then
			die "publish: $name is already on release $tag — refusing to overwrite"
		fi
	done

	sums_file="$out_dir/SHA256SUMS"
	remote_sums="$(mktemp)"
	if curl -fsS -H "Authorization: Bearer $token" -H "Accept: application/octet-stream" \
		-o "$remote_sums" "$web/$repo/releases/download/$tag/SHA256SUMS" 2>/dev/null; then
		python3 - "$remote_sums" "$sums_file" >"$sums_file.new" <<'PY'
import sys
rows = {}
for path in sys.argv[1:3]:
    try:
        with open(path, encoding='utf-8') as f:
            for line in f:
                parts = line.split()
                if len(parts) == 2 and parts[1] not in rows:
                    rows[parts[1]] = parts[0]
    except OSError:
        pass
for name in sorted(rows):
    print('%s  %s' % (rows[name], name))
PY
		mv "$sums_file.new" "$sums_file"
		info "merged SHA256SUMS from $tag and the local build"
	else
		warn "no SHA256SUMS on release $tag — uploading the local copy"
	fi
	rm -f "$remote_sums" "$sums_file.new"
else
	# GitHub 要求 target_commitish：tag 指向的提交；tag 还没在本地时用 HEAD。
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
	release_id="$(curl -fsS -X POST "${auth[@]}" \
		-H 'Content-Type: application/json' \
		--data-binary "@$body_file" \
		"$api/repos/$repo/releases" |
		python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')" ||
		die "publish: could not create release $tag"
	rm -f "$body_file"
fi

uploads=("${uploads[@]}" "$out_dir/SHA256SUMS")
for asset in "${uploads[@]}"; do
	name="$(basename "$asset")"
	size="$(wc -c <"$asset" | tr -d ' ')"
	info "uploading $name ($size bytes)"
	if [ "$name" = "SHA256SUMS" ] && [ -n "$sums_asset_id" ]; then
		curl -fsS -X DELETE "${auth[@]}" \
			"$api/repos/$repo/releases/assets/$sums_asset_id" >/dev/null ||
			die "publish: could not delete the old SHA256SUMS asset"
	fi
	curl -fsS -X POST "${auth[@]}" -H 'Content-Type: application/octet-stream' \
		--data-binary "@$asset" \
		"$uploads_api/repos/$repo/releases/$release_id/assets?name=$name" >/dev/null ||
		die "publish: upload of $name failed"
done

ok "published $tag: $web/$repo/releases/tag/$tag"
