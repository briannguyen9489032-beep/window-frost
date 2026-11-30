//! Pure-Rust semantic version parsing and GitHub Release redirect evaluation.

/// Currently compiled Window Frost package version (`CARGO_PKG_VERSION`).
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Semantic version triple `(major, minor, patch)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl SemVer {
    /// Parses a version string such as `"0.8.0"`, `"v0.8.1"`, or `"v0.9.0-rc.1"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let core = without_v.split(['-', '+']).next()?.trim();
        let mut parts = core.split('.');
        let major_s = parts.next()?;
        let minor_s = parts.next()?;
        let patch_s = parts.next()?;
        if parts.next().is_some() || major_s.is_empty() || minor_s.is_empty() || patch_s.is_empty()
        {
            return None;
        }
        if !major_s.bytes().all(|b| b.is_ascii_digit())
            || !minor_s.bytes().all(|b| b.is_ascii_digit())
            || !patch_s.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        Some(Self {
            major: major_s.parse::<u32>().ok()?,
            minor: minor_s.parse::<u32>().ok()?,
            patch: patch_s.parse::<u32>().ok()?,
        })
    }

    /// Formats this version as a canonical `vX.Y.Z` tag string.
    pub fn display_tag(self) -> String {
        format!("v{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Comparison result between the installed version and an upstream release tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    UpdateAvailable { latest: SemVer, tag: String },
    UpToDate { current: SemVer },
    InvalidTag,
}

/// Splits an HTTPS URL into `(host, path)` after validating there is no whitespace,
/// control character, userinfo (`@`), or non-default port (`:`).
pub fn parse_https_host_and_path(url: &str) -> Option<(&str, &str)> {
    const PREFIX: &str = "https://";
    if !url.starts_with(PREFIX) || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let rest = &url[PREFIX.len()..];
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host.is_empty() || host.contains('@') || host.contains(':') {
        return None;
    }
    Some((host, path))
}

/// Extracts the release tag segment from a GitHub `/releases/tag/<tag>` redirect location.
pub fn extract_release_tag_from_location(location: &str) -> Option<&str> {
    const MARKER: &str = "/releases/tag/";
    let idx = location.find(MARKER)?;
    let after = &location[idx + MARKER.len()..];
    let end = after.find(['?', '#', '/']).unwrap_or(after.len());
    let tag = after[..end].trim();
    if tag.is_empty() || tag.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    Some(tag)
}

/// Evaluates whether `latest_tag` is newer than `current_version`.
pub fn evaluate_release_tag(current_version: &str, latest_tag: &str) -> UpdateStatus {
    let Some(current) = SemVer::parse(current_version) else {
        return UpdateStatus::InvalidTag;
    };
    let trimmed_tag = latest_tag.trim();
    let Some(latest) = SemVer::parse(trimmed_tag) else {
        return UpdateStatus::InvalidTag;
    };
    if latest > current {
        UpdateStatus::UpdateAvailable {
            latest,
            tag: trimmed_tag.to_string(),
        }
    } else {
        UpdateStatus::UpToDate { current }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        APP_VERSION, SemVer, UpdateStatus, evaluate_release_tag, extract_release_tag_from_location,
        parse_https_host_and_path,
    };

    #[test]
    fn semver_parse_and_ordering_handle_tags_prereleases_and_invalid_strings() {
        assert!(SemVer::parse(APP_VERSION).is_some());
        assert_eq!(
            SemVer::parse("v0.8.0"),
            Some(SemVer {
                major: 0,
                minor: 8,
                patch: 0
            })
        );
        assert_eq!(
            SemVer::parse("V1.2.3-beta.1+build5"),
            Some(SemVer {
                major: 1,
                minor: 2,
                patch: 3
            })
        );
        assert_eq!(
            SemVer {
                major: 0,
                minor: 8,
                patch: 1
            }
            .display_tag(),
            "v0.8.1"
        );
        assert!(SemVer::parse("v0.8.1").unwrap() > SemVer::parse("0.8.0").unwrap());
        assert!(SemVer::parse("1.0.0").unwrap() > SemVer::parse("v0.99.99").unwrap());

        for bad in ["", "v", "0.8", "0.8.0.1", "v0..1", "v0.8.a", "v+1.0.0"] {
            assert_eq!(SemVer::parse(bad), None, "expected '{bad}' to be rejected");
        }
    }

    #[test]
    fn parse_https_host_and_path_validates_strictly() {
        assert_eq!(
            parse_https_host_and_path(crate::config::RELEASES_LATEST_URL),
            Some((
                "github.com",
                "/briannguyen9489032-beep/window-frost/releases/latest"
            ))
        );
        assert_eq!(
            parse_https_host_and_path("https://github.com"),
            Some(("github.com", "/"))
        );
        for bad in [
            "http://github.com/releases",
            "https://user@github.com/releases",
            "https://github.com:8443/releases",
            "https://github.com/bad path",
            "https:///path",
        ] {
            assert_eq!(parse_https_host_and_path(bad), None);
        }
    }

    #[test]
    fn extract_release_tag_from_location_handles_full_relative_and_missing_tag() {
        assert_eq!(
            extract_release_tag_from_location(
                "https://github.com/briannguyen9489032-beep/window-frost/releases/tag/v0.8.0"
            ),
            Some("v0.8.0")
        );
        assert_eq!(
            extract_release_tag_from_location("/owner/repo/releases/tag/v1.0.0?foo=bar#top"),
            Some("v1.0.0")
        );
        assert_eq!(
            extract_release_tag_from_location("https://github.com/owner/repo/releases"),
            None
        );
        assert_eq!(
            extract_release_tag_from_location("https://github.com/owner/repo/releases/tag/"),
            None
        );
    }

    #[test]
    fn evaluate_release_tag_compares_versions_accurately() {
        assert_eq!(
            evaluate_release_tag("0.8.0", "v0.8.1"),
            UpdateStatus::UpdateAvailable {
                latest: SemVer {
                    major: 0,
                    minor: 8,
                    patch: 1
                },
                tag: "v0.8.1".to_string(),
            }
        );
        assert_eq!(
            evaluate_release_tag("0.8.0", "v0.9.0"),
            UpdateStatus::UpdateAvailable {
                latest: SemVer {
                    major: 0,
                    minor: 9,
                    patch: 0
                },
                tag: "v0.9.0".to_string(),
            }
        );
        assert_eq!(
            evaluate_release_tag("0.8.0", "v0.8.0"),
            UpdateStatus::UpToDate {
                current: SemVer {
                    major: 0,
                    minor: 8,
                    patch: 0
                }
            }
        );
        assert_eq!(
            evaluate_release_tag("0.8.0", "v0.4.0"),
            UpdateStatus::UpToDate {
                current: SemVer {
                    major: 0,
                    minor: 8,
                    patch: 0
                }
            }
        );
        assert_eq!(
            evaluate_release_tag("0.8.0", "nightly"),
            UpdateStatus::InvalidTag
        );
    }
}
