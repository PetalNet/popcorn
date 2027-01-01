use crate::{
    Result,
    RuntimeError::{self, Invalid},
};
use popcorn_core::{ModelCatalogOrigin as Origin, ModelDescriptor, WorkloadKind};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::io::AsyncReadExt;

#[async_trait::async_trait]
pub trait CatalogSource: Send + Sync {
    async fn models(&self) -> Result<Vec<ModelDescriptor>>;
}
#[derive(Default)]
pub struct ModelCatalogManager {
    pub sources: Vec<Box<dyn CatalogSource>>,
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
impl ModelCatalogManager {
    pub fn bundled() -> Vec<ModelDescriptor> {
        serde_json::from_str(include_str!("starter.json")).expect("validated bundled catalog")
    }
    pub async fn models(&self) -> Result<Vec<ModelDescriptor>> {
        let mut models = Self::bundled();
        for source in &self.sources {
            models.extend(source.models().await?)
        }
        Ok(models)
    }
    pub fn load_json(bytes: &[u8], origin: Origin) -> Result<Vec<ModelDescriptor>> {
        let mut list: Vec<ModelDescriptor> = serde_json::from_slice(bytes)?;
        for m in &mut list {
            if m.id.is_empty()
                || m.size_bytes == 0
                || !valid_hash(&m.sha256)
                || m.min_context > m.recommended_context
                || m.revision.as_str().is_empty()
            {
                return Err(Invalid("invalid model descriptor"));
            }
            m.catalog_origin = origin.clone();
        }
        Ok(list)
    }
    pub async fn load_url(url: &str) -> Result<Vec<ModelDescriptor>> {
        let data = reqwest::get(url).await?.error_for_status()?.bytes().await?;
        Self::load_json(&data, Origin::CustomUrl(url.into()))
    }
    pub fn import_gguf(path: &Path) -> Result<ModelDescriptor> {
        let path = path.canonicalize()?;
        let mut f = File::open(&path)?;
        let mut header = [0; 8];
        f.read_exact(&mut header)?;
        let version = u32::from_le_bytes(header[4..].try_into().unwrap());
        if &header[..4] != b"GGUF" || !(1..=3).contains(&version) {
            return Err(Invalid("invalid GGUF header"));
        }
        let mut hash = Sha256::new();
        hash.update(header);
        let size = 8 + std::io::copy(&mut f, &mut hash)?;
        let url = reqwest::Url::from_file_path(&path).map_err(|_| Invalid("invalid path"))?;
        let mut m = descriptor(
            path.file_name().unwrap().to_string_lossy().as_ref(),
            hex::encode(hash.finalize()),
            size,
            url.into(),
            Origin::LocalFile,
        );
        m.tags.push(format!("gguf-v{version}"));
        Ok(m)
    }
    pub async fn search_huggingface_gguf(query: &str) -> Result<Vec<ModelDescriptor>> {
        Self::search_huggingface_gguf_sorted(query, "downloads").await
    }
    pub async fn search_huggingface_gguf_sorted(
        query: &str,
        sort: &str,
    ) -> Result<Vec<ModelDescriptor>> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()?;
        let (hf_sort, limit) = match sort {
            "likes" => ("likes", "12"),
            "trending" => ("trendingScore", "12"),
            "newest" => ("lastModified", "12"),
            "official" => ("downloads", "20"),
            _ => ("downloads", "12"),
        };
        let mut repos: Vec<serde_json::Value> = client
            .get("https://huggingface.co/api/models")
            .query(&[
                ("search", query),
                ("filter", "gguf"),
                ("sort", hf_sort),
                ("direction", "-1"),
                ("limit", limit),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if sort == "official" {
            repos.sort_by_key(|repo| {
                let id = repo["id"].as_str().unwrap_or_default();
                match hf_trust_tag(id) {
                    Some("hf-official") => 0u8,
                    Some("hf-trusted") => 1,
                    _ => 2,
                }
            });
            repos.truncate(12);
        }
        let mut out = vec![];
        for repo in repos {
            let Some(id) = repo["id"].as_str() else {
                continue;
            };
            let info = client
                .get(format!("https://huggingface.co/api/models/{id}"))
                .query(&[("blobs", "true")])
                .send()
                .await?;
            if !info.status().is_success() {
                continue;
            }
            let meta: serde_json::Value = info.json().await?;
            out.extend(siblings(&meta));
        }
        Ok(out)
    }
}

fn hf_trust_tag(repo: &str) -> Option<&'static str> {
    let owner = repo.split('/').next().unwrap_or_default();
    if [
        "qwen",
        "meta-llama",
        "google",
        "mistralai",
        "deepseek-ai",
        "microsoft",
        "allenai",
        "ibm-granite",
        "zai-org",
        "moonshotai",
        "openai",
        "nvidia",
        "cohereforai",
        "huggingfacetb",
        "liquidai",
        "nomic-ai",
        "baai",
        "jinaai",
        "black-forest-labs",
        "stabilityai",
        "ggml-org",
    ]
    .iter()
    .any(|o| owner.eq_ignore_ascii_case(o))
    {
        return Some("hf-official");
    }
    if [
        "bartowski",
        "unsloth",
        "lmstudio-community",
        "mradermacher",
        "thebloke",
        "maziyarpanahi",
    ]
    .iter()
    .any(|o| owner.eq_ignore_ascii_case(o))
    {
        return Some("hf-trusted");
    }
    None
}

fn is_sidecar_gguf(name: &str) -> bool {
    let lower = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    !lower.ends_with(".gguf")
        || lower.contains("-of-")
        || lower.contains("mmproj")
        || lower.starts_with("dflash-")
        || lower.starts_with("mtp-")
        || lower.contains("-draft-")
        || lower.ends_with("-draft.gguf")
        || lower.contains("imatrix")
}

fn siblings(meta: &serde_json::Value) -> Vec<ModelDescriptor> {
    let mut list = vec![];
    let (Some(repo), Some(commit), Some(files)) = (
        meta["id"].as_str(),
        meta["sha"].as_str(),
        meta["siblings"].as_array(),
    ) else {
        return list;
    };
    let trust = hf_trust_tag(repo);
    for file in files {
        let lfs = &file["lfs"];
        let (Some(name), Some(hash), Some(size)) = (
            file["rfilename"].as_str(),
            lfs["sha256"].as_str(),
            lfs["size"].as_u64(),
        ) else {
            continue;
        };
        if is_sidecar_gguf(name) || !valid_hash(hash) || size == 0 {
            continue;
        }
        let mut url = reqwest::Url::parse("https://huggingface.co").unwrap();
        url.path_segments_mut()
            .unwrap()
            .extend(repo.split('/'))
            .push("resolve")
            .push(commit)
            .extend(name.split('/'));
        let mut m = descriptor(
            name.rsplit('/').next().unwrap(),
            hash.into(),
            size,
            url.into(),
            Origin::HuggingFace,
        );
        m.id = format!("{repo}/{name}");
        if let Some(tag) = trust
            && !m.tags.iter().any(|t| t == tag)
        {
            m.tags.push(tag.into());
        }
        m.workload_kind = match meta["pipeline_tag"].as_str() {
            Some("feature-extraction" | "sentence-similarity") => WorkloadKind::Embeddings,
            Some("text-to-image") => WorkloadKind::ImageGeneration,
            Some("automatic-speech-recognition") => WorkloadKind::AudioTranscription,
            _ => m.workload_kind,
        };
        list.push(m)
    }
    list
}
fn descriptor(file: &str, hash: String, size: u64, url: String, origin: Origin) -> ModelDescriptor {
    let name = file.rsplit_once('.').map_or(file, |p| p.0);
    let mut m = ModelCatalogManager::bundled()
        .into_iter()
        .find(|m| m.sha256 == hash)
        .unwrap_or_else(|| {
            let quant = name
                .rsplit(['-', '.'])
                .next()
                .unwrap_or("unknown")
                .to_uppercase();
            let embedding = name.to_lowercase().contains("embed");
            let (recommended_context, n_layers, n_kv_heads) =
                if !matches!(origin, Origin::HuggingFace) || size < 100_000_000 {
                    (4096, 64, 16)
                } else if embedding {
                    (8192, 12, 12)
                } else if size < 3_000_000_000 {
                    (32768, 28, 4)
                } else if size < 10_000_000_000 {
                    (32768, 32, 4)
                } else {
                    (16384, 48, 4)
                };
            // Conservative planning defaults until the backend verifies the model.
            ModelDescriptor {
                id: name.into(),
                name: name.into(),
                family: name.split('-').next().unwrap_or(name).into(),
                quantization: quant,
                revision: hash.clone().into(),
                sha256: hash,
                size_bytes: size,
                workload_kind: if embedding {
                    WorkloadKind::Embeddings
                } else {
                    WorkloadKind::ChatCompletions
                },
                recommended_context,
                min_context: 512,
                n_layers,
                n_kv_heads,
                head_dim: 128,
                supports_vision: false,
                supports_tools: false,
                tags: vec!["estimated-metadata".into()],
                source_urls: vec![],
                catalog_origin: Origin::LocalFile,
            }
        });
    m.source_urls = vec![url];
    m.catalog_origin = origin;
    m
}

#[derive(Default)]
struct Ledger {
    reserved: u64,
    staging: HashSet<PathBuf>,
}
struct Storage {
    root: PathBuf,
    quota: u64,
    ledger: Mutex<Ledger>,
    _lock: File,
}
#[derive(Clone)]
pub struct ModelStorageManager(Arc<Storage>);
#[must_use]
pub struct QuotaReservation {
    storage: Arc<Storage>,
    bytes: u64,
    part: Option<PathBuf>,
}
// Move ownership into each blocking operation. Dropping the JoinHandle
// detaches the operation, but cannot unlock its path or release its quota.
struct Stage {
    file: Option<File>,
    reservation: QuotaReservation,
}
impl Stage {
    async fn run(
        mut self,
        operation: impl FnOnce(&mut Self) -> std::io::Result<()> + Send + 'static,
    ) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            operation(&mut self)?;
            Ok(self)
        })
        .await
        .map_err(|_| Invalid("staging task failed"))?
    }
}
impl Drop for QuotaReservation {
    fn drop(&mut self) {
        let mut ledger = self.storage.ledger.lock().unwrap();
        ledger.reserved -= self.bytes;
        if let Some(p) = &self.part {
            ledger.staging.remove(p);
        }
    }
}
fn usage(dir: &Path, active: &HashSet<PathBuf>) -> Result<u64> {
    let mut total = 0u64;
    for e in fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        if active.contains(&p) {
            continue;
        }
        let t = e.file_type()?;
        let n = if t.is_dir() {
            usage(&p, active)?
        } else {
            e.metadata()?.len()
        };
        total = total.checked_add(n).ok_or(RuntimeError::QuotaExceeded)?;
    }
    Ok(total)
}
impl ModelStorageManager {
    /// Exclusive writer for this quota root. Installed files, including pins,
    /// are immutable. Eviction is never performed implicitly.
    pub fn new(root: impl AsRef<Path>, quota_bytes: u64) -> Result<Self> {
        fs::create_dir_all(&root)?;
        let root = root.as_ref().canonicalize()?;
        let lock = File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(root.join(".quota-lock"))?;
        lock.try_lock()
            .map_err(|_| Invalid("storage already in use"))?;
        Ok(Self(Arc::new(Storage {
            root,
            quota: quota_bytes,
            ledger: Default::default(),
            _lock: lock,
        })))
    }
    pub fn reserve(&self, bytes: u64) -> Result<QuotaReservation> {
        self.claim(bytes, None)
    }
    fn claim(&self, bytes: u64, part: Option<PathBuf>) -> Result<QuotaReservation> {
        let mut ledger = self.0.ledger.lock().unwrap();
        let mut active = ledger.staging.clone();
        if let Some(p) = &part
            && !active.insert(p.clone())
        {
            return Err(Invalid("download already active"));
        }
        let used = usage(&self.0.root, &active)?;
        if used
            .checked_add(ledger.reserved)
            .and_then(|v| v.checked_add(bytes))
            .is_none_or(|t| t > self.0.quota)
        {
            return Err(RuntimeError::QuotaExceeded);
        }
        ledger.staging = active;
        ledger.reserved += bytes;
        Ok(QuotaReservation {
            storage: self.0.clone(),
            bytes,
            part,
        })
    }
    pub async fn download(&self, m: &ModelDescriptor) -> Result<PathBuf> {
        let url = m.source_urls.first().ok_or(Invalid("missing source"))?;
        let ext = url.split('?').next().unwrap().rsplit('.').next().unwrap();
        let ext = match ext {
            "gguf" | "bin" | "safetensors" => ext,
            _ => "weights",
        };
        self.download_verified(url, &format!("{}.{ext}", m.sha256), m.size_bytes, &m.sha256)
            .await
    }
    /// Same staged transfer for runtime binaries and weights.
    pub async fn download_verified(
        &self,
        url: &str,
        name: &str,
        size: u64,
        sha: &str,
    ) -> Result<PathBuf> {
        if !valid_hash(sha)
            || size == 0
            || name.is_empty()
            || name.starts_with('.')
            || name.to_lowercase().ends_with(".part")
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err(Invalid("invalid artifact"));
        }
        let dest = self.0.root.join(name);
        let part = self.0.root.join(format!("{name}.part"));
        let mut stage = Stage {
            file: None,
            reservation: self.claim(size, Some(part.clone()))?,
        };
        if dest.symlink_metadata().is_ok() {
            return Err(Invalid("already installed"));
        }
        let mut hash = Sha256::new();
        let mut offset = 0;
        if let Ok(meta) = part.symlink_metadata() {
            if !meta.is_file() || meta.len() > size {
                return Err(Invalid("invalid partial file"));
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
                return Err(Invalid("linked partial file"));
            }
            let mut input = tokio::fs::File::open(&part).await?;
            let mut buf = vec![0; 128 * 1024];
            loop {
                let n = input.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
                offset += n as u64;
            }
        }
        if offset < size {
            let mut req = reqwest::Client::new().get(url);
            if offset > 0 {
                req = req.header("Range", format!("bytes={offset}-"))
            }
            let mut response = req.send().await?.error_for_status()?;
            match response.status().as_u16() {
                200 => {
                    offset = 0;
                    hash = Sha256::new()
                }
                206 if response
                    .headers()
                    .get("Content-Range")
                    .and_then(|v| v.to_str().ok())
                    == Some(&format!("bytes {offset}-{}/{size}", size - 1)) => {}
                _ => return Err(Invalid("unexpected download range")),
            }
            stage = stage
                .run(move |s| {
                    s.file = Some(
                        fs::OpenOptions::new()
                            .create(true)
                            .write(true)
                            .append(offset > 0)
                            .truncate(offset == 0)
                            .open(s.reservation.part.as_ref().unwrap())?,
                    );
                    Ok(())
                })
                .await?;
            while let Some(chunk) = response.chunk().await? {
                if chunk.len() as u64 > size - offset {
                    return Err(Invalid("artifact exceeds reservation"));
                }

                hash.update(&chunk);
                offset += chunk.len() as u64;
                stage = stage
                    .run(move |s| s.file.as_mut().unwrap().write_all(&chunk))
                    .await?;
            }
            stage = stage.run(|s| s.file.take().unwrap().sync_all()).await?;
        }
        if offset != size {
            return Err(Invalid("incomplete download"));
        }
        if !hex::encode(hash.finalize()).eq_ignore_ascii_case(sha) {
            fs::remove_file(&part)?;
            return Err(RuntimeError::HashMismatch);
        }
        fs::rename(&part, &dest)?;
        drop(stage);
        Ok(dest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hf_requires_complete_pinned_files() {
        let hash = "f".repeat(64);
        let meta = serde_json::json!({"id":"Qwen/Qwen2.5-7B-Instruct-GGUF","sha":"revision","siblings":[
        {"rfilename":"model Q4_K_M.gguf","lfs":{"sha256":hash,"size":32}},
        {"rfilename":"model-00001-of-00002.gguf","lfs":{"sha256":hash,"size":12}},
        {"rfilename":"dflash-Qwen4-35B-A3B-Q4_K_M.gguf","lfs":{"sha256":hash,"size":12}},
        {"rfilename":"mtp-Qwen4-35B-A3B-BF16.gguf","lfs":{"sha256":hash,"size":12}},
        {"rfilename":"unpinned.gguf"},
        {"rfilename":"README.md","lfs":{"sha256":hash,"size":123}}
        ]});
        let items = siblings(&meta);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].sha256, hash);
        assert!(items[0].tags.iter().any(|t| t == "hf-official"));
        assert_eq!(
            items[0].source_urls[0],
            "https://huggingface.co/Qwen/Qwen2.5-7B-Instruct-GGUF/resolve/revision/model%20Q4_K_M.gguf"
        );
    }
}

#[cfg(test)]
#[tokio::test]
async fn cancellation_retains_stage_until_write_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let storage = ModelStorageManager::new(dir.path(), 10).unwrap();
    let path = storage.0.root.join("test.part");
    let stage = Stage {
        file: Some(File::create(&path).unwrap()),
        reservation: storage.claim(10, Some(path.clone())).unwrap(),
    };
    let (started, ready) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let task = tokio::spawn(stage.run(move |s| {
        started.send(()).unwrap();
        wait.recv().unwrap();
        s.file.as_mut().unwrap().write_all(b"ok")
    }));
    ready.await.unwrap();
    task.abort();
    assert!(task.await.is_err());
    assert!(storage.reserve(1).is_err());
    assert!(storage.claim(10, Some(path.clone())).is_err());
    release.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while storage.claim(10, Some(path.clone())).is_err() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(fs::read(path).unwrap(), b"ok");
}
