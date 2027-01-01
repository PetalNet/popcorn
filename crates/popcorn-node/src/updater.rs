use super::*;
pub struct Updater {
    client: reqwest::Client,
    pinned: Vec<MlDsa65PublicKey>,
}
impl Updater {
    pub fn new(pinned: Vec<MlDsa65PublicKey>) -> Result<Self> {
        ensure(!pinned.is_empty())?;
        Ok(Self {
            client: reqwest::Client::builder()
                .https_only(true)
                .timeout(Duration::from_secs(300))
                .build()?,
            pinned,
        })
    }
    async fn fetch(&self, url: &str, max: u64) -> Result<Vec<u8>> {
        let mut res = self.client.get(url).send().await?.error_for_status()?;
        let mut data = vec![];
        while let Some(chunk) = res.chunk().await? {
            ensure(data.len() as u64 + chunk.len() as u64 <= max)?;
            data.extend_from_slice(&chunk)
        }
        Ok(data)
    }
    pub async fn check(&self, url: &str) -> Result<SignedReleaseManifest> {
        self.verify_manifest(&self.fetch(url, 1024 * 1024).await?)
    }
    pub fn verify_manifest(&self, bytes: &[u8]) -> Result<SignedReleaseManifest> {
        ensure(bytes.len() <= 1024 * 1024)?;
        let signed: SignedReleaseManifest = serde_json::from_slice(bytes)?;
        signed.verify(&self.pinned)?;
        Ok(signed)
    }
    /// Caller obtains user confirmation before requesting the installer.
    pub async fn installer(
        &self,
        signed: &SignedReleaseManifest,
        os: &str,
        arch: &str,
    ) -> Result<Vec<u8>> {
        let artifact = self.artifact(signed, os, arch)?;
        let bytes = self.fetch(&artifact.url, artifact.size_bytes).await?;
        ensure(artifact.matches(&bytes))?;
        Ok(bytes)
    }
    pub fn artifact<'a>(
        &self,
        signed: &'a SignedReleaseManifest,
        os: &str,
        arch: &str,
    ) -> Result<&'a PlatformArtifact> {
        signed.verify(&self.pinned)?;
        let a = signed
            .body
            .artifacts
            .iter()
            .find(|v| v.os == os && v.arch == arch)
            .ok_or(Missing)?;
        ensure(a.url.starts_with("https://"))?;
        Ok(a)
    }
}
