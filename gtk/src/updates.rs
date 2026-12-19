//! Release check against the fork's GitHub releases (explicit user action only).

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
	UpToDate {
		current: String,
		latest: String,
	},
	Available {
		current: String,
		latest: String,
		url: String,
		notes: String,
	},
}

fn version_parts(version: &str) -> Vec<u64> {
	version
		.trim()
		.trim_start_matches('v')
		.split('.')
		.map(|part| {
			part.trim_matches(|c: char| !c.is_ascii_digit())
				.parse::<u64>()
				.unwrap_or(0)
		})
		.collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
	let mut left = version_parts(latest);
	let mut right = version_parts(current);
	let len = left.len().max(right.len());
	left.resize(len, 0);
	right.resize(len, 0);
	left > right
}

pub fn parse_release(current: &str, json: &str) -> Result<UpdateStatus, String> {
	let value: Value = serde_json::from_str(json).map_err(|error| format!("Invalid release response: {error}"))?;
	let tag = value
		.get("tag_name")
		.and_then(|v| v.as_str())
		.ok_or_else(|| "Release response has no tag_name.".to_string())?;
	let latest = tag.trim().trim_start_matches('v').to_string();
	let url = value.get("html_url").and_then(|v| v.as_str()).unwrap_or("").to_string();
	let notes = value.get("body").and_then(|v| v.as_str()).unwrap_or("").to_string();
	if is_newer(&latest, current) {
		Ok(UpdateStatus::Available {
			current: current.to_string(),
			latest,
			url,
			notes,
		})
	} else {
		Ok(UpdateStatus::UpToDate {
			current: current.to_string(),
			latest,
		})
	}
}

pub fn check_for_update(current: &str) -> Result<UpdateStatus, String> {
	let output = std::process::Command::new("curl")
		.args([
			"-fsSL",
			"--max-time",
			"10",
			"-H",
			"User-Agent: iris-gtk",
			"https://api.github.com/repos/bevry-vibes/iris/releases/latest",
		])
		.output()
		.map_err(|error| format!("Cannot run curl: {error}"))?;
	if !output.status.success() {
		let error = String::from_utf8_lossy(&output.stderr);
		return Err(format!("Update check failed: {}", error.trim()));
	}
	let body = String::from_utf8_lossy(&output.stdout);
	parse_release(current, &body)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn compares_versions() {
		assert!(is_newer("0.2.0", "0.1.0"));
		assert!(is_newer("v0.10.0", "0.9.9"));
		assert!(!is_newer("0.1.0", "0.1.0"));
		assert!(!is_newer("0.0.9", "0.1.0"));
	}

	#[test]
	fn parses_release_responses() {
		let json = r#"{"tag_name":"v0.2.0","html_url":"https://example.test/release","body":"Notes"}"#;
		assert_eq!(
			parse_release("0.1.0", json).unwrap(),
			UpdateStatus::Available {
				current: "0.1.0".into(),
				latest: "0.2.0".into(),
				url: "https://example.test/release".into(),
				notes: "Notes".into(),
			}
		);
		let same = r#"{"tag_name":"v0.1.0","html_url":"https://example.test/release","body":""}"#;
		assert_eq!(
			parse_release("0.1.0", same).unwrap(),
			UpdateStatus::UpToDate {
				current: "0.1.0".into(),
				latest: "0.1.0".into()
			}
		);
	}
}
