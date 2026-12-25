//! A change to what the user consents to raises `CATALOG_VERSION`. The review screen sends the
//! version back with the consent, and the download manager refuses another one, so a consent given
//! to the catalog as it was does not start a download of what it became.

use astarot_ops::downloads::catalog::{artifact_url, catalog, CATALOG_VERSION};
use serde_json::json;
use sha2::{Digest, Sha256};

/// The version and the digest of the catalog it names. They change together: the version is never
/// left as it was while the digest changes.
const REVIEWED: (&str, &str) = ("2026-12-23.1", "80559eccbd743ed0e0ac634c5b97f665594466013f323673aac2c671f94c940d");

/// SHA-256 over every entry as the review shows it and the manager fetches it: the names, the
/// licenses, the restrictions to acknowledge, and the address, size and hash of each file.
fn digest() -> String {
    let entries: Vec<_> = catalog()
        .iter()
        .map(|model| {
            let urls: Vec<_> = model.artifacts.iter().map(|file| artifact_url(model, file)).collect();
            json!({ "model": model, "restrictions": model.restrictions(), "urls": urls })
        })
        .collect();
    Sha256::digest(serde_json::to_vec(&entries).unwrap()).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn a_change_to_the_catalog_raises_its_version() {
    let (version, reviewed) = REVIEWED;
    let digest = digest();
    assert!(
        digest == reviewed || CATALOG_VERSION != version,
        "The catalog changed, but CATALOG_VERSION is still {version}. Raise it in native/ops/src/downloads/catalog.rs, \
         so that a consent given to the earlier catalog fails"
    );
    assert_eq!((CATALOG_VERSION, digest.as_str()), REVIEWED, "Write the new version and digest into REVIEWED in this file");
}
