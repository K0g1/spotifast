//! Updates for Spotifast Motion. Checking, downloading and installing in
//! the background are all opt-in. A manual check uses the same fork,
//! publisher, version policy and platform checks as an automatic one.
//!
//! Keep the updater slug distinct from the upstream app: fastframe scans
//! and cleans up staging directories *beside* the installed application,
//! including in a shared /Applications folder.

pub use fastframe_update::policy::{self, Offer};
pub use fastframe_update::{
    CHECK_INTERVAL, DownloadState, Installation, Kind, Prepared, Release, Source, Unsupported,
    Updater,
};
use fastframe_update::{
    MacConfig, MacTarget, Prereleases, Request, ReqwestTransport, Response, Transport, UpdateConfig,
};
use std::sync::Mutex;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES: &str = "https://github.com/K0g1/spotifast/releases";

type UpdaterCache = Mutex<Option<(crate::settings::ProxyConfig, Updater)>>;
static UPDATER: UpdaterCache = Mutex::new(None);

pub const CONFIG: UpdateConfig = UpdateConfig {
    macos: MacConfig {
        bundle_ids: &["io.github.K0g1.SpotifastMotion"],
        executable_names: &["Spotifast"],
        legacy_bundle_names: &[],
    },
    mac_target: MacTarget::Arm64Only,
    // Stable clients stay on stable releases. A test build can follow the
    // fork's prereleases until it moves onto the stable channel.
    prereleases: Prereleases::WhenRunningPrerelease,
    // Authenticate the exact checksums.txt bytes before downloading a
    // package. Never trust the upstream key or an unsigned manifest.
    publisher_key: Some(include_str!("../assets/update-public-key.hex")),
    ..UpdateConfig::new(
        "K0g1/spotifast",
        "Spotifast Motion",
        "spotifast-motion",
        VERSION,
    )
};

/// Only the tag is data. Never open a server-provided html_url, including
/// for a copy whose installation type cannot update itself.
pub fn release_page(version: &str) -> String {
    if version.is_empty()
        || version.len() > 64
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return RELEASES.into();
    }
    format!("{RELEASES}/tag/v{version}")
}

/// Fastframe checks asset ownership before requesting one, but its
/// redirect policy is host-wide. A repository transfer or a redirect to
/// a different GitHub project must fail closed, not follow that project.
/// Only an asset download can take GitHub's detour to its release CDN.
struct ForkTransport<T>(T);

impl<T: Transport> Transport for ForkTransport<T> {
    fn get(&self, request: &Request<'_>) -> anyhow::Result<Response> {
        let url = reqwest::Url::parse(request.url)?;
        // Only --demo-update-feed can select a loopback source. Fastframe
        // confines all requests and redirects to its original local origin.
        #[cfg(feature = "demo")]
        if url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]")) {
            return self.0.get(request);
        }

        let binary = request.accept == "application/octet-stream";
        let allowed = match url.host_str() {
            Some("api.github.com") if !binary => {
                let base = format!("/repos/{}/releases", CONFIG.repository);
                url.path() == base
                    || url.path() == format!("{base}/latest")
                    || url.path().starts_with(&format!("{base}/tags/v"))
            }
            Some("github.com") if binary => url
                .path()
                .starts_with(&format!("/{}/releases/download/v", CONFIG.repository)),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com") => {
                binary
            }
            _ => false,
        };
        anyhow::ensure!(
            allowed
                && url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none(),
            "This address is not part of the Spotifast Motion release channel"
        );
        let response = self.0.get(request)?;
        anyhow::ensure!(
            binary || !(300..400).contains(&response.status),
            "The Spotifast Motion release feed moved. Check the fork before updating."
        );
        Ok(response)
    }
}

/// An updater on Spotifast's HTTP client, through the configured proxy.
pub fn updater(proxy: &crate::settings::ProxyConfig) -> anyhow::Result<Updater> {
    cached_updater(&UPDATER, proxy, || {
        let builder = crate::http::blocking_builder(proxy).map_err(anyhow::Error::msg)?;
        Ok(Updater::new(
            CONFIG,
            ForkTransport(ReqwestTransport::new(builder)?),
        ))
    })
}

/// Rebuilds the updater on its next use after proxy settings are reapplied.
pub fn forget_updater() {
    forget_cached_updater(&UPDATER);
}

fn forget_cached_updater(cache: &UpdaterCache) {
    *cache.lock().unwrap_or_else(|lock| lock.into_inner()) = None;
}

// Check, download, and handoff share the HTTP runtime, certificate store,
// and connection pool. A changed proxy policy discards the previous client;
// a failed replacement must never fall back to that client's route.
fn cached_updater(
    cache: &UpdaterCache,
    proxy: &crate::settings::ProxyConfig,
    create: impl FnOnce() -> anyhow::Result<Updater>,
) -> anyhow::Result<Updater> {
    let mut cached = cache.lock().unwrap_or_else(|lock| lock.into_inner());
    if let Some((policy, updater)) = cached.as_ref()
        && policy == proxy
    {
        return Ok(updater.clone());
    }
    *cached = None;
    let updater = create()?;
    *cached = Some((proxy.clone(), updater.clone()));
    Ok(updater)
}

/// How `release` reaches a copy that can install it: on its own
/// ([`Offer::Automatic`]) or when the person asks. `newest_run` is the
/// newest version that ran here ([`Settings::newest_run`](crate::settings::Settings::newest_run)).
pub fn offer(release: &str, automatic: bool, newest_run: Option<&str>) -> Offer {
    policy::offer(VERSION, release, automatic, Ok(()), newest_run)
}

/// At a start, before anything opens: hands the update an earlier run
/// downloaded to the helper when it installs on its own. `true` when the
/// helper took it and this process must quit now; it relaunches Spotifast
/// with `arguments` once the new version is in place.
pub fn install_kept(automatic: bool, newest_run: Option<&str>, arguments: Vec<String>) -> bool {
    // Even a lookup of a kept download can discard a damaged staging
    // folder. Opted-out launches should do no updater I/O at all.
    if !automatic {
        return false;
    }
    let updater = Updater::new(CONFIG, NoNetwork);
    let prepared = match updater.kept() {
        Ok(Some(prepared)) => prepared,
        Ok(None) => return false,
        Err(error) => {
            log::warn!("the update downloaded earlier failed its checks: {error:#}");
            return false;
        }
    };
    let version = prepared.version().to_owned();
    if !policy::installs_at_start(VERSION, &version, automatic, newest_run, true) {
        log::info!("keeping the downloaded update {version} for when it is asked for");
        return false;
    }
    log::info!("installing the update {version} downloaded earlier");
    match updater.handoff(prepared, arguments) {
        Ok(()) => true,
        Err(error) => {
            log::warn!("could not install the update {version} at start: {error:#}");
            false
        }
    }
}

/// A transport for work that never reaches the network: a kept download
/// and its handoff are checked against what was stored beside the app.
struct NoNetwork;

impl fastframe_update::Transport for NoNetwork {
    fn get(&self, _: &fastframe_update::Request<'_>) -> anyhow::Result<fastframe_update::Response> {
        anyhow::bail!("installing at start reads nothing from the network")
    }
}

/// A verified release can be offered only for this installation. The
/// upstream package managers distribute a different app, so do not ever
/// offer their commands as an alternative to this fork's release page.
pub type Support = Result<Installation, Notice>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub reason: String,
}

impl From<&Unsupported> for Notice {
    fn from(reason: &Unsupported) -> Self {
        let reason = match reason {
            Unsupported::MoveToApplications | Unsupported::ForeignBundle
            | Unsupported::Unavailable(_) | Unsupported::MissingAsset => reason.to_string(),
            _ => "This copy cannot update itself. Download Spotifast Motion from K0g1/spotifast on GitHub.".into(),
        };
        Self { reason }
    }
}

/// Check the publisher signature and the platform-specific asset before
/// showing even a notification. Never trust a release listing on its own.
pub fn check(updater: &Updater) -> anyhow::Result<Option<(Release, Support)>> {
    anyhow::ensure!(
        updater.config().repository == CONFIG.repository
            && updater.config().publisher_key.is_some(),
        "Invalid Spotifast Motion update configuration"
    );
    let Some(mut release) = updater.check()? else {
        return Ok(None);
    };
    release.url = release_page(&release.version);
    let verified = updater.verify(&release).map_err(|error| {
        anyhow::anyhow!("Couldn't verify version {}: {error:#}", release.version)
    })?;
    let support = updater
        .installable(&verified)
        .map_err(|reason| Notice::from(&reason));
    Ok(Some((release, support)))
}

#[cfg(test)]
mod tests;
