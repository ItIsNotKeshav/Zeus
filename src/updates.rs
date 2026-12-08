//! Self-update from GitHub releases, through fastframe-update.
//!
//! The crate checks for a newer release, refuses package-managed copies,
//! downloads and verifies the update against the publisher signature, and
//! hands it to a helper that installs it and rolls back if it does not start.
//! Zeus keeps its names, its key, its proxy and its interface.

pub use fastframe_update::{
    DownloadState, Installation, Kind, Prepared, Release, Source, Unsupported, Updater,
};
use fastframe_update::{MacConfig, ReqwestTransport, UpdateConfig};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How often a running copy asks GitHub for a newer release.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(2 * 60 * 60);

/// Backup publisher keys for rotating Zeus's Ed25519 update key without
/// stranding installed copies. Each is 64 hexadecimal characters, like
/// `assets/zeus-update-public-key.hex`; a release signed with any of them or
/// with [`UpdateConfig::publisher_key`] is accepted. Empty until a rotation
/// starts.
///
/// To rotate:
/// 1. Make the new key pair and keep the private key safe beside the old
///    one (`~/.zeus/`), never in the repository.
/// 2. Add the new public key here, as an `include_str!` of its own file in
///    `assets/`, and ship releases still signed with the old key, until most
///    copies run one that trusts the new key.
/// 3. Sign releases with the new key (the `ZEUS_UPDATE_SIGNING_KEY` secret),
///    move its public key to `assets/zeus-update-public-key.hex`, and keep
///    the old one here for a while so a copy signed either way still checks.
/// 4. Drop the old key from this list once nothing needs it.
///
/// Losing the private key is what this guards against too: with a backup
/// key's private half kept apart, releases can switch to it.
pub const NEXT_PUBLISHER_KEYS: &[&str] = &[];

/// Zeus's releases, signed with Zeus's own key, so a Zeus copy never takes a
/// ZapFast release or the other way round. The repository is its name as
/// GitHub has it now: download links must match it exactly, so a rename
/// leaves installed copies unable to update until they get it.
pub const CONFIG: UpdateConfig = UpdateConfig {
    // The bundle packaging/macos/bundle-zeus.sh makes.
    macos: MacConfig {
        bundle_ids: &["app.zeus.Zeus"],
        executable_names: &[],
        legacy_bundle_names: &[],
    },
    publisher_key: Some(include_str!("../assets/zeus-update-public-key.hex")),
    additional_publisher_keys: NEXT_PUBLISHER_KEYS,
    // Zeus's AppImages are listed only in packaging-checksums.txt, not the
    // signed checksums.txt (zeus-release.yml), so they keep being sent to
    // the download page as before fastframe 0.16 turned this on by default.
    appimage: false,
    ..UpdateConfig::new(
        "ItIsNotKeshav/Zeus",
        crate::brand::NAME,
        crate::brand::ID,
        env!("CARGO_PKG_VERSION"),
    )
};

/// Where a check the reader asked for stands, for Settings to say. Daily
/// checks run without it and stay quiet when they fail.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Check {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Failed(String),
}

/// The update channel older releases let the reader pick. Every copy
/// follows stable releases now; Beta stays only so a settings file that
/// chose it still loads (and is moved back to Stable).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Beta,
}

/// Asks for the newest release.
pub fn check(updater: &Updater) -> anyhow::Result<Option<Release>> {
    Ok(updater
        .check()?
        .filter(|release| release.version != CONFIG.current_version))
}

/// An updater on the proxy-aware reqwest client.
pub fn updater() -> anyhow::Result<Updater> {
    let mut builder = reqwest::blocking::Client::builder();
    if let Some(proxy) = crate::proxy::reqwest_proxy() {
        builder = builder.proxy(proxy);
    }
    Ok(Updater::new(CONFIG, ReqwestTransport::new(builder)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_config_is_valid() {
        CONFIG.validate().unwrap();
        assert_eq!(CONFIG.current_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(CONFIG.slug, "zeus");
    }

    /// The rotation slot is wired, and a key placed in it passes the same
    /// checks as the publisher key.
    #[test]
    fn a_backup_publisher_key_is_accepted() {
        assert_eq!(CONFIG.additional_publisher_keys, NEXT_PUBLISHER_KEYS);
        const ROTATING: UpdateConfig = UpdateConfig {
            additional_publisher_keys: &[include_str!("../assets/zeus-update-public-key.hex")],
            ..CONFIG
        };
        ROTATING.validate().unwrap();
        const BROKEN: UpdateConfig = UpdateConfig {
            additional_publisher_keys: &["not a key"],
            ..CONFIG
        };
        assert!(BROKEN.validate().is_err());
    }

    #[test]
    fn an_old_beta_choice_still_loads() {
        assert_eq!(Channel::default(), Channel::Stable);
        assert_eq!(
            serde_json::from_str::<Channel>("\"beta\"").unwrap(),
            Channel::Beta
        );
    }

    #[test]
    fn the_updater_starts_on_github() {
        assert!(updater().unwrap().source().is_github());
    }
}
