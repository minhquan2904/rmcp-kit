//! Adapter HTTP tới Jira (worker jira-http).
//!
//! Chỉ nơi này nói HTTP. Credential truyền theo từng lời gọi, không lưu trong struct,
//! không log. Path dựng bằng `Url::path_segments_mut`, query bằng `query_pairs_mut`.
use std::future::Future;
use std::time::Duration;

use anyhow::Context;
use reqwest::Method;
use reqwest::header::HeaderValue;
use serde_json::{Map, Value, json};

use crate::domain::error::JiraError;
use crate::domain::models::{
    CommentLimit, Credential, IssueKey, IssueQuery, NewIssue, NewWorklog, SearchQuery, Text,
    UserRef,
};
use crate::domain::ports::JiraApi;

const TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Body Jira tối đa đọc được.
const MAX_BODY: usize = 2 * 1024 * 1024;
/// Kết quả JSON trả ra tối đa.
const MAX_OUTPUT: usize = 200 * 1024;
const DEFAULT_FIELDS: &str = "summary,status,assignee,priority,issuetype,updated";
const FALLBACK_REJECT: &str = "jira rejected the request";
const RESERVED_FIELDS: [&str; 3] = ["project", "summary", "issuetype"];

#[derive(Clone)]
pub struct HttpJira {
    client: reqwest::Client,
    base: reqwest::Url,
}

impl HttpJira {
    /// Caller đã validate `base` (scheme/host). Proxy chỉ lấy từ `https_proxy`,
    /// không bao giờ đọc proxy từ env.
    pub fn new(base: reqwest::Url, https_proxy: Option<&str>) -> anyhow::Result<Self> {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .user_agent("jira-mcp");
        builder = match https_proxy.map(str::trim).filter(|p| !p.is_empty()) {
            Some(proxy) => builder.proxy(reqwest::Proxy::all(proxy).context("invalid proxy")?),
            None => builder.no_proxy(),
        };
        let client = builder.build()?;
        Ok(Self { client, base })
    }

    /// URL từ base: push từng segment (đã encode), rồi query pairs.
    fn endpoint(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<reqwest::Url, JiraError> {
        let mut url = self.base.clone();
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|()| JiraError::Unavailable)?;
            for segment in segments {
                path.push(segment);
            }
        }
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (name, value) in query {
                pairs.append_pair(name, value);
            }
        }
        Ok(url)
    }

    /// Một request duy nhất đi qua đây. Chỉ đọc body cho 2xx và 400.
    async fn send(
        &self,
        cred: &Credential,
        method: Method,
        url: reqwest::Url,
        body: Option<&Value>,
    ) -> Result<(u16, Vec<u8>), JiraError> {
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", cred.expose()))
            .map_err(|_| JiraError::Unauthorized)?;
        auth.set_sensitive(true);
        let req = self
            .client
            .request(method, url)
            .header(reqwest::header::AUTHORIZATION, auth);
        let req = match body {
            Some(payload) => req.json(payload),
            None => req,
        };
        let resp = req.send().await.map_err(|e| {
            tracing::debug!(
                timeout = e.is_timeout(),
                connect = e.is_connect(),
                "jira request failed"
            );
            JiraError::Unavailable
        })?;
        let status = resp.status().as_u16();
        tracing::debug!(status, path = resp.url().path(), "jira response");
        match status {
            200..=299 => Ok((status, read_body(resp).await?)),
            400 => Err(rejected(&read_body(resp).await?)),
            401 => Err(JiraError::Unauthorized),
            403 => Err(JiraError::Forbidden),
            404 => Err(JiraError::NotFound),
            _ => Err(JiraError::Unavailable),
        }
    }

    /// POST comment, trả JSON Jira (hoặc `{"ok":true}` với 204).
    async fn post_comment(
        &self,
        cred: &Credential,
        key: &str,
        text: &str,
    ) -> Result<Value, JiraError> {
        let url = self.endpoint(&["rest", "api", "2", "issue", key, "comment"], &[])?;
        let payload = json!({ "body": text });
        let (status, body) = self.send(cred, Method::POST, url, Some(&payload)).await?;
        decode(status, &body)
    }

    /// Danh sách transition gọn: `[{id, name, to, fields}]`.
    async fn transitions_list(
        &self,
        cred: &Credential,
        key: &str,
    ) -> Result<Vec<Value>, JiraError> {
        let url = self.endpoint(
            &["rest", "api", "2", "issue", key, "transitions"],
            &[("expand", "transitions.fields".to_owned())],
        )?;
        let (status, body) = self.send(cred, Method::GET, url, None).await?;
        let v = decode(status, &body)?;
        let list = v
            .get("transitions")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        Ok(list.iter().map(compact_transition).collect())
    }

    /// N comment mới nhất (orderBy=-created) của issue.
    async fn comments(
        &self,
        cred: &Credential,
        key: &str,
        limit: CommentLimit,
    ) -> Result<Value, JiraError> {
        let url = self.endpoint(
            &["rest", "api", "2", "issue", key, "comment"],
            &[
                ("maxResults", limit.get().to_string()),
                ("orderBy", "-created".to_owned()),
            ],
        )?;
        let (status, body) = self.send(cred, Method::GET, url, None).await?;
        let v = decode(status, &body)?;
        let list = v
            .get("comments")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let comments: Vec<Value> = list
            .iter()
            .map(|c| {
                json!({
                    "author": c.pointer("/author/displayName").cloned().unwrap_or(Value::Null),
                    "created": c.get("created").cloned().unwrap_or(Value::Null),
                    "body": c.get("body").cloned().unwrap_or(Value::Null),
                })
            })
            .collect();
        Ok(Value::Array(comments))
    }
}

impl JiraApi for HttpJira {
    fn search(
        &self,
        cred: &Credential,
        q: &SearchQuery,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let fields = match q.fields.as_deref() {
            Some(f) if !f.is_empty() => f.join(","),
            _ => DEFAULT_FIELDS.to_owned(),
        };
        let url = this.endpoint(
            &["rest", "api", "2", "search"],
            &[
                ("jql", q.jql.as_str().to_owned()),
                ("startAt", q.start_at.to_string()),
                ("maxResults", q.limit.get().to_string()),
                ("fields", fields),
            ],
        );
        async move {
            let url = url?;
            let (status, body) = this.send(cred, Method::GET, url, None).await?;
            let v = decode(status, &body)?;
            let issues: Vec<Value> = v
                .get("issues")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(|issue| {
                    json!({
                        "key": issue.get("key").cloned().unwrap_or(Value::Null),
                        "fields": issue.get("fields").cloned().unwrap_or_else(|| json!({})),
                    })
                })
                .collect();
            let total = v.get("total").and_then(Value::as_u64).unwrap_or(0);
            let start_at = v.get("startAt").and_then(Value::as_u64).unwrap_or(0);
            Ok(capped(json!({
                "total": total,
                "startAt": start_at,
                "issues": issues,
            })))
        }
    }

    fn get_issue(
        &self,
        cred: &Credential,
        q: &IssueQuery,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(f) = q.fields.as_deref().filter(|f| !f.is_empty()) {
            query.push(("fields", f.join(",")));
        }
        if let Some(e) = q.expand.as_deref().filter(|e| !e.is_empty()) {
            query.push(("expand", e.to_owned()));
        }
        let url = this.endpoint(&["rest", "api", "2", "issue", q.key.as_str()], &query);
        async move {
            let url = url?;
            let (status, body) = this.send(cred, Method::GET, url, None).await?;
            let v = decode(status, &body)?;
            let mut out = json!({
                "key": v.get("key").cloned().unwrap_or_else(|| json!(q.key.as_str())),
                "fields": v.get("fields").cloned().unwrap_or_else(|| json!({})),
            });
            copy_expanded(&v, &mut out);
            if q.comment_limit.get() > 0 {
                out["comments"] = this.comments(cred, q.key.as_str(), q.comment_limit).await?;
            }
            Ok(capped(out))
        }
    }

    fn get_transitions(
        &self,
        cred: &Credential,
        key: &IssueKey,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let key = key.as_str().to_owned();
        async move {
            let list = this.transitions_list(cred, &key).await?;
            Ok(capped(Value::Array(list)))
        }
    }

    fn get_user_profile(
        &self,
        cred: &Credential,
        who: &UserRef,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let (segments, query): (&[&str], Vec<(&str, String)>) = match who {
            UserRef::Me => (&["rest", "api", "2", "myself"], Vec::new()),
            UserRef::Username(name) => (
                &["rest", "api", "2", "user"],
                vec![("username", name.clone())],
            ),
        };
        let url = this.endpoint(segments, &query);
        async move {
            let url = url?;
            let (status, body) = this.send(cred, Method::GET, url, None).await?;
            let v = decode(status, &body)?;
            Ok(capped(json!({
                "name": v.get("name").cloned().unwrap_or(Value::Null),
                "displayName": v.get("displayName").cloned().unwrap_or(Value::Null),
                "emailAddress": v.get("emailAddress").cloned().unwrap_or(Value::Null),
                "active": v.get("active").cloned().unwrap_or(Value::Null),
                "timeZone": v.get("timeZone").cloned().unwrap_or(Value::Null),
            })))
        }
    }

    fn add_comment(
        &self,
        cred: &Credential,
        key: &IssueKey,
        body: &Text,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let key = key.as_str().to_owned();
        let text = body.as_str().to_owned();
        async move {
            let v = this.post_comment(cred, &key, &text).await?;
            let out = match v.get("id") {
                Some(id) => json!({ "id": id, "created": v.get("created") }),
                None => json!({ "ok": true }),
            };
            Ok(capped(out))
        }
    }

    fn add_worklog(
        &self,
        cred: &Credential,
        key: &IssueKey,
        worklog: &NewWorklog,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let key = key.as_str().to_owned();
        let mut payload = json!({ "timeSpent": worklog.time_spent.as_str() });
        if let Some(s) = &worklog.started {
            payload["started"] = json!(s.as_str());
        }
        if let Some(c) = &worklog.comment {
            payload["comment"] = json!(c.as_str());
        }
        async move {
            let url = this.endpoint(&["rest", "api", "2", "issue", &key, "worklog"], &[])?;
            let (status, body) = this.send(cred, Method::POST, url, Some(&payload)).await?;
            let v = decode(status, &body)?;
            let out = match v.get("id") {
                Some(id) => json!({
                    "id": id,
                    "timeSpent": v.get("timeSpent"),
                    "timeSpentSeconds": v.get("timeSpentSeconds"),
                    "started": v.get("started"),
                }),
                None => json!({ "ok": true }),
            };
            Ok(capped(out))
        }
    }

    fn transition_issue(
        &self,
        cred: &Credential,
        key: &IssueKey,
        transition: &str,
        fields: Option<&Map<String, Value>>,
        comment: Option<&Text>,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let key = key.as_str().to_owned();
        let requested = transition.to_owned();
        let by_id = !requested.is_empty() && requested.chars().all(|c| c.is_ascii_digit());
        let fields = fields.cloned();
        let comment = comment.map(|c| c.as_str().to_owned());
        async move {
            let forbidden = fields
                .as_ref()
                .is_some_and(|f| f.contains_key("transition") || f.contains_key("update"));
            if forbidden {
                return Err(JiraError::Rejected(
                    "fields must not contain transition or update".to_owned(),
                ));
            }
            let (id, name) = if by_id {
                (Value::String(requested.clone()), Value::Null)
            } else {
                let list = this.transitions_list(cred, &key).await?;
                let found = find_transition(&list, &requested);
                match found {
                    Some(t) => (
                        t.get("id").cloned().unwrap_or(Value::Null),
                        t.get("name").cloned().unwrap_or(Value::Null),
                    ),
                    None => return Err(unknown_transition(&list, &requested)),
                }
            };
            let mut payload = Map::new();
            payload.insert("transition".to_owned(), json!({ "id": id }));
            if let Some(f) = fields.filter(|f| !f.is_empty()) {
                payload.insert("fields".to_owned(), Value::Object(f));
            }
            if let Some(text) = comment {
                payload.insert(
                    "update".to_owned(),
                    json!({ "comment": [{ "add": { "body": text } }] }),
                );
            }
            let url = this.endpoint(&["rest", "api", "2", "issue", &key, "transitions"], &[])?;
            let (status, body) = this
                .send(cred, Method::POST, url, Some(&Value::Object(payload)))
                .await?;
            decode(status, &body)?;
            Ok(capped(json!({
                "ok": true,
                "transition": { "id": id, "name": name },
            })))
        }
    }

    fn create_issue(
        &self,
        cred: &Credential,
        issue: &NewIssue,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let reserved = RESERVED_FIELDS.iter().find(|k| {
            issue
                .additional_fields
                .keys()
                .any(|field| field.as_str() == **k)
        });
        let mut fields = issue.additional_fields.clone();
        fields.insert(
            "project".to_owned(),
            json!({ "key": issue.project.as_str() }),
        );
        fields.insert(
            "summary".to_owned(),
            Value::String(issue.summary.as_str().to_owned()),
        );
        fields.insert("issuetype".to_owned(), json!({ "name": issue.issue_type }));
        if let Some(d) = &issue.description {
            fields.insert(
                "description".to_owned(),
                Value::String(d.as_str().to_owned()),
            );
        }
        if let Some(a) = &issue.assignee {
            fields.insert("assignee".to_owned(), json!({ "name": a }));
        }
        let url = this.endpoint(&["rest", "api", "2", "issue"], &[]);
        async move {
            if let Some(k) = reserved {
                return Err(JiraError::Rejected(format!(
                    "additional_fields must not override {k}"
                )));
            }
            let url = url?;
            let payload = json!({ "fields": fields });
            let (status, body) = this.send(cred, Method::POST, url, Some(&payload)).await?;
            let v = decode(status, &body)?;
            Ok(capped(json!({
                "key": v.get("key").cloned().unwrap_or(Value::Null),
                "id": v.get("id").cloned().unwrap_or(Value::Null),
            })))
        }
    }

    fn update_issue(
        &self,
        cred: &Credential,
        key: &IssueKey,
        fields: &Map<String, Value>,
        comment: Option<&Text>,
    ) -> impl Future<Output = Result<Value, JiraError>> + Send {
        let this = self.clone();
        let key = key.as_str().to_owned();
        let fields = fields.clone();
        let comment = comment.map(|c| c.as_str().to_owned());
        let empty = fields.is_empty() && comment.is_none();
        async move {
            if empty {
                return Err(JiraError::Rejected(
                    "fields must not be empty when no comment is given".to_owned(),
                ));
            }
            if !fields.is_empty() {
                let url = this.endpoint(&["rest", "api", "2", "issue", &key], &[])?;
                let payload = json!({ "fields": fields });
                let (status, body) = this.send(cred, Method::PUT, url, Some(&payload)).await?;
                decode(status, &body)?;
            }
            if let Some(text) = &comment {
                this.post_comment(cred, &key, text).await?;
            }
            Ok(capped(json!({ "ok": true })))
        }
    }
}

/// Đọc body streaming, dừng ở 2 MiB.
async fn read_body(mut resp: reqwest::Response) -> Result<Vec<u8>, JiraError> {
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| JiraError::Unavailable)? {
        if buf.len() + chunk.len() > MAX_BODY {
            return Err(JiraError::TooLarge);
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// 2xx: 204 → `{"ok":true}`, còn lại parse JSON; decode lỗi → Unavailable.
fn decode(status: u16, body: &[u8]) -> Result<Value, JiraError> {
    if status == 204 {
        return Ok(json!({ "ok": true }));
    }
    serde_json::from_slice(body).map_err(|_| JiraError::Unavailable)
}

/// 400: gộp `errorMessages` + values của `errors`, cắt ≤ 500 ký tự.
fn rejected(body: &[u8]) -> JiraError {
    let parsed = serde_json::from_slice::<Value>(body).ok();
    let text = parsed.as_ref().map(error_text).unwrap_or_default();
    let text = match text.trim().is_empty() {
        true => FALLBACK_REJECT.to_owned(),
        false => text,
    };
    JiraError::Rejected(reject_text(&text))
}

fn error_text(v: &Value) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(list) = v.get("errorMessages").and_then(Value::as_array) {
        parts.extend(list.iter().filter_map(Value::as_str));
    }
    if let Some(errors) = v.get("errors").and_then(Value::as_object) {
        parts.extend(errors.values().filter_map(Value::as_str));
    }
    parts.join("; ")
}

fn reject_text(text: &str) -> String {
    text.chars().take(500).collect()
}

/// Copy các block expand (`transitions`, `renderedFields`, `names`, `editmeta`) nếu Jira trả về.
fn copy_expanded(v: &Value, out: &mut Value) {
    for name in ["transitions", "renderedFields", "names", "editmeta"] {
        if let Some(extra) = v.get(name) {
            out[name] = extra.clone();
        }
    }
}

fn compact_transition(t: &Value) -> Value {
    let empty = Map::new();
    let fields = t.get("fields").and_then(Value::as_object).unwrap_or(&empty);
    let mut out_fields = Map::new();
    for (id, spec) in fields {
        out_fields.insert(id.clone(), compact_field_spec(spec));
    }
    json!({
        "id": t.get("id").cloned().unwrap_or(Value::Null),
        "name": t.get("name").cloned().unwrap_or(Value::Null),
        "to": t.pointer("/to/name").cloned().unwrap_or(Value::Null),
        "fields": Value::Object(out_fields),
    })
}

fn compact_field_spec(spec: &Value) -> Value {
    let allowed: Vec<Value> = spec
        .get("allowedValues")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |list| {
            list.iter().filter_map(allowed_label).collect()
        });
    json!({
        "name": spec.get("name").cloned().unwrap_or(Value::Null),
        "required": spec.get("required").and_then(Value::as_bool).unwrap_or(false),
        "allowedValues": allowed,
    })
}

fn allowed_label(v: &Value) -> Option<Value> {
    if let Some(s) = v.as_str() {
        return Some(Value::String(s.to_owned()));
    }
    let label = v
        .as_object()?
        .get("name")
        .or_else(|| v.as_object()?.get("value"))
        .and_then(Value::as_str)?;
    Some(Value::String(label.to_owned()))
}

fn transition_name(t: &Value) -> Option<&str> {
    t.get("name").and_then(Value::as_str)
}

fn find_transition<'a>(list: &'a [Value], requested: &str) -> Option<&'a Value> {
    list.iter()
        .find(|t| transition_name(t).is_some_and(|n| n.eq_ignore_ascii_case(requested)))
}

fn unknown_transition(list: &[Value], requested: &str) -> JiraError {
    let names: Vec<&str> = list.iter().filter_map(transition_name).collect();
    JiraError::Rejected(reject_text(&format!(
        "unknown transition '{requested}'; available: {}",
        names.join(", ")
    )))
}

/// Kết quả > 200 KiB → `{"truncated":true,"text":<200 KiB đầu, biên ký tự>}`.
fn capped(v: Value) -> Value {
    let text = v.to_string();
    if text.len() <= MAX_OUTPUT {
        return v;
    }
    let mut end = MAX_OUTPUT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    json!({ "truncated": true, "text": &text[..end] })
}
