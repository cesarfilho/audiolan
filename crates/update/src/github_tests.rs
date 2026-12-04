use super::{select_offer, Platform};

use serde_json::{json, Value};

const LINUX_ASSET: &str = "audiolan-linux-x86_64";
const WINDOWS_ASSET: &str = "audiolan-windows-x86_64.exe";
const HELLO_SHA256: &str =
    "sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

fn asset(tag: &str, name: &str) -> Value {
    json!({
        "name": name,
        "state": "uploaded",
        "size": 5,
        "digest": HELLO_SHA256,
        "browser_download_url": format!("https://github.com/cesarfilho/audiolan/releases/download/{tag}/{name}"),
    })
}

fn release(tag: &str, assets: &[Value]) -> Value {
    json!({"tag_name": tag, "draft": false, "prerelease": false, "assets": assets})
}

#[test]
fn offers_only_a_strictly_newer_release_for_the_current_platform() {
    let fixture = release("v0.10.0", &[asset("v0.10.0", LINUX_ASSET)]).to_string();
    let offer = select_offer(fixture.as_bytes(), "0.9.0", Platform::LinuxX64)
        .unwrap()
        .expect("a release estável tem um executável para Linux");
    assert_eq!(offer.version().to_string(), "0.10.0");
    for current in ["0.10.0", "0.10.0+custom", "0.11.0"] {
        assert!(
            select_offer(fixture.as_bytes(), current, Platform::LinuxX64)
                .unwrap()
                .is_none()
        );
    }
    assert!(
        select_offer(fixture.as_bytes(), "0.9.0", Platform::WindowsX64)
            .unwrap()
            .is_none()
    );

    let fixture = release(
        "v0.10.0",
        &[
            asset("v0.10.0", LINUX_ASSET),
            asset("v0.10.0", WINDOWS_ASSET),
        ],
    )
    .to_string();
    assert!(
        select_offer(fixture.as_bytes(), "0.9.0", Platform::WindowsX64)
            .unwrap()
            .is_some()
    );
}

#[test]
fn ignores_drafts_and_prereleases() {
    for flag in ["draft", "prerelease"] {
        let mut fixture = release("v0.10.0", &[asset("v0.10.0", LINUX_ASSET)]);
        fixture[flag] = json!(true);
        assert!(
            select_offer(fixture.to_string().as_bytes(), "0.9.0", Platform::LinuxX64)
                .unwrap()
                .is_none()
        );
    }
    let tag = "v0.10.0-beta.2";
    let fixture = release(tag, &[asset(tag, LINUX_ASSET)]).to_string();
    assert!(
        select_offer(fixture.as_bytes(), "0.9.0", Platform::LinuxX64)
            .unwrap()
            .is_none()
    );
}

#[test]
fn rejects_invalid_size_digest_or_repository_for_the_matching_asset() {
    for (field, value) in [
        ("size", json!(0)),
        ("size", json!(134_217_729)),
        ("digest", Value::Null),
        ("digest", json!("sha256:zzzz")),
        ("browser_download_url", json!("http://github.com/cesarfilho/audiolan/releases/download/v0.10.0/audiolan-linux-x86_64")),
        ("browser_download_url", json!("https://github.com/another/audiolan/releases/download/v0.10.0/audiolan-linux-x86_64")),
        ("browser_download_url", json!("https://github.com/cesarfilho/audiolan/releases/download/v0.9.0/audiolan-linux-x86_64")),
    ] {
        let mut candidate = asset("v0.10.0", LINUX_ASSET);
        candidate[field] = value;
        let fixture = release("v0.10.0", &[candidate]).to_string();
        assert!(select_offer(fixture.as_bytes(), "0.9.0", Platform::LinuxX64).is_err(), "{field}");
    }
}

#[test]
fn detects_changed_or_incomplete_downloads() {
    let fixture = release("v0.10.0", &[asset("v0.10.0", LINUX_ASSET)]).to_string();
    let offer = select_offer(fixture.as_bytes(), "0.9.0", Platform::LinuxX64)
        .unwrap()
        .unwrap();
    assert!(offer.artifact.verify(b"hello").is_ok());
    assert!(offer.artifact.verify(b"world").is_err());
    assert!(offer.artifact.verify(b"hell").is_err());
}
