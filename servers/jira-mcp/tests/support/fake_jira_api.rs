use std::future::Future;
use std::sync::{Arc, Mutex};

use jira_mcp::domain::error::JiraError;
use jira_mcp::domain::models::{
    Credential, IssueKey, IssueQuery, NewIssue, NewWorklog, SearchQuery, Text, UserRef,
};
use jira_mcp::domain::ports::JiraApi;
use serde_json::Value;

/// Một lời gọi port đã nhận: method + credential + issue key (nếu có).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedCall {
    pub method: String,
    pub credential: String,
    pub issue_key: Option<String>,
    pub fields: Option<Value>,
}

#[derive(Default)]
struct State {
    calls: Vec<RecordedCall>,
    error: Option<JiraError>,
}

/// Fake `JiraApi`: ghi lại mọi lời gọi và credential nhận được; trả lỗi cấu hình sẵn nếu có.
#[derive(Clone, Default)]
pub struct FakeJiraApi {
    state: Arc<Mutex<State>>,
}

impl FakeJiraApi {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fake luôn trả `error` cho mọi lời gọi.
    pub fn failing(error: JiraError) -> Self {
        let fake = Self::default();
        fake.lock().error = Some(error);
        fake
    }

    pub fn calls(&self) -> Vec<RecordedCall> {
        self.lock().calls.clone()
    }

    pub fn call_count(&self) -> usize {
        self.lock().calls.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("fake mutex not poisoned")
    }

    fn record(
        &self,
        method: &str,
        cred: &Credential,
        issue_key: Option<&str>,
        fields: Option<&serde_json::Map<String, Value>>,
    ) -> Result<Value, JiraError> {
        let mut state = self.lock();
        state.calls.push(RecordedCall {
            method: method.to_owned(),
            credential: cred.expose().to_owned(),
            issue_key: issue_key.map(str::to_owned),
            fields: fields.map(|f| Value::Object(f.clone())),
        });
        match &state.error {
            Some(e) => Err(e.clone()),
            None => Ok(serde_json::json!({ "ok": true, "method": method })),
        }
    }
}

impl JiraApi for FakeJiraApi {
    fn search(
        &self,
        cred: &Credential,
        _q: &SearchQuery,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("search", cred, None, None);
        async move { r }
    }

    fn get_issue(
        &self,
        cred: &Credential,
        q: &IssueQuery,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("get_issue", cred, Some(q.key.as_str()), None);
        async move { r }
    }

    fn get_transitions(
        &self,
        cred: &Credential,
        key: &IssueKey,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("get_transitions", cred, Some(key.as_str()), None);
        async move { r }
    }

    fn get_user_profile(
        &self,
        cred: &Credential,
        _who: &UserRef,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("get_user_profile", cred, None, None);
        async move { r }
    }

    fn add_comment(
        &self,
        cred: &Credential,
        key: &IssueKey,
        _body: &Text,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("add_comment", cred, Some(key.as_str()), None);
        async move { r }
    }

    fn add_worklog(
        &self,
        cred: &Credential,
        key: &IssueKey,
        _worklog: &NewWorklog,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("add_worklog", cred, Some(key.as_str()), None);
        async move { r }
    }

    fn transition_issue(
        &self,
        cred: &Credential,
        key: &IssueKey,
        _transition: &str,
        fields: Option<&serde_json::Map<String, Value>>,
        _comment: Option<&Text>,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("transition_issue", cred, Some(key.as_str()), fields);
        async move { r }
    }

    fn create_issue(
        &self,
        cred: &Credential,
        issue: &NewIssue,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("create_issue", cred, None, None);
        let project = issue.project.as_str();
        async move {
            r.map(|mut v| {
                v["project"] = Value::from(project);
                v
            })
        }
    }

    fn update_issue(
        &self,
        cred: &Credential,
        key: &IssueKey,
        _fields: &serde_json::Map<String, Value>,
        _comment: Option<&Text>,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let r = self.record("update_issue", cred, Some(key.as_str()), None);
        async move { r }
    }
}
