//! `zeroth update` 的本地发布 fixture，不会替换真实安装。

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;

#[test]
fn cli_pins_the_version_from_each_channel_without_touching_a_real_install() {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        _ => return,
    };
    let install = tempfile::tempdir().expect("private installed-binary directory");
    let exe = install.path().join("zeroth");
    std::fs::copy(env!("CARGO_BIN_EXE_zeroth"), &exe).expect("copy test binary out of target/");
    let releases = [
        ("v77.0.0", false, false),
        ("v78.0.0-rc.20261203.2", true, false),
        ("v78.0.0-rc.20261203.10", true, false),
        ("v79.0.0-dev.20261203.10", true, false),
        ("v79.0.0-dev.20261204.1", true, false),
        ("v80.0.0-rc.1", true, true),
    ]
    .map(|(tag, prerelease, draft)| {
        json!({
            "tag_name": tag,
            "prerelease": prerelease,
            "draft": draft,
            "assets": [
                {"name": format!("zeroth-{tag}-{target}.tar.gz")},
                {"name": "SHA256SUMS"},
            ],
        })
    });
    let releases = serde_json::to_string(&releases).expect("encode releases");
    let installer = "#!/bin/sh\nmain() { test \"$ZEROTH_INSTALL_DIR\" = \"$TEST_INSTALL_DIR\" || exit 41; printf 'selected=%s\\n' \"$ZEROTH_VERSION\"; }\nmain \"$@\"\n";
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("listener address");
    listener.set_nonblocking(true).expect("nonblocking fixture");
    let (stop_tx, stop_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut paths = Vec::new();
        while matches!(stop_rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            let (mut stream, _) = match listener.accept() {
                Ok(peer) => peer,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::Interrupted
                            | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(err) => panic!("accept: {err}"),
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut request = line.split_whitespace();
            let method = request.next().unwrap().to_string();
            let path = request.next().unwrap().to_string();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            let (status, headers, body) = match path.as_str() {
                "/test/zeroth/-/releases/latest" => (
                    "302 Found",
                    "Location: /test/zeroth/-/releases/tag/v77.0.0\r\n",
                    "",
                ),
                "/test/zeroth/-/releases/tag/v77.0.0" => ("200 OK", "", ""),
                "/api/test/zeroth/-/releases?page=1&page_size=100" => (
                    "200 OK",
                    "Content-Type: application/json\r\n",
                    releases.as_str(),
                ),
                "/test/zeroth/install.sh" => ("200 OK", "", installer),
                _ => ("404 Not Found", "", ""),
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                body.len(),
            )
            .unwrap();
            paths.push((method, path));
        }
        paths
    });

    let repo = format!("http://{addr}/test/zeroth");
    let api = format!("http://{addr}/api");
    let mut outputs = Vec::new();
    for (extra, channel) in [
        (&[][..], ""),
        (&["--channel", "rc"][..], "invalid-env"),
        (&["--channel=dev"][..], "latest"),
        (&["--channel", "latest"][..], "dev"),
        (&[][..], "rc"),
        (&[][..], "invalid"),
        (&["--channel=invalid"][..], "latest"),
    ] {
        outputs.push(
            Command::new(&exe)
                .arg("update")
                .args(extra)
                .env("ZEROTH_UPDATE_URL", &repo)
                .env("ZEROTH_UPDATE_API_BASE", &api)
                .env("ZEROTH_UPDATE_CHANNEL", channel)
                .env("TEST_INSTALL_DIR", install.path())
                .env("NO_PROXY", "127.0.0.1")
                .output()
                .expect("run update in the isolated install"),
        );
    }
    stop_tx.send(()).unwrap();
    let paths = server.join().expect("fixture stopped");
    // 不带标志时按已安装版本所处的通道推进，因此期望值由构建版本推导，
    // 而不是固定为 latest：发布周期中是 rc，周期之间则是 dev。
    let own_channel = zeroth_host::update::UpdateChannel::resolve(zeroth_model::APP_VERSION, None)
        .expect("the build's own version names a channel");
    let unflagged = match own_channel {
        zeroth_host::update::UpdateChannel::Latest => "v77.0.0",
        zeroth_host::update::UpdateChannel::Rc => "v78.0.0-rc.20261203.10",
        zeroth_host::update::UpdateChannel::Dev => "v79.0.0-dev.20261204.1",
    };
    for (out, expected) in outputs.iter().zip([
        unflagged,                // 不带标志：跟随构建自身通道
        "v78.0.0-rc.20261203.10", // --channel rc 覆盖环境变量
        "v79.0.0-dev.20261204.1", // --channel=dev 覆盖环境变量
        "v77.0.0",                // --channel latest
        "v78.0.0-rc.20261203.10", // 不带标志：ZEROTH_UPDATE_CHANNEL=rc
    ]) {
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains(&format!("selected={expected}")),
            "wanted {expected}; stdout={stdout}; stderr={}",
            String::from_utf8_lossy(&out.stderr),
        );
    }
    assert_eq!(outputs[5].status.code(), Some(1));
    assert_eq!(outputs[6].status.code(), Some(2));
    // latest 走一次 HEAD 请求 /releases/latest；rc 与 dev 读取发布列表。
    // 两次不带标志的运行都跟随构建版本，因此分界随之移动：当前检出在周期之间是 rc。
    let stable_checks = [false, false, false, true, false]
        .iter()
        .filter(|explicit_latest| {
            **explicit_latest || own_channel == zeroth_host::update::UpdateChannel::Latest
        })
        .count();
    assert_eq!(
        paths.iter().filter(|(method, _)| method == "HEAD").count(),
        // 一次 HEAD 到 /releases/latest，一次到它重定向到的标签页。
        2 * stable_checks
    );
    assert_eq!(
        paths
            .iter()
            .filter(|(_, path)| path.contains("/-/releases?page="))
            .count(),
        5 - stable_checks
    );
    assert_eq!(
        paths
            .iter()
            .filter(|(_, path)| path.ends_with("/install.sh"))
            .count(),
        5,
    );
}
