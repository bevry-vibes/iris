//! Release checks, downloads, checksum verification, and installation against the fork's GitHub
//! releases (explicit user action only).

use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Ed25519 public key for release signatures. The private key lives only in the repository secret
/// `IRIS_RELEASE_SIGNING_KEY`; see `gtk/assets/iris-release-public.pem`.
pub const RELEASE_PUBLIC_KEY: [u8; 32] = [
	0x5b, 0x37, 0x56, 0xb0, 0x91, 0xd3, 0x57, 0x3e, 0x3f, 0x6c, 0x37, 0x80, 0xa0, 0x66, 0xd5, 0x80, 0xcd, 0x94, 0xc1,
	0x34, 0x79, 0xf1, 0x0e, 0x74, 0x3c, 0x5d, 0xa2, 0x40, 0xa1, 0x06, 0x68, 0x06,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateAsset {
	pub name: String,
	pub url: String,
	pub checksum_url: Option<String>,
	pub signature_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
	UpToDate {
		current: String,
		latest: String,
		asset: Option<UpdateAsset>,
	},
	Available {
		current: String,
		latest: String,
		url: String,
		notes: String,
		asset: Option<UpdateAsset>,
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

fn target_asset_name(arch: &str) -> Option<String> {
	match arch {
		"x86_64" | "aarch64" => Some(format!("iris-linux-{arch}.tar.gz")),
		_ => None,
	}
}

fn host_arch() -> &'static str {
	std::env::consts::ARCH
}

fn parse_asset(value: &Value, arch: &str) -> Option<UpdateAsset> {
	let expected = target_asset_name(arch)?;
	let assets = value.get("assets")?.as_array()?;
	let find = |name: &str| {
		assets.iter().find(|asset| {
			asset.get("name").and_then(Value::as_str) == Some(name)
				&& asset.get("browser_download_url").and_then(Value::as_str).is_some()
		})
	};
	let asset = find(&expected)?;
	let url = asset.get("browser_download_url").and_then(Value::as_str)?.to_string();
	let checksum_name = format!("{expected}.sha256");
	let checksum_url = find(&checksum_name)
		.and_then(|entry| entry.get("browser_download_url"))
		.and_then(Value::as_str)
		.map(str::to_string);
	let signature_name = format!("{expected}.sig");
	let signature_url = find(&signature_name)
		.and_then(|entry| entry.get("browser_download_url"))
		.and_then(Value::as_str)
		.map(str::to_string);
	Some(UpdateAsset {
		name: expected,
		url,
		checksum_url,
		signature_url,
	})
}

pub fn parse_release_for_arch(current: &str, arch: &str, json: &str) -> Result<UpdateStatus, String> {
	let value: Value = serde_json::from_str(json).map_err(|error| format!("Invalid release response: {error}"))?;
	let tag = value
		.get("tag_name")
		.and_then(|v| v.as_str())
		.ok_or_else(|| "Release response has no tag_name.".to_string())?;
	let latest = tag.trim().trim_start_matches('v').to_string();
	let url = value.get("html_url").and_then(|v| v.as_str()).unwrap_or("").to_string();
	let notes = value.get("body").and_then(|v| v.as_str()).unwrap_or("").to_string();
	let asset = parse_asset(&value, arch);
	if is_newer(&latest, current) {
		Ok(UpdateStatus::Available {
			current: current.to_string(),
			latest,
			url,
			notes,
			asset,
		})
	} else {
		Ok(UpdateStatus::UpToDate {
			current: current.to_string(),
			latest,
			asset,
		})
	}
}

pub fn parse_release(current: &str, json: &str) -> Result<UpdateStatus, String> {
	parse_release_for_arch(current, host_arch(), json)
}

pub fn check_for_update(current: &str) -> Result<UpdateStatus, String> {
	let output = Command::new("curl")
		.args([
			"-fsSL",
			"--max-time",
			"10",
			"-H",
			"User-Agent: iris",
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

/// Parses a `sha256sum` file and returns the 64-character lowercase hex digest.
pub fn parse_checksum(text: &str) -> Option<String> {
	let token = text.split_whitespace().next()?;
	if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
		Some(token.to_ascii_lowercase())
	} else {
		None
	}
}

fn sha256_hex(path: &Path) -> Result<String, String> {
	let bytes = std::fs::read(path).map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
	let mut hasher = Sha256::new();
	hasher.update(&bytes);
	Ok(format!("{:x}", hasher.finalize()))
}

pub fn verify_signature_with_key(archive: &Path, signature_file: &Path, public_key: &[u8; 32]) -> Result<(), String> {
	let bytes = std::fs::read(archive).map_err(|error| format!("Cannot read {}: {error}", archive.display()))?;
	let signature_bytes = std::fs::read(signature_file)
		.map_err(|error| format!("Cannot read signature {}: {error}", signature_file.display()))?;
	let signature_array: [u8; 64] = signature_bytes
		.as_slice()
		.try_into()
		.map_err(|_| "The update signature has an invalid length.".to_string())?;
	let signature = Signature::from_bytes(&signature_array);
	let key = VerifyingKey::from_bytes(public_key).map_err(|error| format!("Invalid release public key: {error}"))?;
	key.verify_strict(&bytes, &signature)
		.map_err(|_| "The update signature is invalid.".to_string())
}

pub fn verify_checksum(archive: &Path, checksum_file: &Path) -> Result<(), String> {
	let text = std::fs::read_to_string(checksum_file)
		.map_err(|error| format!("Cannot read checksum {}: {error}", checksum_file.display()))?;
	let expected = parse_checksum(&text).ok_or_else(|| "The update checksum file is invalid.".to_string())?;
	let actual = sha256_hex(archive)?;
	if actual != expected {
		return Err(format!(
			"Checksum mismatch for the update download (expected {expected}, got {actual})."
		));
	}
	Ok(())
}

fn download(url: &str, dest: &Path) -> Result<(), String> {
	let output = Command::new("curl")
		.args(["-fsSL", "--max-time", "180", "-o"])
		.arg(dest)
		.arg(url)
		.output()
		.map_err(|error| format!("Cannot run curl: {error}"))?;
	if !output.status.success() {
		let error = String::from_utf8_lossy(&output.stderr);
		return Err(format!("Update download failed: {}", error.trim()));
	}
	Ok(())
}

fn find_file(root: &Path, file_name: &str) -> Option<PathBuf> {
	let mut stack = vec![root.to_path_buf()];
	let mut visited = 0usize;
	while let Some(dir) = stack.pop() {
		visited += 1;
		if visited > 256 {
			break;
		}
		let Ok(entries) = std::fs::read_dir(&dir) else {
			continue;
		};
		for entry in entries.flatten() {
			let path = entry.path();
			if path.is_dir() {
				stack.push(path);
			} else if path.file_name().and_then(|name| name.to_str()) == Some(file_name) {
				return Some(path);
			}
		}
	}
	None
}

/// Verifies the archive checksum, unpacks it, and atomically replaces `target_binary` with the
/// packaged `iris` binary.
pub fn install_archive(archive: &Path, checksum_file: Option<&Path>, target_binary: &Path) -> Result<(), String> {
	let Some(checksum_file) = checksum_file else {
		return Err("The release has no checksum file for this download.".into());
	};
	verify_checksum(archive, checksum_file)?;
	let staging = std::env::temp_dir().join(format!(
		"iris-update-stage-{}-{}",
		std::process::id(),
		std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|duration| duration.as_nanos())
			.unwrap_or(0)
	));
	let _ = std::fs::remove_dir_all(&staging);
	std::fs::create_dir_all(&staging).map_err(|error| format!("Cannot create {}: {error}", staging.display()))?;
	let result = (|| {
		let output = Command::new("tar")
			.arg("-xzf")
			.arg(archive)
			.arg("-C")
			.arg(&staging)
			.output()
			.map_err(|error| format!("Cannot run tar: {error}"))?;
		if !output.status.success() {
			let error = String::from_utf8_lossy(&output.stderr);
			return Err(format!("Update archive could not be unpacked: {}", error.trim()));
		}
		let binary = find_file(&staging, "iris")
			.ok_or_else(|| "The update archive does not contain an iris binary.".to_string())?;
		let bytes = std::fs::read(&binary).map_err(|error| format!("Cannot read unpacked binary: {error}"))?;
		if !bytes.starts_with(b"\x7fELF") {
			return Err("The update archive does not contain a Linux binary.".into());
		}
		if let Some(parent) = target_binary.parent() {
			std::fs::create_dir_all(parent).map_err(|error| format!("Cannot create {}: {error}", parent.display()))?;
		}
		let temp = target_binary.with_file_name(format!(
			".iris.new-{}-{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|duration| duration.as_nanos())
				.unwrap_or(0)
		));
		std::fs::write(&temp, &bytes).map_err(|error| format!("Cannot write {}: {error}", temp.display()))?;
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))
				.map_err(|error| format!("Cannot make {} executable: {error}", temp.display()))?;
		}
		if let Err(error) = std::fs::rename(&temp, target_binary) {
			let _ = std::fs::remove_file(&temp);
			return Err(format!("Cannot install {}: {error}", target_binary.display()));
		}
		Ok(())
	})();
	let _ = std::fs::remove_dir_all(&staging);
	result
}

fn update_binary_path() -> PathBuf {
	if let Some(path) = std::env::var_os("IRIS_UPDATE_BIN").filter(|value| !value.is_empty()) {
		return PathBuf::from(path);
	}
	let home = std::env::var_os("HOME")
		.map(PathBuf::from)
		.unwrap_or_else(|| PathBuf::from("."));
	home.join(".local/bin/iris")
}

/// True when Iris is running inside a Flatpak sandbox, where Flatpak manages updates.
pub fn is_flatpak() -> bool {
	std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists()
}

/// Returns the Flatpak update command when running inside Flatpak.
pub fn flatpak_update_message() -> Option<String> {
	if !is_flatpak() {
		return None;
	}
	let id = std::env::var("FLATPAK_ID").unwrap_or_else(|_| "com.bevry.iris".to_string());
	Some(format!(
		"This copy is managed by Flatpak. Update it with: flatpak update {id}"
	))
}

/// Downloads the release archive, signature, and checksum, verifies them, and installs `iris`
/// into `$HOME/.local/bin/iris` (or `IRIS_UPDATE_BIN`).
pub fn install_update(asset: &UpdateAsset) -> Result<PathBuf, String> {
	if is_flatpak() {
		let id = std::env::var("FLATPAK_ID").unwrap_or_else(|_| "com.bevry.iris".to_string());
		return Err(format!(
			"This copy is managed by Flatpak. Update it with: flatpak update {id}"
		));
	}
	let Some(checksum_url) = asset.checksum_url.as_deref() else {
		return Err("The release has no checksum file for this download. Use the release page instead.".into());
	};
	let Some(signature_url) = asset.signature_url.as_deref() else {
		return Err("The release has no signature file for this download. Use the release page instead.".into());
	};
	let target = update_binary_path();
	install_update_to(asset, checksum_url, signature_url, &target, &RELEASE_PUBLIC_KEY)?;
	Ok(target)
}

fn install_update_to(
	asset: &UpdateAsset,
	checksum_url: &str,
	signature_url: &str,
	target_binary: &Path,
	public_key: &[u8; 32],
) -> Result<(), String> {
	let dir = std::env::temp_dir().join(format!(
		"iris-update-download-{}-{}",
		std::process::id(),
		std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|duration| duration.as_nanos())
			.unwrap_or(0)
	));
	let _ = std::fs::remove_dir_all(&dir);
	std::fs::create_dir_all(&dir).map_err(|error| format!("Cannot create {}: {error}", dir.display()))?;
	let result = (|| {
		let archive = dir.join(&asset.name);
		let checksum = dir.join(format!("{}.sha256", asset.name));
		let signature = dir.join(format!("{}.sig", asset.name));
		download(&asset.url, &archive)?;
		download(checksum_url, &checksum)?;
		download(signature_url, &signature)?;
		verify_signature_with_key(&archive, &signature, public_key)?;
		install_archive(&archive, Some(&checksum), target_binary)
	})();
	let _ = std::fs::remove_dir_all(&dir);
	result
}

#[cfg(test)]
mod tests {
	use super::*;
	use ed25519_dalek::{Signer, SigningKey};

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
			parse_release_for_arch("0.1.0", "x86_64", json).unwrap(),
			UpdateStatus::Available {
				current: "0.1.0".into(),
				latest: "0.2.0".into(),
				url: "https://example.test/release".into(),
				notes: "Notes".into(),
				asset: None,
			}
		);
		let same = r#"{"tag_name":"v0.1.0","html_url":"https://example.test/release","body":""}"#;
		assert_eq!(
			parse_release("0.1.0", same).unwrap(),
			UpdateStatus::UpToDate {
				current: "0.1.0".into(),
				latest: "0.1.0".into(),
				asset: None,
			}
		);
	}

	#[test]
	fn finds_the_linux_release_asset_and_checksum() {
		let json = r#"{
			"tag_name":"v0.2.0",
			"html_url":"https://example.test/release",
			"body":"Notes",
			"assets":[
				{"name":"Iris.zip","browser_download_url":"https://example.test/Iris.zip"},
				{"name":"iris-linux-x86_64.tar.gz","browser_download_url":"https://example.test/iris-linux-x86_64.tar.gz"},
				{"name":"iris-linux-x86_64.tar.gz.sha256","browser_download_url":"https://example.test/iris-linux-x86_64.tar.gz.sha256"},
				{"name":"iris-linux-x86_64.tar.gz.sig","browser_download_url":"https://example.test/iris-linux-x86_64.tar.gz.sig"}
			]
		}"#;
		let status = parse_release_for_arch("0.1.0", "x86_64", json).unwrap();
		let UpdateStatus::Available { asset, .. } = status else {
			panic!("expected an available update");
		};
		let asset = asset.unwrap();
		assert_eq!(asset.name, "iris-linux-x86_64.tar.gz");
		assert_eq!(asset.url, "https://example.test/iris-linux-x86_64.tar.gz");
		assert_eq!(
			asset.checksum_url.as_deref(),
			Some("https://example.test/iris-linux-x86_64.tar.gz.sha256")
		);
		assert_eq!(
			asset.signature_url.as_deref(),
			Some("https://example.test/iris-linux-x86_64.tar.gz.sig")
		);
		let UpdateStatus::Available { asset: other, .. } = parse_release_for_arch("0.1.0", "aarch64", json).unwrap()
		else {
			panic!("expected an available update");
		};
		assert!(other.is_none());
	}

	#[test]
	fn parses_and_verifies_checksums() {
		let checksum = "ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789  iris-linux-x86_64.tar.gz\n";
		assert_eq!(
			parse_checksum(checksum).as_deref(),
			Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
		);
		assert!(parse_checksum("not a checksum").is_none());
	}

	#[test]
	fn installs_a_verified_archive_atomically() {
		use std::os::unix::fs::PermissionsExt;
		let base = std::env::temp_dir().join(format!(
			"iris-update-test-{}-{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|duration| duration.as_nanos())
				.unwrap_or(0)
		));
		let package = base.join("iris-linux-x86_64");
		std::fs::create_dir_all(&package).unwrap();
		let fake_binary = package.join("iris");
		std::fs::write(&fake_binary, b"\x7fELF\x02\x01\x01 test binary").unwrap();
		let package_root = base.join("dist");
		std::fs::create_dir_all(&package_root).unwrap();
		let archive = package_root.join("iris-linux-x86_64.tar.gz");
		let tar = Command::new("tar")
			.arg("-czf")
			.arg(&archive)
			.arg("-C")
			.arg(&base)
			.arg("iris-linux-x86_64")
			.output()
			.unwrap();
		assert!(tar.status.success());
		let digest = sha256_hex(&archive).unwrap();
		let checksum = package_root.join("iris-linux-x86_64.tar.gz.sha256");
		std::fs::write(&checksum, format!("{digest}  iris-linux-x86_64.tar.gz\n")).unwrap();
		let target = base.join("installed/bin/iris");
		install_archive(&archive, Some(&checksum), &target).unwrap();
		let installed = std::fs::read(&target).unwrap();
		assert!(installed.starts_with(b"\x7fELF"));
		assert_ne!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o111, 0);
		let mut bad = checksum.clone();
		bad.set_extension("bad.sha256");
		std::fs::write(&bad, format!("{}  bad\n", "0".repeat(64))).unwrap();
		let bad_target = base.join("installed/bin/iris-bad");
		assert!(install_archive(&archive, Some(&bad), &bad_target).is_err());
		assert!(!bad_target.exists());
		let _ = std::fs::remove_dir_all(&base);
	}

	#[test]
	fn downloads_and_installs_from_file_urls() {
		let base = std::env::temp_dir().join(format!(
			"iris-update-url-test-{}-{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|duration| duration.as_nanos())
				.unwrap_or(0)
		));
		let package = base.join("iris-linux-x86_64");
		std::fs::create_dir_all(&package).unwrap();
		std::fs::write(package.join("iris"), b"\x7fELF\x02\x01\x01 test binary").unwrap();
		let archive = base.join("iris-linux-x86_64.tar.gz");
		let tar = Command::new("tar")
			.arg("-czf")
			.arg(&archive)
			.arg("-C")
			.arg(&base)
			.arg("iris-linux-x86_64")
			.output()
			.unwrap();
		assert!(tar.status.success());
		let digest = sha256_hex(&archive).unwrap();
		let checksum = base.join("iris-linux-x86_64.tar.gz.sha256");
		std::fs::write(&checksum, format!("{digest}  iris-linux-x86_64.tar.gz\n")).unwrap();
		let signing = SigningKey::from_bytes(&[7u8; 32]);
		let public_key = signing.verifying_key().to_bytes();
		let signature = base.join("iris-linux-x86_64.tar.gz.sig");
		let signed_bytes = signing.sign(&std::fs::read(&archive).unwrap());
		std::fs::write(&signature, signed_bytes.to_bytes()).unwrap();
		let asset = UpdateAsset {
			name: "iris-linux-x86_64.tar.gz".into(),
			url: format!("file://{}", archive.display()),
			checksum_url: Some(format!("file://{}", checksum.display())),
			signature_url: Some(format!("file://{}", signature.display())),
		};
		let target = base.join("bin/iris");
		install_update_to(
			&asset,
			asset.checksum_url.as_deref().unwrap(),
			asset.signature_url.as_deref().unwrap(),
			&target,
			&public_key,
		)
		.unwrap();
		let installed = std::fs::read(&target).unwrap();
		assert!(installed.starts_with(b"\x7fELF"));

		// A different key must refuse the same archive and leave the target untouched.
		let bad_sig = base.join("iris-linux-x86_64.tar.gz.badsig");
		let wrong_key = SigningKey::from_bytes(&[9u8; 32]);
		std::fs::write(&bad_sig, wrong_key.sign(&std::fs::read(&archive).unwrap()).to_bytes()).unwrap();
		let bad_target = base.join("bin/iris-untrusted");
		assert!(
			install_update_to(
				&asset,
				asset.checksum_url.as_deref().unwrap(),
				&format!("file://{}", bad_sig.display()),
				&bad_target,
				&public_key,
			)
			.is_err()
		);
		assert!(!bad_target.exists());
		let _ = std::fs::remove_dir_all(&base);
	}

	#[test]
	fn verifies_the_embedded_release_public_key() {
		assert!(VerifyingKey::from_bytes(&RELEASE_PUBLIC_KEY).is_ok());
		assert!(RELEASE_PUBLIC_KEY != [0u8; 32]);
	}
}
