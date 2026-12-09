use poise::serenity_prelude as serenity;
use std::path::Path;

#[test]
fn http_clients_initialize_without_rustls_provider_conflict() {
    let _ = reqwest::Client::new();
    let _ = serenity::Http::new("dummy");
}

#[test]
fn single_reqwest_version_in_cargo_lock() {
    let lock_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock");
    let lock_content = std::fs::read_to_string(&lock_path)
        .unwrap_or_else(|e| panic!("Failed to read {}: {e}", lock_path.display()));

    let mut reqwest_versions = Vec::new();
    let mut in_reqwest_package = false;

    for line in lock_content.lines().map(str::trim) {
        if line == "[[package]]" {
            in_reqwest_package = false;
        } else if line == r#"name = "reqwest""# {
            in_reqwest_package = true;
        } else if in_reqwest_package {
            if let Some(version) = line
                .strip_prefix(r#"version = ""#)
                .and_then(|s| s.strip_suffix('"'))
            {
                reqwest_versions.push(version.to_owned());
                in_reqwest_package = false;
            }
        }
    }

    assert_eq!(
        reqwest_versions.len(),
        1,
        "Expected a single reqwest version in Cargo.lock (matching poise/serenity/songbird), found: {reqwest_versions:?}"
    );
}
