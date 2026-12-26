//! Minimal release update state and check (uses system curl).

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

/// Compare a release tag such as `v0.1.4` with the current version.
pub fn normalize_version(v: &str) -> &str {
    v.trim().trim_start_matches(['v', 'V'])
}

/// Check the latest GitHub release for `owner/repo`.
pub fn check_for_update(current: &str, repo: &str) -> UpdateState {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let output = std::process::Command::new("curl")
        .args(["-fsSL", "-H", "User-Agent: notepadpp-rs", &url])
        .output();
    let Ok(output) = output else {
        return UpdateState::Error {
            message: "curl not available".to_string(),
        };
    };
    if !output.status.success() {
        return UpdateState::Error {
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        };
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return UpdateState::Error {
            message: "invalid release JSON".to_string(),
        };
    };
    let tag = json.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
    let html = json.get("html_url").and_then(|v| v.as_str()).unwrap_or("");
    let latest = normalize_version(tag).to_string();
    if latest.is_empty() {
        return UpdateState::Error {
            message: "missing tag_name".to_string(),
        };
    }
    if latest == normalize_version(current) {
        UpdateState::UpToDate {
            current: current.to_string(),
        }
    } else {
        UpdateState::Available {
            current: current.to_string(),
            latest,
            url: html.to_string(),
        }
    }
}
