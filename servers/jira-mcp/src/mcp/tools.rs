//! 8 tool Jira (4 đọc, 4 ghi) trên port `JiraApi`. Credential lấy từ header của chính user, không lưu.
use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use rmcp_kit::ToolFailure;
use rmcp_kit::auth::user_credential_from;
use rmcp_kit::telemetry::call;
use serde_json::Map;

use crate::domain::error::{InputError, JiraError};
use crate::domain::models::{
    CommentLimit, Credential, IssueKey, IssueQuery, Jql, Limit, NewIssue, NewWorklog, ProjectKey,
    SearchQuery, Started, Text, TimeSpent, UserRef,
};
use crate::domain::ports::JiraApi;
use crate::mcp::params::{
    AddCommentParams, AddWorklogParams, CreateIssueParams, FieldsArg, GetIssueParams,
    IssueKeyParams, SearchParams, TransitionIssueParams, UpdateIssueParams, UserProfileParams,
};

const INSTRUCTIONS: &str = "Jira Server tools (REST v2). Every request must carry the caller's own Jira PAT in the X-Mcp-User-Credential header; the server never stores it. Text arguments and results use Jira wiki markup, issue keys look like PROJ-123, and jira_get_transitions lists the ids/names jira_transition_issue accepts.";

/// Tool ghi: bị gỡ khỏi router khi `read_only`.
const WRITE_TOOLS: [&str; 5] = [
    "jira_add_comment",
    "jira_add_worklog",
    "jira_create_issue",
    "jira_transition_issue",
    "jira_update_issue",
];

pub struct JiraMcp<A: JiraApi> {
    api: Arc<A>,
    read_only: bool,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl<A: JiraApi> JiraMcp<A> {
    pub fn new(api: Arc<A>, read_only: bool) -> Self {
        let mut tool_router = Self::tool_router();
        if read_only {
            for name in WRITE_TOOLS {
                tool_router.remove_route(name);
            }
        }
        Self {
            api,
            read_only,
            tool_router,
        }
    }

    #[tool(
        description = r#"Search issues with a JQL query (Jira Server REST v2).

Args:
    jql: JQL, e.g. `project = PROJ AND status = "In Progress" ORDER BY updated DESC`.
    fields: comma-separated fields to return, e.g. `summary,status,assignee`; omit for defaults.
    limit: max issues (1-50, default 10).
    start_at: index of the first issue (default 0).

Returns:
    `{"issues": [...], "total": N, "start_at": N, "max_results": N}`; an issue may be
    `{"truncated": true}` when its payload exceeded the server cap."#,
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn jira_search(
        &self,
        Parameters(p): Parameters<SearchParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = format!("jql_len={}", p.jql.trim().chars().count());
        call("jira_search", &ctx, &detail, async {
            let q = SearchQuery {
                jql: Jql::parse(&p.jql)?,
                fields: split_fields(p.fields.as_deref()),
                limit: Limit::parse(Some(p.limit))?,
                start_at: p.start_at,
            };
            let cred = credential(&ctx)?;
            self.api.search(&cred, &q).await.map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"Get one Jira issue by key.

Args:
    issue_key: e.g. `PROJ-123`.
    fields: comma-separated fields to return; omit for every field Jira returns by default.
    comment_limit: max comments to include (0-100, default 10).
    expand: comma-separated expansions, e.g. `renderedFields,transitions`.

Returns:
    the issue JSON; expanded results (`transitions`, `renderedFields`, `names`, `editmeta`)
    are returned as top-level keys alongside `fields`; `{"truncated": true}` when the
    payload exceeded the server cap."#,
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn jira_get_issue(
        &self,
        Parameters(p): Parameters<GetIssueParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = key_detail(&p.issue_key);
        call("jira_get_issue", &ctx, &detail, async {
            let q = IssueQuery {
                key: IssueKey::parse(&p.issue_key)?,
                fields: split_fields(p.fields.as_deref()),
                comment_limit: CommentLimit::parse(Some(p.comment_limit))?,
                expand: trimmed(p.expand.as_deref()),
            };
            let cred = credential(&ctx)?;
            self.api.get_issue(&cred, &q).await.map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"List the workflow transitions available for an issue.

Args:
    issue_key: e.g. `PROJ-123`.

Returns:
    A JSON array: `[{"id": "21", "name": "To Test", "to": "Developed", "fields":
    {"resolution": {"name": "Resolution", "required": true, "allowedValues": ["Done", ...]}}}]`
    (`fields` is keyed by field id);
    pass the id or name to jira_transition_issue."#,
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn jira_get_transitions(
        &self,
        Parameters(p): Parameters<IssueKeyParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = key_detail(&p.issue_key);
        call("jira_get_transitions", &ctx, &detail, async {
            let key = IssueKey::parse(&p.issue_key)?;
            let cred = credential(&ctx)?;
            self.api
                .get_transitions(&cred, &key)
                .await
                .map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"Get a Jira user profile.

Args:
    user_identifier: `me` for the caller, otherwise a username.

Returns:
    the user JSON (`displayName`, `emailAddress`, `active`, ...)."#,
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn jira_get_user_profile(
        &self,
        Parameters(p): Parameters<UserProfileParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = format!(
            "identifier_len={}",
            p.user_identifier.trim().chars().count()
        );
        call("jira_get_user_profile", &ctx, &detail, async {
            let who = UserRef::parse(&p.user_identifier)?;
            let cred = credential(&ctx)?;
            self.api
                .get_user_profile(&cred, &who)
                .await
                .map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"Add a comment to a Jira issue.

Args:
    issue_key: e.g. `PROJ-123`.
    comment: comment body in Jira wiki markup.

Returns:
    the created comment JSON."#,
        annotations(open_world_hint = true, destructive_hint = false)
    )]
    async fn jira_add_comment(
        &self,
        Parameters(p): Parameters<AddCommentParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = key_detail(&p.issue_key);
        call("jira_add_comment", &ctx, &detail, async {
            let key = IssueKey::parse(&p.issue_key)?;
            let body = Text::parse("comment", &p.comment)?;
            let cred = credential(&ctx)?;
            self.api
                .add_comment(&cred, &key, &body)
                .await
                .map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"Log work (time spent) on a Jira issue.

Args:
    issue_key: e.g. `PROJ-123`.
    time_spent: Jira duration, e.g. `1h 30m`, `2d`, `45m` (units w, d, h, m).
    started: optional start `2026-12-03T09:00:00.000+0700`; empty = now.
    comment: optional worklog comment in Jira wiki markup.

Returns:
    the created worklog: id, timeSpent, timeSpentSeconds, started."#,
        annotations(open_world_hint = true, destructive_hint = false)
    )]
    async fn jira_add_worklog(
        &self,
        Parameters(p): Parameters<AddWorklogParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = key_detail(&p.issue_key);
        call("jira_add_worklog", &ctx, &detail, async {
            let key = IssueKey::parse(&p.issue_key)?;
            let worklog = NewWorklog {
                time_spent: TimeSpent::parse(&p.time_spent)?,
                started: trimmed(p.started.as_deref())
                    .map(|s| Started::parse(&s))
                    .transpose()?,
                comment: optional_text("comment", p.comment.as_deref())?,
            };
            let cred = credential(&ctx)?;
            self.api
                .add_worklog(&cred, &key, &worklog)
                .await
                .map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"Move an issue through a workflow transition.

Args:
    issue_key: e.g. `PROJ-123`.
    transition_id: transition id (e.g. `31`) or name (e.g. `Done`, case-insensitive).
    fields: optional Jira `fields` object to set during the transition, e.g.
        `{"resolution": {"name": "Done"}}`; also accepts a JSON string of that object.
        "To Test"-style transitions may require `resolution` (check `required` from
        jira_get_transitions).
    comment: optional comment in Jira wiki markup added with the transition.

Call jira_get_transitions first to discover valid ids/names."#,
        annotations(open_world_hint = true)
    )]
    async fn jira_transition_issue(
        &self,
        Parameters(p): Parameters<TransitionIssueParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = key_detail(&p.issue_key);
        call("jira_transition_issue", &ctx, &detail, async {
            let key = IssueKey::parse(&p.issue_key)?;
            let transition = non_empty("transition_id", &p.transition_id)?;
            let comment = optional_text("comment", p.comment.as_deref())?;
            let fields = parse_fields(p.fields)?;
            let cred = credential(&ctx)?;
            self.api
                .transition_issue(&cred, &key, &transition, fields.as_ref(), comment.as_ref())
                .await
                .map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"Create a Jira issue.

Args:
    project_key: e.g. `PROJ`.
    summary: issue title.
    issue_type: e.g. `Bug`, `Task`, `Story`.
    description: optional description in Jira wiki markup.
    assignee: optional username or account id.
    additional_fields: optional extra Jira `fields`, e.g. `{"priority": {"name": "High"}}`.

Returns:
    `{"id": "...", "key": "PROJ-123", "self": "..."}`."#,
        annotations(open_world_hint = true)
    )]
    async fn jira_create_issue(
        &self,
        Parameters(p): Parameters<CreateIssueParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = match ProjectKey::parse(&p.project_key) {
            Ok(k) => format!("project_key={}", k.as_str()),
            Err(_) => "project_key=invalid".to_owned(),
        };
        call("jira_create_issue", &ctx, &detail, async {
            let issue = NewIssue {
                project: ProjectKey::parse(&p.project_key)?,
                summary: Text::parse("summary", &p.summary)?,
                issue_type: non_empty("issue_type", &p.issue_type)?,
                description: optional_text("description", p.description.as_deref())?,
                assignee: trimmed(p.assignee.as_deref()),
                additional_fields: p.additional_fields.clone().unwrap_or_default(),
            };
            let cred = credential(&ctx)?;
            self.api
                .create_issue(&cred, &issue)
                .await
                .map_err(ToolError::from)
        })
        .await
    }

    #[tool(
        description = r#"Update fields of a Jira issue (idempotent).

Args:
    issue_key: e.g. `PROJ-123`.
    fields: Jira `fields` object, e.g. `{"summary": "New title", "labels": ["a"]}`.
    comment: optional comment in Jira wiki markup added with the update.

Returns:
    `{"updated": true, "issue_key": "PROJ-123"}`."#,
        annotations(open_world_hint = true, idempotent_hint = true)
    )]
    async fn jira_update_issue(
        &self,
        Parameters(p): Parameters<UpdateIssueParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let detail = key_detail(&p.issue_key);
        call("jira_update_issue", &ctx, &detail, async {
            let key = IssueKey::parse(&p.issue_key)?;
            if p.fields.is_empty() {
                return Err(ToolError::from(InputError {
                    field: "fields",
                    reason: "must not be empty",
                }));
            }
            let comment = optional_text("comment", p.comment.as_deref())?;
            let cred = credential(&ctx)?;
            self.api
                .update_issue(&cred, &key, &p.fields, comment.as_ref())
                .await
                .map_err(ToolError::from)
        })
        .await
    }
}

#[tool_handler(router = self.tool_router)]
impl<A: JiraApi> ServerHandler for JiraMcp<A> {
    fn get_info(&self) -> ServerConfig {
        let instructions = if self.read_only {
            format!("{INSTRUCTIONS} This deployment is read-only: write tools are not exposed.")
        } else {
            INSTRUCTIONS.to_owned()
        };
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("jira-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions)
    }
}

/// Lỗi của lớp MCP: thiếu credential, input sai, hoặc lỗi port.
#[derive(Debug)]
enum ToolError {
    Unauthorized,
    Jira(JiraError),
}

impl From<InputError> for ToolError {
    fn from(e: InputError) -> Self {
        Self::Jira(JiraError::Input(e))
    }
}

impl From<JiraError> for ToolError {
    fn from(e: JiraError) -> Self {
        Self::Jira(e)
    }
}

impl ToolFailure for ToolError {
    fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Jira(e) => e.code(),
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Unauthorized => {
                "missing user credential: send header X-Mcp-User-Credential".to_owned()
            }
            Self::Jira(e) => e.message(),
        }
    }

    fn retryable(&self) -> bool {
        match self {
            Self::Unauthorized => false,
            Self::Jira(e) => e.retryable(),
        }
    }

    fn next(&self) -> Option<&'static str> {
        match self {
            Self::Unauthorized => Some("add the X-Mcp-User-Credential header with your Jira PAT"),
            Self::Jira(e) => e.next(),
        }
    }
}

/// Credential của user gọi (header đã được middleware kiểm tra); không log giá trị.
fn credential(ctx: &RequestContext<RoleServer>) -> Result<Credential, ToolError> {
    match user_credential_from(ctx) {
        Some(c) => Ok(Credential::new(c.expose())),
        None => Err(ToolError::Unauthorized),
    }
}

/// `"a, b"` → `["a", "b"]`; chuỗi rỗng → None.
fn split_fields(raw: Option<&str>) -> Option<Vec<String>> {
    let fields: Vec<String> = raw
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if fields.is_empty() {
        None
    } else {
        Some(fields)
    }
}

/// Trim; chuỗi rỗng → None.
fn trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn non_empty(field: &'static str, s: &str) -> Result<String, InputError> {
    let t = s.trim();
    if t.is_empty() {
        return Err(InputError {
            field,
            reason: "must not be empty",
        });
    }
    Ok(t.to_owned())
}

fn optional_text(field: &'static str, raw: Option<&str>) -> Result<Option<Text>, InputError> {
    match trimmed(raw) {
        Some(s) => Ok(Some(Text::parse(field, &s)?)),
        None => Ok(None),
    }
}

/// `FieldsArg` → `Map`: object giữ nguyên; JSON string parse thành object; rỗng → None.
fn parse_fields(
    raw: Option<FieldsArg>,
) -> Result<Option<Map<String, serde_json::Value>>, InputError> {
    match raw {
        None => Ok(None),
        Some(FieldsArg::Object(m)) => Ok(Some(m)),
        Some(FieldsArg::Json(s)) => {
            let t = s.trim();
            if t.is_empty() {
                return Ok(None);
            }
            match serde_json::from_str::<Map<String, serde_json::Value>>(t) {
                Ok(m) => Ok(Some(m)),
                Err(_) => Err(InputError {
                    field: "fields",
                    reason: "must be a JSON object",
                }),
            }
        }
    }
}

/// Detail log: key chỉ ghi khi hợp lệ (input thô có thể dài hoặc chứa ký tự lạ).
fn key_detail(raw: &str) -> String {
    match IssueKey::parse(raw) {
        Ok(k) => format!("issue_key={}", k.as_str()),
        Err(_) => "issue_key=invalid".to_owned(),
    }
}
