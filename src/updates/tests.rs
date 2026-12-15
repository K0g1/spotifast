use super::*;

struct NoNetwork;

impl fastframe_update::Transport for NoNetwork {
    fn get(&self, _: &fastframe_update::Request<'_>) -> anyhow::Result<fastframe_update::Response> {
        panic!("cache tests must never send a request")
    }
}

#[test]
fn update_operations_reuse_the_client_for_the_same_proxy() {
    let cache = Mutex::new(None);
    let proxy = crate::settings::ProxyConfig::Off;
    let first = cached_updater(&cache, &proxy, || Ok(Updater::new(CONFIG, NoNetwork))).unwrap();
    let second = cached_updater(&cache, &proxy, || panic!("client was rebuilt")).unwrap();
    // Setting a test feed affects only the returned clone, not the cache.
    let local = Source::local("http://127.0.0.1:8123/").unwrap();
    assert_eq!(first.with_source(local.clone()).source(), &local);
    assert!(second.source().is_github());
}

#[test]
fn proxy_changes_replace_the_client_and_failures_do_not_reuse_it() {
    let cache = Mutex::new(None);
    let off = crate::settings::ProxyConfig::Off;
    let system = crate::settings::ProxyConfig::System;
    cached_updater(&cache, &off, || Ok(Updater::new(CONFIG, NoNetwork))).unwrap();
    let error = cached_updater(&cache, &system, || anyhow::bail!("invalid proxy")).unwrap_err();
    assert_eq!(error.to_string(), "invalid proxy");
    assert!(cache.lock().unwrap().is_none());
    cached_updater(&cache, &system, || Ok(Updater::new(CONFIG, NoNetwork))).unwrap();
    cached_updater(&cache, &system, || panic!("replacement was not cached")).unwrap();
}

#[test]
fn reapplying_system_proxy_rebuilds_the_cached_client() {
    let cache = Mutex::new(None);
    let proxy = crate::settings::ProxyConfig::System;
    cached_updater(&cache, &proxy, || Ok(Updater::new(CONFIG, NoNetwork))).unwrap();
    forget_cached_updater(&cache);
    assert!(cache.lock().unwrap().is_none());
    let mut rebuilt = false;
    cached_updater(&cache, &proxy, || {
        rebuilt = true;
        Ok(Updater::new(CONFIG, NoNetwork))
    })
    .unwrap();
    assert!(
        rebuilt,
        "the same policy must resolve the system proxy again"
    );
    cached_updater(&cache, &proxy, || panic!("replacement was not cached")).unwrap();
}

#[test]
fn update_config_is_valid() {
    CONFIG.validate().unwrap();
    assert_eq!(CONFIG.repository, "K0g1/spotifast");
    assert_eq!(
        RELEASES,
        format!("https://github.com/{}/releases", CONFIG.repository)
    );
    assert_eq!(CONFIG.current_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(CONFIG.slug, "spotifast-motion");
    assert!(CONFIG.legacy_names.is_empty());
    assert_eq!(CONFIG.app_name, "Spotifast Motion");
    assert_eq!(CONFIG.macos.bundle_ids, &["io.github.K0g1.SpotifastMotion"]);
    assert_eq!(CONFIG.macos.executable_names, &["Spotifast"]);
    assert!(CONFIG.macos.legacy_bundle_names.is_empty());
    assert_eq!(CONFIG.mac_target, MacTarget::Arm64Only);
}

#[test]
fn updates_require_the_release_signing_key() {
    assert!(
        CONFIG.publisher_key.is_some(),
        "updates must require a publisher signature"
    );
    CONFIG.validate().unwrap();
    // The stock updater key is public, but is not this publisher's key.
    const STOCK_KEY: &str = "e44c87b1550484c687947bd927ae333ff431cc7adc6cc33533c628f82016b554";
    assert!(
        !CONFIG
            .publisher_key
            .unwrap()
            .trim()
            .eq_ignore_ascii_case(STOCK_KEY)
    );
    assert!(CONFIG.additional_publisher_keys.is_empty());
}

/// A start with nothing downloaded starts as usual.
#[test]
fn a_start_with_nothing_downloaded_installs_nothing() {
    assert!(!install_kept(true, Some(VERSION), Vec::new()));
}

/// Same-major updates are automatic only when explicitly enabled.
#[test]
fn installs_require_opt_in_and_respect_an_intentional_downgrade() {
    let major: u64 = VERSION.split('.').next().unwrap().parse().unwrap();
    let next = format!("{major}.999.0");
    assert_eq!(offer(&next, true, Some(VERSION)), Offer::Automatic);
    assert_ne!(offer(&next, false, Some(VERSION)), Offer::Automatic);
    // Went back from `next`: offered, never installed on its own, and
    // its download is not installed at the next start either.
    assert_ne!(offer(&next, true, Some(&next)), Offer::Automatic);
    assert!(!policy::installs_at_start(
        VERSION,
        &next,
        true,
        Some(&next),
        true
    ));
    assert!(policy::installs_at_start(
        VERSION,
        &next,
        true,
        Some(VERSION),
        true
    ));
}

/// GitHub-shaped responses, never a real socket. The same transport
/// wrapper that guards production requests wraps this fixture.
#[derive(Clone, Default)]
struct Feed {
    served: std::collections::BTreeMap<String, Vec<u8>>,
    redirects: std::collections::BTreeMap<String, String>,
    seen: std::sync::Arc<Mutex<Vec<String>>>,
}

impl Transport for Feed {
    fn get(&self, request: &Request<'_>) -> anyhow::Result<Response> {
        self.seen.lock().unwrap().push(request.url.to_owned());
        if let Some(to) = self.redirects.get(request.url) {
            return Ok(Response::redirect(to));
        }
        let Some(bytes) = self.served.get(request.url) else {
            anyhow::bail!("No fixture at {}", request.url);
        };
        Ok(Response::ok(std::io::Cursor::new(bytes.clone())))
    }
}

const LATEST: &str = "https://api.github.com/repos/K0g1/spotifast/releases/latest";
const LIST: &str = "https://api.github.com/repos/K0g1/spotifast/releases?per_page=100&page=1";
const TAG: &str = "https://api.github.com/repos/K0g1/spotifast/releases/tags/v0.19.0";
const DOWNLOAD: &str = "https://github.com/K0g1/spotifast/releases/download/v0.19.0";
const CDN: &str =
    "https://release-assets.githubusercontent.com/github-production-release-asset/fixture";
const TEST_CONFIG: UpdateConfig = UpdateConfig {
    current_version: "0.18.1",
    // Public half of the disposable fixture below, not a release key.
    publisher_key: Some("bed7d2ab668da3efad613998f06f7abf7875f3a6b7677a9f3ce947d77d7760a6"),
    ..CONFIG
};

impl Feed {
    fn updater(&self, config: UpdateConfig) -> Updater {
        Updater::new(config, ForkTransport(self.clone()))
    }

    fn requested(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    fn signed() -> Self {
        use ring::signature::Ed25519KeyPair;
        use serde_json::json;
        use std::fmt::Write;
        let mut feed = Self::default();
        let asset = |name: &str, size: usize| {
            json!({
                "name": name, "size": size, "browser_download_url": format!("{DOWNLOAD}/{name}")
            })
        };
        let arch = std::env::consts::ARCH;
        let packages = [
            "spotifast-motion-v0.19.0-macos-arm64.dmg".to_owned(),
            format!("spotifast-motion-v0.19.0-{arch}-unknown-linux-gnu.tar.gz"),
            format!("spotifast-motion-v0.19.0-{arch}-pc-windows-msvc.zip"),
            format!("spotifast-motion-0.19.0-{arch}.AppImage"),
        ];
        let mut assets = Vec::new();
        let mut manifest = String::new();
        for filename in &packages {
            // The release metadata and signature are valid. No executable
            // content is served; the staging test receives invalid bytes.
            writeln!(&mut manifest, "{}  {filename}", "0".repeat(64)).unwrap();
            assets.push(asset(filename, 1));
            feed.served
                .insert(format!("{DOWNLOAD}/{filename}"), vec![0]);
        }
        let key = Ed25519KeyPair::from_seed_unchecked(&[37; 32]).unwrap();
        let signature = key.sign(manifest.as_bytes());
        assets.push(asset("checksums.txt", manifest.len()));
        assets.push(asset("checksums.txt.sig", 64));
        let release = json!({
            "tag_name": "v0.19.0",
            "html_url": "https://github.com/other/spotifast/releases/tag/v0.19.0",
            "assets": assets,
        });
        let metadata = serde_json::to_vec(&release).unwrap();
        feed.served.insert(LATEST.into(), metadata.clone());
        feed.served.insert(TAG.into(), metadata);
        feed.redirects
            .insert(format!("{DOWNLOAD}/checksums.txt"), CDN.into());
        feed.served.insert(CDN.into(), manifest.into_bytes());
        feed.served.insert(
            format!("{DOWNLOAD}/checksums.txt.sig"),
            signature.as_ref().to_vec(),
        );
        feed
    }
}

#[test]
fn signed_fork_listing_is_verified_and_html_url_is_not_trusted() {
    let feed = Feed::signed();
    let updater = feed.updater(TEST_CONFIG);
    // The fork deliberately ships no Intel Mac image.
    if cfg!(all(target_os = "macos", not(target_arch = "aarch64"))) {
        assert!(check(&updater).is_err());
        return;
    }
    let (release, _) = check(&updater).unwrap().unwrap();
    assert_eq!(release.version, "0.19.0");
    assert_eq!(
        release.url,
        "https://github.com/K0g1/spotifast/releases/tag/v0.19.0"
    );
    let seen = feed.requested();
    assert!(seen.contains(&LATEST.to_owned()));
    assert!(seen.contains(&TAG.to_owned()));
    assert!(seen.contains(&CDN.to_owned()));
    assert!(
        seen.iter()
            .all(|url| { url == LATEST || url == TAG || url == CDN || url.starts_with(DOWNLOAD) })
    );
    assert!(
        updater
            .verify(&release)
            .unwrap()
            .lists("spotifast-motion-v0.19.0-macos-arm64.dmg")
    );
    for invalid in [
        "",
        "../releases",
        "?next=elsewhere",
        "https://example.invalid/",
    ] {
        assert_eq!(release_page(invalid), RELEASES);
    }
}

#[test]
fn network_errors_and_repository_redirects_do_not_change_channels() {
    for redirect in [
        None,
        Some("https://api.github.com/repos/other/spotifast/releases/latest"),
    ] {
        let mut feed = Feed::default();
        if let Some(to) = redirect {
            feed.redirects.insert(LATEST.into(), to.into());
        }
        assert!(check(&feed.updater(TEST_CONFIG)).is_err());
        assert_eq!(feed.requested(), [LATEST]);
    }
    let mut feed = Feed::signed();
    feed.redirects.insert(
        format!("{DOWNLOAD}/checksums.txt"),
        "https://github.com/other/spotifast/releases/download/v0.19.0/checksums.txt".into(),
    );
    assert!(check(&feed.updater(TEST_CONFIG)).is_err());
    assert!(feed.requested().iter().all(|url| !url.contains("/other/")));
}

#[test]
fn stable_and_prerelease_checks_are_scoped_to_the_same_fork() {
    let mut feed = Feed::default();
    let entry = serde_json::json!({
        "tag_name": "v0.19.0-beta.2", "html_url": "https://example.invalid/", "prerelease": true
    });
    feed.served
        .insert(LATEST.into(), serde_json::to_vec(&entry).unwrap());
    feed.served
        .insert(LIST.into(), serde_json::to_vec(&[entry]).unwrap());
    assert!(check(&feed.updater(TEST_CONFIG)).unwrap().is_none());
    assert_eq!(feed.requested(), [LATEST]);
    let beta = feed.updater(UpdateConfig {
        current_version: "0.19.0-beta.1",
        ..TEST_CONFIG
    });
    // The prerelease listing is not enough without the signed tag assets.
    assert!(check(&beta).is_err());
    assert!(feed.requested().contains(&LIST.to_owned()));
    assert!(
        feed.requested()
            .iter()
            .all(|url| url.starts_with("https://api.github.com/repos/K0g1/spotifast/releases"))
    );
}

#[test]
fn missing_or_changed_signatures_and_foreign_manifests_are_rejected() {
    let mut unsigned = Feed::signed();
    unsigned
        .served
        .remove(&format!("{DOWNLOAD}/checksums.txt.sig"));
    assert!(check(&unsigned.updater(TEST_CONFIG)).is_err());

    let mut altered = Feed::signed();
    altered.served.get_mut(CDN).unwrap()[0] = b'1';
    assert!(check(&altered.updater(TEST_CONFIG)).is_err());

    let mut foreign = Feed::signed();
    let mut tag: serde_json::Value = serde_json::from_slice(&foreign.served[TAG]).unwrap();
    let checksum = tag["assets"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|asset| asset["name"] == "checksums.txt")
        .unwrap();
    checksum["browser_download_url"] =
        "https://github.com/other/spotifast/releases/download/v0.19.0/checksums.txt".into();
    foreign
        .served
        .insert(TAG.into(), serde_json::to_vec(&tag).unwrap());
    assert!(check(&foreign.updater(TEST_CONFIG)).is_err());
    assert!(
        foreign
            .requested()
            .iter()
            .all(|url| url == LATEST || url == TAG)
    );

    // Even a fully intact fixture is not signed by the real publisher.
    assert!(
        check(&Feed::signed().updater(UpdateConfig {
            current_version: TEST_CONFIG.current_version,
            ..CONFIG
        }))
        .is_err()
    );
}

#[test]
fn managed_installs_are_not_sent_to_the_stock_package_managers() {
    for managed in [
        Unsupported::Homebrew,
        Unsupported::Cargo,
        Unsupported::Flatpak,
        Unsupported::Nix,
    ] {
        let notice = Notice::from(&managed);
        assert!(notice.reason.contains(CONFIG.repository));
        assert!(!notice.reason.contains("install --"));
    }
}

/// Exercise the actual fastframe cleanup paths in a private directory.
/// A child with a synthetic AppImage keeps all process-wide variables out
/// of other tests. Both macOS and Linux run the same staging sweep.
#[cfg(target_os = "linux")]
#[test]
fn a_motion_download_and_startup_leave_stock_staging_untouched() {
    use std::{env, fs, path::PathBuf, process::Command};
    const CHILD: &str = "SPOTIFAST_MOTION_STAGING_TEST";
    if let Some(dir) = env::var_os(CHILD) {
        let dir = PathBuf::from(dir);
        assert!(dir.starts_with(env::temp_dir()));
        let image = dir.join("fixture.AppImage");
        assert_eq!(fs::read(&image).unwrap(), b"non-executable test image");
        let feed = Feed::signed();
        let updater = feed.updater(TEST_CONFIG);
        let installed = updater.installation().unwrap();
        assert_eq!(installed.executable, image);
        assert_eq!(installed.kind, Kind::AppImage);

        let stage = |slug: &str, version: &str| {
            let folder = dir.join(format!(".{slug}-update-0123456789abcdef"));
            fs::create_dir(&folder).unwrap();
            let staged = serde_json::json!({
                "directory": folder, "payload": folder.join("missing"),
                "installation": installed, "version": version, "sha256": ""
            });
            fs::write(
                folder.join("staged.json"),
                serde_json::to_vec(&staged).unwrap(),
            )
            .unwrap();
            fs::write(folder.join("sentinel"), b"untouched").unwrap();
            folder
        };
        let stock = stage("spotifast", "999.0.2");
        let ours = stage("spotifast-motion", "999.0.1");
        // Disabled really means disabled: no validation or cleanup.
        assert!(!install_kept(false, None, Vec::new()));
        assert!(ours.is_dir());
        // Only a damaged download in our own namespace is discarded.
        assert!(updater.kept().is_err());
        assert!(!ours.exists());
        assert_eq!(fs::read(stock.join("sentinel")).unwrap(), b"untouched");

        let abandoned = stage("spotifast-motion", "999.0.1");
        let (release, support) = check(&updater).unwrap().unwrap();
        assert!(support.is_ok());
        // Starting a download sweeps abandoned staging. Corrupt bytes
        // abort after that sweep, before any code can be installed or run.
        let failure = updater.download(&release, |_, _| {}).unwrap_err();
        assert!(failure.to_string().contains("verified"), "{failure:#}");
        assert!(!abandoned.exists());
        assert_eq!(fs::read(stock.join("sentinel")).unwrap(), b"untouched");
        assert_eq!(fs::read(&image).unwrap(), b"non-executable test image");
        return;
    }
    let test = env::current_exe().unwrap();
    let root = env::temp_dir().join(format!(
        "spotifast-motion-stage-{:016x}",
        rand::random::<u64>()
    ));
    fs::create_dir(&root).unwrap();
    let image = root.join("fixture.AppImage");
    fs::write(&image, b"non-executable test image").unwrap();
    let output = Command::new(&test)
        .args([
            "--exact",
            "updates::tests::a_motion_download_and_startup_leave_stock_staging_untouched",
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env("APPDIR", test.parent().unwrap())
        .env("APPIMAGE", &image)
        .env_remove("FLATPAK_ID")
        .env_remove("SNAP")
        .output()
        .unwrap();
    let exercised = root
        .join(".spotifast-update-0123456789abcdef/sentinel")
        .is_file();
    fs::remove_dir_all(root).unwrap();
    assert!(output.status.success() && exercised, "{output:?}");
}
