use std::future::Future;

use crate::domain::error::RunbookError;
use crate::domain::models::{Limit, Query, Runbook, RunbookId, RunbookSummary, SearchHit};

/// Future must be Send: handlers run on a multi-thread runtime.
pub trait RunbookStore: Send + Sync + 'static {
    fn list(
        &self,
        filter: Option<&str>,
    ) -> impl Future<Output = Result<Vec<RunbookSummary>, RunbookError>> + Send;
    fn get(
        &self,
        id: &RunbookId,
        section: Option<&str>,
    ) -> impl Future<Output = Result<Runbook, RunbookError>> + Send;
    fn search(
        &self,
        query: &Query,
        limit: Limit,
    ) -> impl Future<Output = Result<Vec<SearchHit>, RunbookError>> + Send;
}
