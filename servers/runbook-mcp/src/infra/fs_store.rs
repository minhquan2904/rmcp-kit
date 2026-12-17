use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::Context;
use std::os::unix::fs::MetadataExt;

use crate::domain::error::RunbookError;
use crate::domain::models::{
    Limit, Query, Runbook, RunbookId, RunbookSummary, SearchHit, headings_of, line_hits,
    matches_filter, section, title_of,
};
use crate::domain::ports::RunbookStore;

// > tran -> too_large, khong mo file
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_DEPTH: usize = 8;
// vuot -> bo phan con lai + log warn
const MAX_FILES: usize = 2000;
// tong byte doc moi lan search
const SEARCH_BUDGET_BYTES: u64 = 8 * 1024 * 1024;

/// Adapter chuan: chi phuc vu file da walk trong RUNBOOK_ROOT, khong mo duong ra ngoai.
pub struct FsStore {
    root: PathBuf,
}

impl FsStore {
    pub fn from_env() -> anyhow::Result<Self> {
        let raw = std::env::var("RUNBOOK_ROOT").with_context(|| "RUNBOOK_ROOT is not set")?;
        Self::from_root_raw(Path::new(&raw))
    }

    /// Ban dung cho test, cung luat voi `from_env`.
    pub fn new(root: impl AsRef<Path>) -> anyhow::Result<Self> {
        Self::from_root_raw(root.as_ref())
    }

    fn from_root_raw(root: &Path) -> anyhow::Result<Self> {
        let canonical = root
            .canonicalize()
            .with_context(|| "RUNBOOK_ROOT does not exist or is not accessible")?;
        let store = Self { root: canonical };
        let files = store.walk()?;
        if files.is_empty() {
            anyhow::bail!(
                "no .md files under RUNBOOK_ROOT at {}",
                store.root.display()
            );
        }
        Ok(store)
    }

    fn walk(&self) -> anyhow::Result<BTreeMap<RunbookId, (PathBuf, u64)>> {
        let mut map: BTreeMap<RunbookId, (PathBuf, u64)> = BTreeMap::new();
        let entries = walkdir::WalkDir::new(&self.root)
            .follow_links(false)
            .max_depth(MAX_DEPTH)
            .into_iter()
            // Cat ca nhanh thu muc cham (.git, .secrets): khong di vao. depth 0 la root, luon giu.
            .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'));
        for entry in entries {
            // Mot thu muc khong doc duoc khong lam sap ca store.
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    tracing::warn!(error = %e, "walk entry skipped");
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().to_string();
            let ft = entry.file_type();
            if !ft.is_file() || ft.is_symlink() {
                continue;
            }
            if !name.ends_with(".md") {
                continue;
            }
            let path = entry.path();
            let meta = entry.metadata().context("stat error")?;
            if meta.nlink() > 1 {
                tracing::warn!("skipping hardlinked file");
                continue;
            }
            let rel = path.strip_prefix(&self.root).context("path outside root")?;
            let id_str = rel.to_string_lossy().to_string();
            let Ok(id) = RunbookId::parse(&id_str) else {
                continue;
            };
            if map.len() >= MAX_FILES {
                tracing::warn!(max = MAX_FILES, "file count limit reached, rest skipped");
                break;
            }
            map.insert(id, (path.to_path_buf(), meta.len()));
        }
        Ok(map)
    }
}

impl RunbookStore for FsStore {
    async fn list(&self, filter: Option<&str>) -> Result<Vec<RunbookSummary>, RunbookError> {
        let files = self.walk().map_err(|e| {
            tracing::warn!(error = %e, "walk failed");
            RunbookError::Io
        })?;
        let filter = filter.map(str::to_lowercase);
        let mut out = Vec::new();
        for (id, (path, bytes)) in &files {
            let title = read_title(id, path, *bytes)?;
            if !matches_filter(filter.as_deref(), id, &title) {
                continue;
            }
            out.push(RunbookSummary {
                id: id.clone(),
                title,
                bytes: *bytes,
            });
        }
        Ok(out)
    }

    async fn get(&self, id: &RunbookId, sec: Option<&str>) -> Result<Runbook, RunbookError> {
        let files = self.walk().map_err(|e| {
            tracing::warn!(error = %e, "walk failed");
            RunbookError::Io
        })?;
        // khong dung Path::join(root, id): chi mo duong da walk
        let (path, bytes) = files.get(id).ok_or(RunbookError::NotFound)?;
        if *bytes > MAX_FILE_BYTES {
            return Err(RunbookError::TooLarge);
        }
        let body = std::fs::read_to_string(path).map_err(|e| {
            tracing::warn!(error = %e, "read failed");
            RunbookError::Io
        })?;
        let title = title_of(id, &body);
        let headings = headings_of(&body);
        let body = match sec {
            None => body,
            Some(name) => section(&body, name).ok_or(RunbookError::SectionNotFound)?,
        };
        Ok(Runbook {
            id: id.clone(),
            title,
            body,
            headings,
        })
    }

    async fn search(&self, query: &Query, limit: Limit) -> Result<Vec<SearchHit>, RunbookError> {
        let files = self.walk().map_err(|e| {
            tracing::warn!(error = %e, "walk failed");
            RunbookError::Io
        })?;
        let q = query.as_str().to_lowercase();
        let mut out: Vec<SearchHit> = Vec::new();
        let mut read_total: u64 = 0;
        for (id, (path, bytes)) in &files {
            if *bytes > MAX_FILE_BYTES {
                continue;
            }
            if read_total + *bytes > SEARCH_BUDGET_BYTES {
                break;
            }
            read_total += *bytes;
            let body = match std::fs::read_to_string(path) {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!(error = %e, "read failed");
                    continue;
                }
            };
            let max = limit.get() as usize;
            out.extend(line_hits(id, &body, &q).take(max - out.len()));
            if out.len() >= max {
                return Ok(out);
            }
        }
        Ok(out)
    }
}

/// Title cho list: file qua tran -> ten file (khong mo file); con lai doc toi da 4 KiB dau.
fn read_title(id: &RunbookId, path: &Path, bytes: u64) -> Result<String, RunbookError> {
    if bytes > MAX_FILE_BYTES {
        let name = id.as_str().rsplit('/').next().unwrap_or("");
        return Ok(name.strip_suffix(".md").unwrap_or(name).to_string());
    }
    let mut buf = [0u8; 4096];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut buf))
        .map_err(|e| {
            tracing::warn!(error = %e, "read failed");
            RunbookError::Io
        })?;
    Ok(title_of(id, &String::from_utf8_lossy(&buf[..n])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn root_named_with_dot_still_walked() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join(".rb");
        std::fs::create_dir_all(root.join("a"))?;
        std::fs::write(root.join("a/x-runbook.md"), "# X\n")?;
        let ids: Vec<String> = FsStore::new(&root)?
            .list(None)
            .await
            .map_err(|e| anyhow::anyhow!("{e:?}"))?
            .into_iter()
            .map(|s| s.id.as_str().to_string())
            .collect();
        assert_eq!(ids, vec!["a/x-runbook.md"]);
        Ok(())
    }
}
