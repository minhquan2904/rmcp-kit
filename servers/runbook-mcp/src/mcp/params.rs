use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {
    /// Case-insensitive substring of id or title.
    pub filter: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetParams {
    /// Runbook id exactly as returned by list_runbooks or search_runbooks.
    pub id: String,
    /// Heading text to return only that section (case-insensitive).
    pub section: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchParams {
    /// 1-200 characters, case-insensitive, matched per line.
    pub query: String,
    /// Max hits, 1-50, default 10.
    pub limit: Option<u32>,
}
