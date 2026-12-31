//! The model guide: a checked list of local models, what this computer can
//! run, and downloads through Ollama.

pub mod hardware;

use futures_util::StreamExt;
use nova_models::ModelProvider;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::task::JoinHandle;

/// Ollama reports progress several times a second, but is silent while it
/// checks a finished file, which takes minutes for the largest models.
const STALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Disk space to leave free after a download.
const DISK_RESERVE: u64 = 2_000_000_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuideModel {
    pub id: String,
    pub name: String,
    pub maker: String,
    pub about: String,
    pub uses: Vec<String>,
    /// Download size from Ollama's registry.
    pub size_bytes: u64,
    /// Mixture-of-experts: copes better when part of it sits in normal RAM.
    pub moe: bool,
    /// Oldest Ollama version that can run it.
    pub requires: Option<String>,
    /// Other names in Ollama's library for the same files.
    pub aliases: Vec<String>,
    /// Groups the sizes of one model, e.g. `gemma4`.
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub family_name: String,
    /// Chosen by hand. Only these are suggested.
    #[serde(default)]
    pub pick: bool,
    /// Year and month of the last change in Ollama's library.
    #[serde(default)]
    pub updated: Option<String>,
}

/// One entry of `library.json`, which `scripts/update-model-library.mjs` writes.
#[derive(Deserialize)]
struct LibraryFamily {
    id: String,
    name: String,
    maker: String,
    about: String,
    updated: Option<String>,
    models: Vec<LibraryModel>,
}

#[derive(Deserialize)]
struct LibraryModel {
    tag: String,
    size_bytes: u64,
    uses: Vec<String>,
    moe: bool,
    requires: Option<String>,
    aliases: Vec<String>,
}

impl GuideModel {
    pub fn installed_as<'a>(&'a self, installed: &[String]) -> Option<&'a str> {
        std::iter::once(&self.id)
            .chain(&self.aliases)
            .find(|name| installed.contains(name))
            .map(String::as_str)
    }
}

/// The hand-picked models, most capable first, then the rest of Ollama's
/// library, most popular first.
pub fn catalog() -> &'static [GuideModel] {
    static CATALOG: OnceLock<Vec<GuideModel>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut models: Vec<GuideModel> =
            serde_json::from_str(include_str!("catalog.json")).expect("the picked list is valid");
        let library: Vec<LibraryFamily> =
            serde_json::from_str(include_str!("library.json")).expect("the library list is valid");
        for model in &mut models {
            model.pick = true;
            model.family = model.id.split(':').next().unwrap_or_default().to_string();
            let family = library.iter().find(|f| f.id == model.family);
            model.family_name = family.map_or_else(|| model.name.clone(), |f| f.name.clone());
            model.updated = family.and_then(|f| f.updated.clone());
        }
        for family in library {
            for model in family.models {
                let full = |tag: &String| format!("{}:{tag}", family.id);
                models.push(GuideModel {
                    id: full(&model.tag),
                    name: match model.tag.split('-').next() {
                        // "Command R7B" already says its size.
                        Some(size)
                            if size != "latest" && !family.name.ends_with(&size.to_uppercase()) =>
                        {
                            format!("{} {}", family.name, size.to_uppercase())
                        }
                        _ => family.name.clone(),
                    },
                    maker: family.maker.clone(),
                    about: family.about.clone(),
                    uses: model.uses,
                    size_bytes: model.size_bytes,
                    moe: model.moe,
                    requires: model.requires,
                    aliases: model.aliases.iter().map(full).collect(),
                    family: family.id.clone(),
                    family_name: family.name.clone(),
                    pick: false,
                    updated: family.updated.clone(),
                });
            }
        }
        models
    })
}

/// True when `version` is known to be older than `required`.
pub fn is_older(version: &str, required: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> {
        v.split(['-', '+'])
            .next()?
            .split('.')
            .map(|part| part.parse().ok())
            .collect()
    };
    match (parse(version), parse(required)) {
        // Development builds call themselves 0.0.0.
        (Some(v), Some(r)) => v.iter().any(|n| *n > 0) && v < r,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Downloading,
    /// All data is here; Ollama is checking and installing it.
    Finishing,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct Download {
    pub model: String,
    pub status: DownloadStatus,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DownloadError {
    UnknownModel,
    AlreadyRunning,
    DiskFull { needed: u64, free: u64 },
}

struct Entry {
    download: Download,
    task: Option<JoinHandle<()>>,
}

/// Downloads run in the engine, so they continue while other pages are open.
#[derive(Default)]
pub struct Downloads {
    entries: Arc<Mutex<BTreeMap<String, Entry>>>,
}

impl Downloads {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list(&self) -> Vec<Download> {
        self.lock().values().map(|e| e.download.clone()).collect()
    }

    /// Only models in the catalog can be downloaded.
    pub fn start(
        &self,
        provider: Arc<dyn ModelProvider>,
        id: &str,
        disk_free: Option<u64>,
    ) -> Result<(), DownloadError> {
        let model = catalog()
            .iter()
            .find(|m| m.id == id)
            .ok_or(DownloadError::UnknownModel)?;
        let mut entries = self.lock();
        if entries.get(id).is_some_and(|e| e.task.is_some()) {
            return Err(DownloadError::AlreadyRunning);
        }
        // Space that other running downloads are still going to use.
        let reserved: u64 = entries
            .values()
            .filter(|e| e.task.is_some())
            .map(|e| {
                e.download
                    .total_bytes
                    .saturating_sub(e.download.completed_bytes)
            })
            .sum();
        let needed = model.size_bytes + DISK_RESERVE;
        if let Some(free) = disk_free.map(|free| free.saturating_sub(reserved)) {
            if free < needed {
                return Err(DownloadError::DiskFull { needed, free });
            }
        }
        let id = id.to_string();
        let shared = self.entries.clone();
        let task_id = id.clone();
        // The task needs the lock held here to record anything, so its entry
        // always exists first.
        let task = tokio::spawn(async move {
            let result = run(provider, &task_id, &shared).await;
            let mut entries = shared.lock().unwrap_or_else(|e| e.into_inner());
            // No task means it was cancelled at the last moment.
            if let Some(entry) = entries.get_mut(&task_id).filter(|e| e.task.is_some()) {
                entry.task = None;
                match result {
                    Ok(()) => {
                        entry.download.status = DownloadStatus::Done;
                        entry.download.completed_bytes = entry.download.total_bytes;
                    }
                    Err(error) => {
                        entry.download.status = DownloadStatus::Failed;
                        entry.download.error = Some(error);
                    }
                }
            }
        });
        entries.insert(
            id.clone(),
            Entry {
                download: Download {
                    model: id,
                    status: DownloadStatus::Downloading,
                    completed_bytes: 0,
                    total_bytes: model.size_bytes,
                    error: None,
                },
                task: Some(task),
            },
        );
        Ok(())
    }

    /// Closing the connection makes Ollama stop. It keeps the partial file, so
    /// a later download continues from there.
    pub fn cancel(&self, id: &str) -> bool {
        let mut entries = self.lock();
        let Some(entry) = entries.get_mut(id) else {
            return false;
        };
        let Some(task) = entry.task.take() else {
            return false;
        };
        task.abort();
        entry.download.status = DownloadStatus::Cancelled;
        true
    }
}

async fn run(
    provider: Arc<dyn ModelProvider>,
    id: &str,
    entries: &Mutex<BTreeMap<String, Entry>>,
) -> Result<(), String> {
    let mut stream = provider.pull_model(id).await.map_err(|e| e.to_string())?;
    // Progress comes per file; a model is made of several.
    let mut files: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    loop {
        let update = tokio::time::timeout(STALL_TIMEOUT, stream.next())
            .await
            .map_err(|_| "Ollama stopped responding".to_string())?
            .ok_or("Ollama closed the connection before the download finished")?
            .map_err(|e| e.to_string())?;
        if update.status == "success" {
            return Ok(());
        }
        let in_file = update.digest.is_some();
        if let Some(digest) = update.digest {
            files.insert(digest, (update.completed, update.total));
        }
        let completed: u64 = files.values().map(|(c, _)| c).sum();
        let total: u64 = files.values().map(|(_, t)| t).sum();
        let mut entries = entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries.get_mut(id) {
            let download = &mut entry.download;
            download.total_bytes = download.total_bytes.max(total);
            download.completed_bytes = completed;
            download.status = if !in_file && total > 0 {
                DownloadStatus::Finishing
            } else {
                DownloadStatus::Downloading
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, routing::post, Router};
    use nova_models::ollama::OllamaProvider;

    /// A stand-in for Ollama that answers `/api/pull` with fixed lines and
    /// then either ends or stays open.
    async fn fake(lines: &'static str, stay_open: bool) -> Arc<dyn ModelProvider> {
        let app = Router::new().route(
            "/api/pull",
            post(move || async move {
                let first = futures_util::stream::iter([Ok::<_, std::io::Error>(lines)]);
                if stay_open {
                    Body::from_stream(first.chain(futures_util::stream::pending()))
                } else {
                    Body::from_stream(first)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Arc::new(OllamaProvider::try_new(Some(url)).unwrap())
    }

    async fn wait_for(downloads: &Downloads, check: impl Fn(&Download) -> bool) -> Download {
        for _ in 0..200 {
            if let Some(d) = downloads.list().into_iter().find(|d| check(d)) {
                return d;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("download never got there: {:?}", downloads.list());
    }

    #[test]
    fn the_catalog_is_consistent() {
        let mut names = std::collections::HashSet::new();
        for model in catalog() {
            for name in std::iter::once(&model.id).chain(&model.aliases) {
                assert!(name.contains(':'), "{name} needs a tag");
                assert!(names.insert(name.clone()), "{name} is listed twice");
            }
            assert!(model.size_bytes > 50_000_000);
            assert!(model.id.starts_with(&format!("{}:", model.family)));
            assert!(!model.family_name.is_empty() && !model.maker.is_empty());
            assert!(!model.uses.is_empty() && !model.about.is_empty());
            for used in &model.uses {
                assert!(["chat", "coding", "reasoning", "images", "files"].contains(&used.as_str()));
            }
        }
        assert!(catalog().len() > 300);
        // Hand-picked models come first and keep their place.
        let picks = catalog().iter().take_while(|m| m.pick).count();
        assert_eq!(picks, catalog().iter().filter(|m| m.pick).count());
        assert_eq!(
            catalog()
                .iter()
                .find(|m| m.id == "llama3.1:8b")
                .map(|m| m.name.as_str()),
            Some("Llama 3.1 8B")
        );
        let gemma = catalog().iter().find(|m| m.id == "gemma4:e4b").unwrap();
        assert_eq!(
            gemma.installed_as(&["gemma4:latest".into()]),
            Some("gemma4:latest")
        );
        assert_eq!(gemma.installed_as(&["gemma4:12b".into()]), None);
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_older("0.9.0", "0.40.25"));
        assert!(is_older("0.40.21-rc1", "0.40.25"));
        assert!(!is_older("0.40.25", "0.40.25"));
        assert!(!is_older("0.0.0", "0.40.25"));
        assert!(!is_older("custom", "0.40.25"));
    }

    #[tokio::test]
    async fn a_download_finishes_or_reports_why_not() {
        let downloads = Downloads::default();
        let ok = fake(
            "{\"status\":\"pulling manifest\"}\n{\"status\":\"pulling a\",\"digest\":\"a\",\"total\":10,\"completed\":10}\n{\"status\":\"success\"}\n",
            false,
        )
        .await;
        downloads.start(ok.clone(), "lfm3:1.7b", None).unwrap();
        let done = wait_for(&downloads, |d| d.status == DownloadStatus::Done).await;
        assert_eq!(done.completed_bytes, done.total_bytes);

        let bad = fake(
            "{\"error\":\"requires a newer version of Ollama\"}\n",
            false,
        )
        .await;
        downloads.start(bad, "lfm3:1.7b", None).unwrap();
        let failed = wait_for(&downloads, |d| d.status == DownloadStatus::Failed).await;
        assert!(failed.error.unwrap().contains("newer version"));

        // Ending without "success" is a failure too.
        let cut = fake("{\"status\":\"pulling manifest\"}\n", false).await;
        downloads.start(cut, "gemma4:e2b", None).unwrap();
        wait_for(&downloads, |d| {
            d.model == "gemma4:e2b" && d.status == DownloadStatus::Failed
        })
        .await;

        assert_eq!(
            downloads.start(ok.clone(), "evil/model:latest", None),
            Err(DownloadError::UnknownModel)
        );
        assert!(matches!(
            downloads.start(ok, "lfm3:1.7b", Some(2_500_000_000)),
            Err(DownloadError::DiskFull { .. })
        ));
    }

    #[tokio::test]
    async fn a_download_shows_progress_and_can_be_cancelled() {
        let downloads = Downloads::default();
        let slow = fake(
            "{\"status\":\"pulling a\",\"digest\":\"a\",\"total\":100,\"completed\":40}\n",
            true,
        )
        .await;
        downloads.start(slow.clone(), "lfm3:1.7b", None).unwrap();
        wait_for(&downloads, |d| d.completed_bytes == 40).await;
        assert_eq!(
            downloads.start(slow.clone(), "lfm3:1.7b", None),
            Err(DownloadError::AlreadyRunning)
        );
        assert!(downloads.cancel("lfm3:1.7b"));
        assert!(!downloads.cancel("lfm3:1.7b"));
        assert_eq!(downloads.list()[0].status, DownloadStatus::Cancelled);
        downloads.start(slow, "lfm3:1.7b", None).unwrap();
    }
}
