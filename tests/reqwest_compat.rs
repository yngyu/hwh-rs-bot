use poise::serenity_prelude as serenity;
use std::path::Path;

fn cargo_lock_versions(package_name: &str) -> Vec<String> {
    let lock_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock");
    let lock_content = std::fs::read_to_string(&lock_path)
        .unwrap_or_else(|e| panic!("Failed to read {}: {e}", lock_path.display()));

    let target_name_line = format!(r#"name = "{package_name}""#);
    let mut versions = Vec::new();
    let mut in_target_package = false;

    for line in lock_content.lines().map(str::trim) {
        if line == "[[package]]" {
            in_target_package = false;
        } else if line == target_name_line {
            in_target_package = true;
        } else if in_target_package {
            if let Some(version) = line
                .strip_prefix(r#"version = ""#)
                .and_then(|s| s.strip_suffix('"'))
            {
                versions.push(version.to_owned());
                in_target_package = false;
            }
        }
    }

    versions
}

#[test]
fn http_clients_initialize_without_rustls_provider_conflict() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let _ = rustls::ClientConfig::builder();
    let _ = reqwest::Client::new();
    let _ = serenity::Http::new("dummy");
}

#[test]
fn single_reqwest_version_in_cargo_lock() {
    let reqwest_versions = cargo_lock_versions("reqwest");
    assert_eq!(
        reqwest_versions.len(),
        1,
        "Expected a single reqwest version in Cargo.lock (matching poise/serenity/songbird), found: {reqwest_versions:?}"
    );
}

#[test]
fn single_symphonia_version_in_cargo_lock() {
    let symphonia_versions = cargo_lock_versions("symphonia");
    assert_eq!(
        symphonia_versions.len(),
        1,
        "Expected a single symphonia version in Cargo.lock (matching songbird for WAV feature unification), found: {symphonia_versions:?}"
    );
}
