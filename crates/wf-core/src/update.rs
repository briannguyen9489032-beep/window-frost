//! Pure-Rust semantic version parsing and GitHub Release redirect evaluation.

/// Currently compiled Window Frost package version (`CARGO_PKG_VERSION`).
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Base GitHub Release asset download URL prefix.
pub const RELEASES_DOWNLOAD_BASE: &str =
    "https://github.com/briannguyen9489032-beep/window-frost/releases/download/";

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

/// Validates that `tag` parses as semver and contains only URL-safe release tag characters.
pub fn is_safe_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && SemVer::parse(tag).is_some()
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}

/// Constructs `(exe_url, sha256_url)` for a validated GitHub Release `tag`.
pub fn release_asset_urls(tag: &str) -> Option<(String, String)> {
    let trimmed = tag.trim();
    if !is_safe_release_tag(trimmed) {
        return None;
    }
    let base = format!("{RELEASES_DOWNLOAD_BASE}{trimmed}/");
    Some((
        format!("{base}window-frost.exe"),
        format!("{base}window-frost.exe.sha256"),
    ))
}

/// Parses a `.sha256` file (`"<64 hex>  window-frost.exe"`) into lowercase 64-char hex.
pub fn parse_sha256_checksum(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(token.to_ascii_lowercase())
}

/// Computes the lowercase hex SHA-256 digest (FIPS 180-4) of `data` in pure safe Rust.
pub fn sha256_hex(data: &[u8]) -> String {
    #[rustfmt::skip]
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for block in padded.as_chunks::<64>().0 {
        for (idx, word) in w[..16].iter_mut().enumerate() {
            let off = idx * 4;
            *word =
                u32::from_be_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut hex = String::with_capacity(64);
    for word in state {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{word:08x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::{
        APP_VERSION, SemVer, UpdateStatus, evaluate_release_tag, extract_release_tag_from_location,
        parse_https_host_and_path, parse_sha256_checksum, release_asset_urls, sha256_hex,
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

    #[test]
    fn sha256_hex_matches_fips_180_4_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn parse_sha256_checksum_and_release_asset_urls_validate_inputs() {
        let digest = "E2C06B4A85BF8EA18A6B16112F3876A22A8C829DE979ABE6F01C01ADA74A58C2";
        assert_eq!(
            parse_sha256_checksum(&format!("{digest}  window-frost.exe\n")),
            Some(digest.to_ascii_lowercase())
        );
        assert_eq!(parse_sha256_checksum("too-short  window-frost.exe"), None);
        assert_eq!(
            parse_sha256_checksum(&format!("{}z  window-frost.exe", "0".repeat(63))),
            None
        );

        assert_eq!(
            release_asset_urls("v0.8.0"),
            Some((
                "https://github.com/briannguyen9489032-beep/window-frost/releases/download/v0.8.0/window-frost.exe".to_string(),
                "https://github.com/briannguyen9489032-beep/window-frost/releases/download/v0.8.0/window-frost.exe.sha256".to_string(),
            ))
        );
        for bad in ["", "../evil", "v0.8.0/extra", "v0.8.0 bad"] {
            assert_eq!(release_asset_urls(bad), None);
        }
    }
}
