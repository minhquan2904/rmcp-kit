use std::future::Future;

use crate::domain::error::JiraError;
use crate::domain::models::{
    Credential, IssueKey, IssueQuery, NewIssue, NewWorklog, SearchQuery, Text, UserRef,
};
use serde_json::{Map, Value};

/// Port: Jira REST v2. Mọi hàm nhận credential của user gọi; adapter không giữ credential nào.
/// Kết quả là JSON gọn (chỉ field cần), adapter đã cắt ≤ 200 KiB (`"truncated": true`).
pub trait JiraApi: Send + Sync + 'static {
    fn search(
        &self,
        cred: &Credential,
        q: &SearchQuery,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    fn get_issue(
        &self,
        cred: &Credential,
        q: &IssueQuery,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    fn get_transitions(
        &self,
        cred: &Credential,
        key: &IssueKey,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    fn get_user_profile(
        &self,
        cred: &Credential,
        who: &UserRef,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    fn add_comment(
        &self,
        cred: &Credential,
        key: &IssueKey,
        body: &Text,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    fn add_worklog(
        &self,
        cred: &Credential,
        key: &IssueKey,
        worklog: &NewWorklog,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    /// `transition`: id, hoặc tên (không phân biệt hoa thường) tra qua `get_transitions`.
    /// `fields`: field trên transition screen (vd `resolution`); không được chứa `transition`/`update`.
    fn transition_issue(
        &self,
        cred: &Credential,
        key: &IssueKey,
        transition: &str,
        fields: Option<&Map<String, Value>>,
        comment: Option<&Text>,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    fn create_issue(
        &self,
        cred: &Credential,
        issue: &NewIssue,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
    fn update_issue(
        &self,
        cred: &Credential,
        key: &IssueKey,
        fields: &Map<String, Value>,
        comment: Option<&Text>,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send;
}
