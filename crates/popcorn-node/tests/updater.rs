use popcorn_node::{sha256_bytes, updater::Updater};
use popcorn_pqc::{MlDsa65KeyPair, PlatformArtifact, ReleaseManifest, SignedReleaseManifest};

#[test]
fn signed_release_rejects_wrong_key_modified_manifest_or_corrupt_artifact() {
    let signer = MlDsa65KeyPair::generate().unwrap();
    let client = Updater::new(vec![signer.public.clone()]).unwrap();
    let installer = b"installer";
    let artifact = PlatformArtifact {
        os: "macos".into(),
        arch: "aarch64".into(),
        url: "https://example.invalid/popcorn.dmg".into(),
        size_bytes: installer.len() as u64,
        sha256: sha256_bytes(installer),
    };
    let body = ReleaseManifest {
        version: "1.0".into(),
        artifacts: vec![artifact],
    };
    let signed = SignedReleaseManifest::sign(body, &signer).unwrap();
    let bytes = serde_json::to_vec(&signed).unwrap();
    let mut verified = client.verify_manifest(&bytes).unwrap();
    let artifact = client.artifact(&verified, "macos", "aarch64").unwrap();
    assert!(artifact.matches(installer));
    assert!(!artifact.matches(b"installeR"));
    assert!(!artifact.matches(b"install"));
    let other = Updater::new(vec![MlDsa65KeyPair::generate().unwrap().public]).unwrap();
    assert!(other.verify_manifest(&bytes).is_err());
    verified.body.version = "2.0".into();
    assert!(client.artifact(&verified, "macos", "aarch64").is_err());
}
