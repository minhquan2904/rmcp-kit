//! Newtype đầu vào, validate một lần ở biên. Constructor trả `InputError`.
use crate::domain::error::InputError;
use std::sync::LazyLock;

fn re(p: &str) -> regex::Regex {
    regex::Regex::new(p).unwrap_or_else(|e| panic!("regex tinh sai: {e}"))
}
static ISSUE_KEY: LazyLock<regex::Regex> = LazyLock::new(|| re(r"^[A-Z][A-Z0-9_]+-\d+$"));
static PROJECT_KEY: LazyLock<regex::Regex> = LazyLock::new(|| re(r"^[A-Z][A-Z0-9_]+$"));
static TIME_SPENT: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"^(\d+(\.\d+)?[wdhm])(\s+\d+(\.\d+)?[wdhm])*$"));
static STARTED: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}[+-]\d{4}$"));

const fn err(field: &'static str, reason: &'static str) -> InputError {
    InputError { field, reason }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueKey(String);
impl IssueKey {
    pub fn parse(s: &str) -> Result<Self, InputError> {
        if ISSUE_KEY.is_match(s) {
            Ok(Self(s.to_owned()))
        } else {
            Err(err("issue_key", "must look like PROJ-123"))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectKey(String);
impl ProjectKey {
    pub fn parse(s: &str) -> Result<Self, InputError> {
        if PROJECT_KEY.is_match(s) {
            Ok(Self(s.to_owned()))
        } else {
            Err(err("project_key", "must look like PROJ"))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jql(String);
impl Jql {
    pub fn parse(s: &str) -> Result<Self, InputError> {
        let t = s.trim();
        match t.chars().count() {
            0 => Err(err("jql", "must not be empty")),
            1..=2000 => Ok(Self(t.to_owned())),
            _ => Err(err("jql", "at most 2000 characters")),
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Số issue mỗi trang: 1–50, mặc định 10.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit(u32);
impl Limit {
    pub fn parse(v: Option<u32>) -> Result<Self, InputError> {
        match v.unwrap_or(10) {
            n @ 1..=50 => Ok(Self(n)),
            _ => Err(err("limit", "must be 1-50")),
        }
    }
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Số comment kèm issue: 0–100, mặc định 10.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentLimit(u32);
impl CommentLimit {
    pub fn parse(v: Option<u32>) -> Result<Self, InputError> {
        match v.unwrap_or(10) {
            n @ 0..=100 => Ok(Self(n)),
            _ => Err(err("comment_limit", "must be 0-100")),
        }
    }
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Văn bản gửi Jira (comment, description, summary): không rỗng, ≤ 32 KiB. Gửi nguyên văn (wiki markup).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text(String);
impl Text {
    pub fn parse(field: &'static str, s: &str) -> Result<Self, InputError> {
        if s.trim().is_empty() {
            return Err(err(field, "must not be empty"));
        }
        if s.len() > 32 * 1024 {
            return Err(err(field, "at most 32 KiB"));
        }
        Ok(Self(s.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Thời gian log theo cú pháp Jira: `1h 30m`, `2d`, `0.5h` (w/d/h/m), ≤ 32 ký tự.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeSpent(String);
impl TimeSpent {
    pub fn parse(s: &str) -> Result<Self, InputError> {
        let s = s.trim();
        if s.len() <= 32 && TIME_SPENT.is_match(s) {
            Ok(Self(s.to_owned()))
        } else {
            Err(err(
                "time_spent",
                "must look like 1h 30m (units w, d, h, m)",
            ))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Thời điểm bắt đầu theo định dạng Jira REST v2: `2026-12-03T09:00:00.000+0700`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started(String);
impl Started {
    pub fn parse(s: &str) -> Result<Self, InputError> {
        if STARTED.is_match(s) {
            Ok(Self(s.to_owned()))
        } else {
            Err(err(
                "started",
                "must look like 2026-12-03T09:00:00.000+0700",
            ))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Một worklog mới; `started` trống thì Jira lấy thời điểm hiện tại.
#[derive(Clone, Debug)]
pub struct NewWorklog {
    pub time_spent: TimeSpent,
    pub started: Option<Started>,
    pub comment: Option<Text>,
}

/// Credential của user (Jira PAT). `Debug` che giá trị. Không lưu trong adapter: truyền theo từng lời gọi.
#[derive(Clone)]
pub struct Credential(String);
impl Credential {
    pub fn new(s: &str) -> Self {
        Self(s.to_owned())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credential(***)")
    }
}

/// `jira_search`.
#[derive(Clone, Debug)]
pub struct SearchQuery {
    pub jql: Jql,
    /// None → `summary,status,assignee,priority,issuetype,updated`.
    pub fields: Option<Vec<String>>,
    pub limit: Limit,
    pub start_at: u32,
}

/// `jira_get_issue`.
#[derive(Clone, Debug)]
pub struct IssueQuery {
    pub key: IssueKey,
    /// None → mọi field Jira trả mặc định.
    pub fields: Option<Vec<String>>,
    pub comment_limit: CommentLimit,
    pub expand: Option<String>,
}

/// `jira_get_user_profile`: `Me` → `/myself`, `Username` → `/user?username=`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserRef {
    Me,
    Username(String),
}
impl UserRef {
    pub fn parse(s: &str) -> Result<Self, InputError> {
        let t = s.trim();
        if t.is_empty() || t.len() > 255 {
            return Err(err(
                "user_identifier",
                "must be 'me' or a username (1-255 chars)",
            ));
        }
        if t.eq_ignore_ascii_case("me") {
            return Ok(Self::Me);
        }
        Ok(Self::Username(t.to_owned()))
    }
}

/// `jira_create_issue`.
#[derive(Clone, Debug)]
pub struct NewIssue {
    pub project: ProjectKey,
    pub summary: Text,
    pub issue_type: String,
    pub description: Option<Text>,
    pub assignee: Option<String>,
    /// Gộp vào `fields` của Jira; không được ghi đè project/summary/issuetype.
    pub additional_fields: serde_json::Map<String, serde_json::Value>,
}
