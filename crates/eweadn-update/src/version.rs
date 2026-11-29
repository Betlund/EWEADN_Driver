//! Minimal semantic-version parsing for GitHub release tags (`v0.2.0`).
//!
//! The driver only needs a total order for "is this release newer than what is
//! installed", so this intentionally implements the subset of SemVer that the
//! release tags use: `major.minor.patch` plus an optional `-prerelease` suffix.
//! Build metadata (`+...`) is ignored.

use std::cmp::Ordering;
use std::fmt;

/// A parsed release version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    prerelease: Vec<PreRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreRelease {
    Numeric(u64),
    Alpha(String),
}

impl Version {
    /// Parse `0.2.0`, `v0.2.0` or `0.2.0-rc.1`.
    pub fn parse(input: &str) -> Option<Version> {
        let text = input.trim();
        let text = text
            .strip_prefix('v')
            .or_else(|| text.strip_prefix('V'))
            .unwrap_or(text);
        let text = text.split('+').next()?.trim();
        if text.is_empty() {
            return None;
        }
        let (core, prerelease) = match text.split_once('-') {
            Some((core, pre)) => {
                if pre.is_empty() {
                    return None;
                }
                (core, Some(pre))
            }
            None => (text, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = match parts.next() {
            Some(value) => value.parse().ok()?,
            None => 0,
        };
        let patch = match parts.next() {
            Some(value) => value.parse().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        let prerelease = match prerelease {
            Some(value) => {
                let mut parts = Vec::new();
                for part in value.split('.') {
                    if part.is_empty() {
                        return None;
                    }
                    if part.chars().all(|c| c.is_ascii_digit()) {
                        parts.push(PreRelease::Numeric(part.parse().ok()?));
                    } else {
                        parts.push(PreRelease::Alpha(part.to_string()));
                    }
                }
                parts
            }
            None => Vec::new(),
        };
        Some(Version {
            major,
            minor,
            patch,
            prerelease,
        })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.prerelease.is_empty()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (index, part) in self.prerelease.iter().enumerate() {
            if index == 0 {
                write!(f, "-")?;
            } else {
                write!(f, ".")?;
            }
            match part {
                PreRelease::Numeric(value) => write!(f, "{value}")?,
                PreRelease::Alpha(value) => write!(f, "{value}")?,
            }
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (
            self.major,
            self.minor,
            self.patch,
            prerelease_rank(&self.prerelease),
        )
            .cmp(&(
                other.major,
                other.minor,
                other.patch,
                prerelease_rank(&other.prerelease),
            ))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A release without a prerelease suffix sorts after any prerelease of the same
/// core version.  The wrapper keeps `Ord` on the tuple simple.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PreRank(Vec<PreRelease>, bool);

fn prerelease_rank(parts: &[PreRelease]) -> PreRank {
    PreRank(parts.to_vec(), parts.is_empty())
}

impl PartialOrd for PreRank {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PreRank {
    fn cmp(&self, other: &Self) -> Ordering {
        // Stable releases (empty prerelease) are greater than prereleases.
        match (self.1, other.1) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => compare_prerelease(&self.0, &other.0),
        }
    }
}

fn compare_prerelease(left: &[PreRelease], right: &[PreRelease]) -> Ordering {
    for (a, b) in left.iter().zip(right.iter()) {
        let ordering = match (a, b) {
            (PreRelease::Numeric(a), PreRelease::Numeric(b)) => a.cmp(b),
            (PreRelease::Numeric(_), PreRelease::Alpha(_)) => Ordering::Less,
            (PreRelease::Alpha(_), PreRelease::Numeric(_)) => Ordering::Greater,
            (PreRelease::Alpha(a), PreRelease::Alpha(b)) => a.cmp(b),
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.len().cmp(&right.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_tags() {
        assert_eq!(Version::parse("0.2.0").unwrap().to_string(), "0.2.0");
        assert_eq!(Version::parse("v0.2.0").unwrap().to_string(), "0.2.0");
        assert_eq!(
            Version::parse("V1.2.3-rc.1").unwrap().to_string(),
            "1.2.3-rc.1"
        );
        assert_eq!(Version::parse("2.0").unwrap().to_string(), "2.0.0");
        assert_eq!(Version::parse("v3").unwrap().to_string(), "3.0.0");
        assert_eq!(
            Version::parse("0.2.0+build.7").unwrap().to_string(),
            "0.2.0"
        );
    }

    #[test]
    fn rejects_invalid_versions() {
        for input in ["", "v", "1.2.3.4", "1.x.3", "v1.2.3-"] {
            assert!(Version::parse(input).is_none(), "{input} should be invalid");
        }
    }

    #[test]
    fn orders_versions() {
        let older = Version::parse("0.1.9").unwrap();
        let newer = Version::parse("0.2.0").unwrap();
        let rc = Version::parse("0.2.0-rc.1").unwrap();
        let rc2 = Version::parse("0.2.0-rc.2").unwrap();
        let stable = Version::parse("0.2.0").unwrap();
        assert!(older < newer);
        assert!(rc < rc2);
        assert!(rc2 < stable);
        assert!(Version::parse("0.2.0-alpha").unwrap() < Version::parse("0.2.0-beta").unwrap());
        assert_eq!(
            Version::parse("v1.0.0").unwrap(),
            Version::parse("1.0.0").unwrap()
        );
    }
}
