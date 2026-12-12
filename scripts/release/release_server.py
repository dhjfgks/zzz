#!/usr/bin/env python3
"""A stand-in for github.com's release pages, so install.sh can be tested
offline against real archives (docs/ops/release.md).

    python3 scripts/release/release_server.py DIST TAG [INSTALLER] [ART]

Serves DIST's files at /releases/download/TAG/<name>, redirects
/releases/latest to /releases/tag/TAG the way GitHub does (the installer and
a stable build's update check both read the tag off that redirect), answers
/releases/tag/TAG with a stub page and the API's release list at
/repos/OWNER/REPO/releases (preview and dev checks read that instead), and —
given INSTALLER, a path to
install.sh — serves it at /install.sh, where `zeroth update` fetches it
from a non-GitHub base (docs/ops/update.md). Given ART, a directory, its
files are served at /art/<name>: where the installer reads its banner
artwork from when ZEROTH_INSTALL_ART_BASE_URL points here, so a preview can
be tested without the network. Binds an ephemeral port on 127.0.0.1 and
prints it on the first line of stdout; the selftest and the smoke suite
point ZEROTH_INSTALL_BASE_URL / ZEROTH_UPDATE_URL at it, and
`scripts/release.sh download --from`.
"""
import http.server
import json
import os
import socketserver
import sys

DIST, TAG = sys.argv[1], sys.argv[2]
INSTALLER = sys.argv[3] if len(sys.argv) > 3 else None
ART = sys.argv[4] if len(sys.argv) > 4 else None

# CNB Release 接口的最小替身：GET /-/releases/tags/<tag> 给出 release 及其
# 资产名，POST asset-upload-url 发预签名地址，PUT 落盘，POST confirmation
# 把资产名登记进 release。/publish 只做这件事，让追加模式的 selftest
# 不依赖真实仓库和网络。
RELEASES = {}
UPLOADS = {}


TARGETS = (
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
)


def _asset_names(dist):
    """The release's asset names: DIST's files, plus the archive name TAG
    implies for every target DIST already holds one for. TAG decides the
    archive's name (a stand-in for a release of TAG over a binary packaged
    under another version), and the archive file itself only has to exist for
    the one TAG DIST was packaged as — the others are for checks that resolve
    a version without downloading it."""
    try:
        names = sorted(os.listdir(dist))
    except OSError:
        names = []
    held = tuple(t for t in TARGETS if any(n.endswith(f"-{t}.tar.gz") for n in names))
    implied = [f"zeroth-{TAG}-{t}.tar.gz" for t in held]
    return sorted(set(names) | set(implied) | {"SHA256SUMS"})


# The published release list an early-access channel reads (preview/dev go
# through GitHub's API, not the /releases/latest redirect): one release, this
# TAG, carrying exactly the assets DIST holds. `prerelease` follows the tag's
# own prerelease part, the way a real publication does.
def _releases_json():
    tag = TAG
    bare = tag[1:] if tag.startswith("v") else tag
    return json.dumps([{
        "tag_name": tag,
        "prerelease": "-" in bare,
        "draft": False,
        "assets": [{"name": name} for name in _asset_names(DIST)],
    }]).encode()


def _feed_xml():
    """The Atom feed the update check reads: one entry for TAG, linked to its
    release page the way GitHub writes it. Tags come from the page URL, not
    the title, exactly like the real feed."""
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<feed xmlns="http://www.w3.org/2005/Atom">\n'
        "  <title>Release notes from zeroth</title>\n"
        "  <entry>\n"
        f'    <link rel="alternate" type="text/html" href="/releases/tag/{TAG}"/>\n'
        f"    <title>{TAG}</title>\n"
        "  </entry>\n"
        "</feed>\n"
    ).encode()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_args):  # quiet
        pass

    def _send(self, status, body=b"", ctype="application/octet-stream", head=False, location=None):
        self.send_response(status)
        if location:
            self.send_header("Location", location)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if not head:
            self.wfile.write(body)

    def _route(self, head):
        path = self.path.split("?", 1)[0]
        if path.endswith(f"/-/releases/tags/{TAG}"):
            if TAG not in RELEASES:
                return self._send(404, b"not found", "text/plain", head)
            return self._send(200, json.dumps(RELEASES[TAG]).encode(), "application/json", head)
        if path.endswith("/-/releases") and self.command == "POST":
            length = int(self.headers.get("Content-Length", 0))
            body = json.loads(self.rfile.read(length) or b"{}")
            tag = body.get("tag_name", TAG)
            release = {"id": "rel-1", "tag_name": tag, "assets": []}
            RELEASES[tag] = release
            return self._send(201, json.dumps(release).encode(), "application/json")
        if "/-/releases/rel-1/asset-upload-url" in path and self.command == "POST":
            length = int(self.headers.get("Content-Length", 0))
            body = json.loads(self.rfile.read(length) or b"{}")
            name = os.path.basename(body.get("asset_name", ""))
            token = str(len(UPLOADS) + 1)
            UPLOADS[token] = {"name": name, "data": b"", "overwrite": bool(body.get("overwrite", False))}
            base = f"http://{self.headers.get('Host', '127.0.0.1')}"
            payload = {
                "upload_url": f"{base}/-/upload/{token}",
                "verify_url": f"{base}/-/releases/rel-1/asset-upload-confirmation/{token}/{name}",
            }
            return self._send(201, json.dumps(payload).encode(), "application/json")
        if path.startswith("/-/upload/") and self.command == "PUT":
            token = path[len("/-/upload/"):]
            length = int(self.headers.get("Content-Length", 0))
            UPLOADS[token]["data"] = self.rfile.read(length)
            return self._send(200, b"", "text/plain")
        if "/-/releases/rel-1/asset-upload-confirmation/" in path and self.command == "POST":
            token = path.split("/-/releases/rel-1/asset-upload-confirmation/", 1)[1].split("/", 1)[0]
            item = UPLOADS[token]
            assets = next(iter(RELEASES.values()))["assets"]
            if any(a["name"] == item["name"] for a in assets) and not item["overwrite"]:
                return self._send(409, b"asset exists", "text/plain")
            target = os.path.join(DIST, item["name"])
            with open(target, "wb") as fh:
                fh.write(item["data"])
            assets = [a for a in assets if a["name"] != item["name"]]
            assets.append({"name": item["name"], "id": str(len(assets) + 1)})
            next(iter(RELEASES.values()))["assets"] = assets
            return self._send(200, b"", "application/json")
        # The repo may be addressed with an owner/repo path (the API route
        # needs one), so every page is matched on its tail, not the whole path.
        if path.endswith("/-/releases/latest") or path.endswith("/releases/latest"):
            return self._send(302, head=head, location=f"/-/releases/tag/{TAG}")
        if path.endswith(f"/-/releases/tag/{TAG}") or path.endswith(f"/releases/tag/{TAG}"):
            return self._send(200, b"<html>release</html>", "text/html", head)
        if path.endswith("/-/releases.atom") or path.endswith("/releases.atom"):
            return self._send(200, _feed_xml(), "application/atom+xml", head)
        if (path.endswith("/-/releases") or
                ("/repos/" in path and path.split("?", 1)[0].endswith("/releases"))):
            return self._send(200, _releases_json(), "application/json", head)
        if path.endswith("/install.sh") and INSTALLER and os.path.isfile(INSTALLER):
            with open(INSTALLER, "rb") as fh:
                return self._send(200, fh.read(), "text/x-shellscript", head)
        if path.startswith("/art/") and ART:
            name = os.path.basename(path[len("/art/"):])
            full = os.path.join(ART, name)
            if os.path.isfile(full):
                with open(full, "rb") as fh:
                    return self._send(200, fh.read(), "image/png", head)
        # 公开下载走主站，携带 API 令牌可能返回 400，且不应泄露给下载端。
        if "/-/releases/download/" in path and self.headers.get("Authorization"):
            return self._send(400, b'{"errcode":400}', "application/json", head)
        # CNB 的下载路径只认 JSON，带二进制 Accept 会 406。照抄这条，
        # 免得 publish.sh 又用本地索引静默覆盖合并后的 SHA256SUMS。
        if "application/octet-stream" in (self.headers.get("Accept") or ""):
            return self._send(406, b'{"errcode":406}', "application/json", head)
        for prefix in (f"/-/releases/download/{TAG}/", f"/releases/download/{TAG}/"):
            if prefix in path:
                name = os.path.basename(path.split(prefix, 1)[1])
                full = os.path.join(DIST, name)
                if os.path.isfile(full):
                    with open(full, "rb") as fh:
                        return self._send(200, fh.read(), head=head)
        if "/-/releases/download/" in path and self.command == "GET":
            tail = path.split("/-/releases/download/", 1)[1]
            _, _, name = tail.partition("/")
            token = next((t for t, v in UPLOADS.items() if v["name"] == os.path.basename(name)), None)
            if token is not None:
                return self._send(200, UPLOADS[token]["data"], head=head)
        return self._send(404, b"not found", "text/plain", head)

    def do_GET(self):
        self._route(False)

    def do_HEAD(self):
        self._route(True)

    def do_POST(self):
        self._route(False)

    def do_PUT(self):
        self._route(False)


class Server(socketserver.TCPServer):
    allow_reuse_address = True


with Server(("127.0.0.1", 0), Handler) as server:
    print(server.server_address[1], flush=True)
    server.serve_forever()
