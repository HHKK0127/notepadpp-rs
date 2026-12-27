//! Release update check (uses the system `curl` binary with bounded time).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate {
        current: String,
    },
    Available {
        current: String,
        latest: String,
        url: String,
    },
    Error {
        message: String,
    },
}

/// Strip one leading `v`/`V` from a release tag.
pub fn normalize_version(v: &str) -> &str {
    let trimmed = v.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReleaseVersion {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<String>,
}

impl ReleaseVersion {
    fn parse(value: &str) -> Result<Self, String> {
        let text = normalize_version(value);
        let (without_build, _) = text.split_once('+').unwrap_or((text, ""));
        let (core, prerelease) = match without_build.split_once('-') {
            Some((core, pre)) if !pre.is_empty() => (core, Some(pre.to_string())),
            Some(_) => return Err(format!("invalid version: {value}")),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let parse_part = |part: Option<&str>| -> Result<u64, String> {
            let part = part.ok_or_else(|| format!("invalid version: {value}"))?;
            if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
                return Err(format!("invalid version: {value}"));
            }
            part.parse::<u64>()
                .map_err(|_| format!("invalid version: {value}"))
        };
        let major = parse_part(parts.next())?;
        let minor = parse_part(parts.next())?;
        let patch = parse_part(parts.next())?;
        if parts.next().is_some() {
            return Err(format!("invalid version: {value}"));
        }
        Ok(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }
}

impl Ord for ReleaseVersion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(left), Some(right)) => cmp_prerelease(left, right),
            })
    }
}

/// SemVer prerelease comparison: numeric identifiers compare numerically,
/// numeric identifiers have lower precedence than alphanumeric ones, and a
/// shorter identifier list has lower precedence when all shared parts match.
fn cmp_prerelease(left: &str, right: &str) -> std::cmp::Ordering {
    let mut left_parts = left.split('.');
    let mut right_parts = right.split('.');
    loop {
        match (left_parts.next(), right_parts.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(a), Some(b)) => {
                let a_numeric = !a.is_empty() && a.chars().all(|c| c.is_ascii_digit());
                let b_numeric = !b.is_empty() && b.chars().all(|c| c.is_ascii_digit());
                let ord = match (a_numeric, b_numeric) {
                    (true, true) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    (false, false) => a.cmp(b),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

impl PartialOrd for ReleaseVersion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Whether `latest` is strictly newer than `current`.
pub fn is_newer_version(latest: &str, current: &str) -> Result<bool, String> {
    let latest = ReleaseVersion::parse(latest)?;
    let current = ReleaseVersion::parse(current)?;
    Ok(latest > current)
}

/// Check the latest GitHub release for `owner/repo`.
pub fn check_for_update(current: &str, repo: &str) -> UpdateState {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let output = std::process::Command::new("curl")
        .args([
            "--connect-timeout",
            "5",
            "--max-time",
            "15",
            "-fsSL",
            "-H",
            "User-Agent: notepadpp-rs",
            &url,
        ])
        .output();
    let Ok(output) = output else {
        return UpdateState::Error {
            message: "curl not available".to_string(),
        };
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return UpdateState::Error {
            message: if stderr.is_empty() {
                format!("curl exited with {}", output.status)
            } else {
                stderr
            },
        };
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return UpdateState::Error {
            message: "invalid release JSON".to_string(),
        };
    };
    let tag = json.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
    let latest = normalize_version(tag).to_string();
    if latest.is_empty() {
        return UpdateState::Error {
            message: "missing tag_name".to_string(),
        };
    }
    match is_newer_version(&latest, current) {
        Ok(true) => {
            let html = json.get("html_url").and_then(|v| v.as_str()).unwrap_or("");
            let url = if html.starts_with("https://") {
                html.to_string()
            } else {
                format!("https://github.com/{repo}/releases/tag/{tag}")
            };
            UpdateState::Available {
                current: current.to_string(),
                latest,
                url,
            }
        }
        Ok(false) => UpdateState::UpToDate {
            current: current.to_string(),
        },
        Err(message) => UpdateState::Error { message },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_prerelease_and_downgrade() {
        assert_eq!(is_newer_version("v0.1.4", "0.1.3"), Ok(true));
        assert_eq!(is_newer_version("0.1.4", "0.1.4"), Ok(false));
        assert_eq!(is_newer_version("0.1.3", "0.2.0"), Ok(false));
        assert_eq!(is_newer_version("0.1.4", "0.1.4-rc1"), Ok(true));
        assert_eq!(is_newer_version("v0.1.4-beta", "0.1.4"), Ok(false));
        assert!(is_newer_version("release-0.1.4", "0.1.4").is_err());
        assert_eq!(
            is_newer_version("1.0.0-alpha.10", "1.0.0-alpha.2"),
            Ok(true)
        );
        assert_eq!(is_newer_version("1.0.0-rc.2", "1.0.0-rc.10"), Ok(false));
        assert_eq!(is_newer_version("1.0.0-beta", "1.0.0-alpha.1"), Ok(true));
    }

    #[test]
    fn normalize_strips_only_one_prefix() {
        assert_eq!(normalize_version("vv1.0.0"), "v1.0.0");
        assert_eq!(normalize_version(" v0.1.4 "), "0.1.4");
    }
}
