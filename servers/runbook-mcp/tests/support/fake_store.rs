use runbook_mcp::domain::error::RunbookError;
use runbook_mcp::domain::models::{
    Limit, Query, Runbook, RunbookId, RunbookSummary, SearchHit, headings_of, line_hits,
    matches_filter, section, title_of,
};
use runbook_mcp::domain::ports::RunbookStore;
use std::collections::BTreeMap;

use crate::support::SEED;

pub struct FakeStore {
    data: BTreeMap<RunbookId, String>,
}

impl FakeStore {
    pub fn seeded() -> Self {
        let mut data = BTreeMap::new();
        for (id, body) in SEED {
            data.insert(
                RunbookId::parse(id).expect("seed id must be valid"),
                body.to_string(),
            );
        }
        Self { data }
    }
}

impl RunbookStore for FakeStore {
    async fn list(&self, filter: Option<&str>) -> Result<Vec<RunbookSummary>, RunbookError> {
        let filter = filter.map(str::to_lowercase);
        let mut out = Vec::new();
        for (id, body) in &self.data {
            let title = title_of(id, body);
            if !matches_filter(filter.as_deref(), id, &title) {
                continue;
            }
            out.push(RunbookSummary {
                id: id.clone(),
                title,
                bytes: body.len() as u64,
            });
        }
        Ok(out)
    }

    async fn get(&self, id: &RunbookId, sec: Option<&str>) -> Result<Runbook, RunbookError> {
        let body = self.data.get(id).ok_or(RunbookError::NotFound)?.clone();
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
        let q = query.as_str().to_lowercase();
        let mut out = Vec::new();
        for (id, body) in &self.data {
            let max = limit.get() as usize;
            out.extend(line_hits(id, body, &q).take(max - out.len()));
            if out.len() >= max {
                return Ok(out);
            }
        }
        Ok(out)
    }
}
