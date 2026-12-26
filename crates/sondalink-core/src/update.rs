//! Asks GitHub for a newer release of SondaLink.
//!
//! One anonymous request to the public API. Nothing about the user, their
//! servers or their files is sent.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

const LATEST: &str = "https://api.github.com/repos/Pascold/SondaLink/releases/latest";
const LIMIT: Duration = Duration::from_secs(10);
/// Larger than any answer.
const LARGEST_ANSWER: u64 = 1 << 20;

/// How often to ask while SondaLink stays open.
pub const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// `major.minor.patch`. Only numbers of an answer are used, never its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Version(u32, u32, u32);

impl Version {
    /// Reads `v1.2.3` or `1.2.3`. Anything else, `1.2.3-beta` included, is
    /// no version to offer.
    fn read(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut number = || parts.next()?.parse().ok();
        let version = Self(number()?, number()?, number()?);
        parts.next().is_none().then_some(version)
    }
}

/// A release newer than this program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Release {
    /// Such as `1.2.3`.
    pub version: String,
}

/// The release in an answer of GitHub, if it is newer than `current`.
fn newer(answer: &str, current: &str) -> Option<Release> {
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
    }
    let answer: Answer = serde_json::from_str(answer).ok()?;
    let latest = Version::read(&answer.tag_name)?;
    let is_newer = !answer.draft && !answer.prerelease && latest > Version::read(current)?;
    is_newer.then(|| Release {
        version: format!("{}.{}.{}", latest.0, latest.1, latest.2),
    })
}

fn ask() -> Result<String, ureq::Error> {
    // The provider is named, as the one ureq would choose is not ring.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(provider)
        .build();
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(LIMIT))
        .tls_config(tls)
        .build();
    ureq::Agent::new_with_config(config)
        .get(LATEST)
        .header(
            "User-Agent",
            concat!("SondaLink/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/vnd.github+json")
        .call()?
        .body_mut()
        .with_config()
        .limit(LARGEST_ANSWER)
        .read_to_string()
}

/// The latest release, if it is newer than this program. Blocks. Without an
/// answer there is just nothing to offer.
pub fn check() -> Option<Release> {
    match ask() {
        Ok(answer) => newer(&answer, crate::VERSION),
        Err(error) => {
            tracing::info!("no answer about new versions: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[]}}"#)
    }

    #[test]
    fn only_newer_versions_are_offered() {
        let offered = |tag: &str| newer(&answer(tag), "0.9.1").map(|r| r.version);
        assert_eq!(offered("v0.10.0").as_deref(), Some("0.10.0"));
        assert_eq!(offered("1.0.0").as_deref(), Some("1.0.0"));
        for tag in ["v0.9.1", "v0.9.0", "v0.8.12"] {
            assert_eq!(offered(tag), None, "{tag}");
        }
    }

    #[test]
    fn strange_answers_offer_nothing() {
        for tag in [
            "",
            "v1",
            "v1.2",
            "v1.2.3.4",
            "v2.0.0-beta.1",
            "latest",
            "v9.9.9 <b>",
        ] {
            assert_eq!(newer(&answer(tag), "0.1.0"), None, "{tag}");
        }
        let early = answer("v9.0.0").replace("\"prerelease\":false", "\"prerelease\":true");
        assert_eq!(newer(&early, "0.1.0"), None);
        let draft = answer("v9.0.0").replace("\"draft\":false", "\"draft\":true");
        assert_eq!(newer(&draft, "0.1.0"), None);
        for text in ["", "{}", "[]", "not json"] {
            assert_eq!(newer(text, "0.1.0"), None, "{text}");
        }
    }

    #[test]
    fn this_program_has_a_version() {
        assert!(Version::read(crate::VERSION).is_some());
    }

    /// `cargo test -p sondalink-core -- --ignored github_answers`
    #[test]
    #[ignore = "asks GitHub"]
    fn github_answers() {
        match ask() {
            Ok(answer) => assert!(newer(&answer, "0.0.0").is_some(), "{answer}"),
            // As long as there is no release.
            Err(error) => assert!(matches!(error, ureq::Error::StatusCode(404)), "{error}"),
        }
    }
}
