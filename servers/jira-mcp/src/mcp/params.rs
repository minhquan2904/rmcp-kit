//! Tham số tool (schema cho LLM). Mọi struct `deny_unknown_fields`, mọi field có doc → schema description.
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchParams {
    /// JQL query, e.g. `project = PROJ AND status = "In Progress" ORDER BY updated DESC`.
    pub jql: String,
    /// Comma-separated issue fields to return, e.g. `summary,status,assignee`. Omit for the server default.
    pub fields: Option<String>,
    /// Max issues to return (1-50).
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Index of the first issue to return (0-based).
    #[serde(default = "default_start_at")]
    pub start_at: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetIssueParams {
    /// Issue key, e.g. `PROJ-123`.
    pub issue_key: String,
    /// Comma-separated issue fields to return. Omit for every field Jira returns by default.
    pub fields: Option<String>,
    /// Max comments to include (0-100).
    #[serde(default = "default_comment_limit")]
    pub comment_limit: u32,
    /// Comma-separated expansions, e.g. `renderedFields,transitions`.
    pub expand: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueKeyParams {
    /// Issue key, e.g. `PROJ-123`.
    pub issue_key: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserProfileParams {
    /// `me` for the caller's own profile, otherwise a Jira username (1-255 chars).
    pub user_identifier: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddCommentParams {
    /// Issue key, e.g. `PROJ-123`.
    pub issue_key: String,
    /// Comment body in Jira wiki markup.
    pub comment: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddWorklogParams {
    /// Issue key, e.g. `PROJ-123`.
    pub issue_key: String,
    /// Time spent in Jira duration syntax, e.g. `1h 30m`, `2d`, `45m`.
    pub time_spent: String,
    /// Optional start time `2026-12-03T09:00:00.000+0700`; empty = now.
    pub started: Option<String>,
    /// Optional worklog comment in Jira wiki markup.
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FieldsArg {
    Object(Map<String, Value>),
    Json(String),
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransitionIssueParams {
    /// Issue key, e.g. `PROJ-123`.
    pub issue_key: String,
    /// Transition id (e.g. `31`) or name (e.g. `Done`, case-insensitive).
    pub transition_id: String,
    /// Optional Jira fields to set during the transition, e.g. `{"resolution": {"name": "Done"}}`. Accepts an object or a JSON string of an object. Some transitions require fields (call jira_get_transitions to see `required`).
    pub fields: Option<FieldsArg>,
    /// Optional comment in Jira wiki markup added with the transition.
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateIssueParams {
    /// Project key, e.g. `PROJ`.
    pub project_key: String,
    /// Issue summary (title) in Jira wiki markup.
    pub summary: String,
    /// Issue type name, e.g. `Bug`, `Task`, `Story`.
    pub issue_type: String,
    /// Description in Jira wiki markup.
    pub description: Option<String>,
    /// Assignee username or account id.
    pub assignee: Option<String>,
    /// Extra Jira `fields` merged into the create payload, e.g. `{"priority": {"name": "High"}}`.
    pub additional_fields: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateIssueParams {
    /// Issue key, e.g. `PROJ-123`.
    pub issue_key: String,
    /// Jira `fields` object to update, e.g. `{"summary": "New title"}`.
    pub fields: Map<String, Value>,
    /// Optional comment in Jira wiki markup added with the update.
    pub comment: Option<String>,
}

fn default_limit() -> u32 {
    10
}

fn default_start_at() -> u32 {
    0
}

fn default_comment_limit() -> u32 {
    10
}
