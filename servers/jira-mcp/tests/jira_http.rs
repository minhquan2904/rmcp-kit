//! Adapter HTTP Jira: auth theo từng request, redirect, status map, body cap, output cap.
#[path = "support/fake_jira.rs"]
mod fake_jira;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use jira_mcp::domain::error::JiraError;
use jira_mcp::domain::models::{
    CommentLimit, Credential, IssueKey, IssueQuery, Jql, Limit, NewIssue, NewWorklog, ProjectKey,
    SearchQuery, Started, Text, TimeSpent, UserRef,
};
use jira_mcp::domain::ports::JiraApi;
use jira_mcp::infra::http_jira::HttpJira;
use serde_json::json;

use fake_jira::{Recorder, capture, query_value, reply, start};

const SEARCH_PATH: &str = "/integrations/jira/rest/api/2/search";

fn search_query(marker: &str) -> SearchQuery {
    SearchQuery {
        jql: Jql::parse(marker).expect("jql"),
        fields: None,
        limit: Limit::parse(Some(10)).expect("limit"),
        start_at: 0,
    }
}

fn issue_query(comment_limit: u32) -> IssueQuery {
    IssueQuery {
        key: IssueKey::parse("DEMO-1").expect("issue key"),
        fields: None,
        comment_limit: CommentLimit::parse(Some(comment_limit)).expect("comment limit"),
        expand: None,
    }
}

async fn search_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(
        StatusCode::OK,
        r#"{"total":1,"startAt":0,"issues":[{"key":"DEMO-1","fields":{"summary":"x"}}]}"#,
    )
}

/// 50 vòng hai credential chạy song song: header phải khớp đúng marker của request.
#[tokio::test]
async fn concurrent_credentials_never_cross() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route(SEARCH_PATH, get(search_handler))
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let a = Credential::new("PAT-A");
    let b = Credential::new("PAT-B");
    let qa = search_query("A");
    let qb = search_query("B");

    for _ in 0..50 {
        let (ra, rb) = tokio::join!(jira.search(&a, &qa), jira.search(&b, &qb));
        ra.expect("search A");
        rb.expect("search B");
    }

    let requests = recorder.requests();
    assert_eq!(requests.len(), 100);
    let mut count_a = 0;
    let mut count_b = 0;
    for request in &requests {
        match query_value(&request.uri, "jql").as_deref() {
            Some("A") => {
                assert_eq!(request.authorization.as_deref(), Some("Bearer PAT-A"));
                count_a += 1;
            }
            Some("B") => {
                assert_eq!(request.authorization.as_deref(), Some("Bearer PAT-B"));
                count_b += 1;
            }
            other => panic!("unexpected jql marker: {other:?}"),
        }
    }
    assert_eq!((count_a, count_b), (50, 50));
}

#[derive(Clone)]
struct RedirectState {
    recorder: Recorder,
    location: String,
}

async fn redirect_handler(
    State(state): State<RedirectState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&state.recorder, method, uri, headers, body).await;
    let mut resp = (StatusCode::FOUND, "").into_response();
    resp.headers_mut().insert(
        axum::http::header::LOCATION,
        HeaderValue::from_str(&state.location).expect("location header"),
    );
    resp
}

async fn sink_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(StatusCode::OK, "{}")
}

/// 302 không được đi theo: Unavailable, server đích nhận 0 request.
#[tokio::test]
async fn redirect_is_never_followed() {
    let sink = Recorder::new();
    let sink_app = Router::new()
        .fallback(sink_handler)
        .with_state(sink.clone());
    let sink_base = start(sink_app).await;

    let first = Recorder::new();
    let state = RedirectState {
        recorder: first.clone(),
        location: format!("{sink_base}/rest/api/2/search"),
    };
    let app = Router::new().fallback(redirect_handler).with_state(state);
    let base = start(app).await;

    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let err = jira
        .search(&Credential::new("PAT"), &search_query("x"))
        .await
        .expect_err("redirect must not be followed");
    assert_eq!(err, JiraError::Unavailable);
    assert_eq!(first.len(), 1);
    assert_eq!(sink.len(), 0);
}

async fn bad_request_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(
        StatusCode::BAD_REQUEST,
        r#"{"errorMessages":["bad jql"],"errors":{"jql":"invalid jql"}}"#,
    )
}

async fn status_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let code = query_value(&uri.to_string(), "jql")
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(200);
    capture(&recorder, method, uri, headers, body).await;
    (StatusCode::from_u16(code).expect("status"), "").into_response()
}

/// 400 → Rejected mang errorMessages.
#[tokio::test]
async fn bad_request_maps_to_rejected() {
    let recorder = Recorder::new();
    let app = Router::new()
        .fallback(bad_request_handler)
        .with_state(recorder);
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");

    let err = jira
        .search(&Credential::new("PAT"), &search_query("broken"))
        .await
        .expect_err("400 must fail");
    match err {
        JiraError::Rejected(message) => {
            assert!(message.contains("bad jql"), "message: {message}");
            assert!(message.contains("invalid jql"), "message: {message}");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
}

/// 401/403/404/500 → đúng biến thể lỗi.
#[tokio::test]
async fn statuses_map_to_errors() {
    let recorder = Recorder::new();
    let app = Router::new().fallback(status_handler).with_state(recorder);
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let cred = Credential::new("PAT");

    let cases = [
        ("401", JiraError::Unauthorized),
        ("403", JiraError::Forbidden),
        ("404", JiraError::NotFound),
        ("500", JiraError::Unavailable),
    ];
    for (marker, expected) in cases {
        let err = jira
            .search(&cred, &search_query(marker))
            .await
            .expect_err("status must fail");
        assert_eq!(err, expected, "status {marker}");
    }
}

async fn huge_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    (StatusCode::OK, vec![b'x'; 3 * 1024 * 1024]).into_response()
}

/// Body 3 MiB → TooLarge, không panic.
#[tokio::test]
async fn body_over_cap_is_too_large() {
    let recorder = Recorder::new();
    let app = Router::new().fallback(huge_handler).with_state(recorder);
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");

    let err = jira
        .search(&Credential::new("PAT"), &search_query("x"))
        .await
        .expect_err("oversized body must fail");
    assert_eq!(err, JiraError::TooLarge);
}

async fn profile_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(
        StatusCode::OK,
        r#"{"name":"a","displayName":"A B","emailAddress":"a@example.test","active":true,"timeZone":"Asia/Ho_Chi_Minh"}"#,
    )
}

async fn issue_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(
        StatusCode::OK,
        r#"{"key":"DEMO-1","fields":{"summary":"x"}}"#,
    )
}

/// Path/query đúng: myself, username encode, issue key là segment.
#[tokio::test]
async fn paths_and_query_encoding() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route("/integrations/jira/rest/api/2/myself", get(profile_handler))
        .route("/integrations/jira/rest/api/2/user", get(profile_handler))
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1",
            get(issue_handler),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let cred = Credential::new("PAT");

    jira.get_user_profile(&cred, &UserRef::Me)
        .await
        .expect("myself");
    jira.get_user_profile(&cred, &UserRef::Username("a b".to_owned()))
        .await
        .expect("username");
    jira.get_issue(&cred, &issue_query(0)).await.expect("issue");

    let requests = recorder.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].uri, "/integrations/jira/rest/api/2/myself");
    assert_eq!(
        query_value(&requests[1].uri, "username"),
        Some("a b".to_owned())
    );
    assert_eq!(
        requests[2].uri,
        "/integrations/jira/rest/api/2/issue/DEMO-1"
    );
}

async fn transitions_get(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(
        StatusCode::OK,
        r#"{"transitions":[{"id":"31","name":"In Progress","to":{"name":"In Progress"}},{"id":"41","name":"Done","to":{"name":"Done"}},{"id":"21","name":"To Test","to":{"name":"Test"},"fields":{"resolution":{"name":"Resolution","required":true,"allowedValues":[{"name":"Done"},{"name":"Won't Do"},{"value":"Duplicate"}]}}}]}"#,
    )
}

async fn transitions_post(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    StatusCode::NO_CONTENT.into_response()
}

/// Transition theo tên (không phân biệt hoa thường); tên lạ → Rejected kèm danh sách.
#[tokio::test]
async fn transition_by_name_resolves_id() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1/transitions",
            get(transitions_get).post(transitions_post),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let cred = Credential::new("PAT");
    let key = IssueKey::parse("DEMO-1").expect("issue key");

    let out = jira
        .transition_issue(&cred, &key, "in progress", None, None)
        .await
        .expect("transition");
    assert_eq!(out["ok"], json!(true));
    assert_eq!(out["transition"]["id"], json!("31"));

    let posted = recorder
        .requests()
        .into_iter()
        .find(|r| r.method == Method::POST)
        .expect("POST transition");
    assert_eq!(
        posted.body.as_ref().expect("body")["transition"]["id"],
        json!("31")
    );

    let err = jira
        .transition_issue(&cred, &key, "nope", None, None)
        .await
        .expect_err("unknown transition");
    match err {
        JiraError::Rejected(message) => assert!(
            message.contains("In Progress") && message.contains("Done"),
            "message: {message}"
        ),
        other => panic!("expected Rejected, got {other:?}"),
    }
}

/// POST transition kèm fields.resolution; không có fields khi None.
#[tokio::test]
async fn transition_posts_fields_on_screen() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1/transitions",
            get(transitions_get).post(transitions_post),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let cred = Credential::new("PAT");
    let key = IssueKey::parse("DEMO-1").expect("issue key");
    let mut fields = serde_json::Map::new();
    fields.insert("resolution".to_owned(), json!({"name": "Done"}));

    jira.transition_issue(&cred, &key, "21", Some(&fields), None)
        .await
        .expect("transition with fields");
    let posted = recorder
        .requests()
        .into_iter()
        .find(|r| r.method == Method::POST)
        .expect("POST transition");
    assert_eq!(
        posted.body.as_ref().expect("body")["fields"]["resolution"]["name"],
        json!("Done")
    );
    assert!(posted.body.as_ref().expect("body").get("update").is_none());

    jira.transition_issue(&cred, &key, "31", None, None)
        .await
        .expect("transition without fields");
    let posted = recorder
        .requests()
        .into_iter()
        .filter(|r| r.method == Method::POST)
        .nth(1)
        .expect("second POST transition");
    assert!(posted.body.as_ref().expect("body").get("fields").is_none());
}

/// fields chứa update → Rejected trước mọi HTTP call.
#[tokio::test]
async fn transition_rejects_fields_with_update() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1/transitions",
            get(transitions_get).post(transitions_post),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let cred = Credential::new("PAT");
    let key = IssueKey::parse("DEMO-1").expect("issue key");
    let mut fields = serde_json::Map::new();
    fields.insert("update".to_owned(), json!({"comment": []}));

    let err = jira
        .transition_issue(&cred, &key, "21", Some(&fields), None)
        .await
        .expect_err("update field must be rejected");
    match err {
        JiraError::Rejected(message) => assert!(
            message.contains("transition or update"),
            "message: {message}"
        ),
        other => panic!("expected Rejected, got {other:?}"),
    }
    assert_eq!(recorder.len(), 0);
}

/// GET transitions kèm expand=transitions.fields: required + allowedValues.
#[tokio::test]
async fn transitions_include_screen_fields() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1/transitions",
            get(transitions_get),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let cred = Credential::new("PAT");
    let key = IssueKey::parse("DEMO-1").expect("issue key");

    let out = jira
        .get_transitions(&cred, &key)
        .await
        .expect("transitions");
    let list = out.as_array().expect("array");
    let first = &list[0];
    assert_eq!(first["fields"], json!({}));
    let to_test = list
        .iter()
        .find(|t| t["id"] == json!("21"))
        .expect("To Test transition");
    assert_eq!(to_test["fields"]["resolution"]["required"], json!(true));
    assert_eq!(
        to_test["fields"]["resolution"]["allowedValues"],
        json!(["Done", "Won't Do", "Duplicate"])
    );
    assert_eq!(
        query_value(&recorder.requests()[0].uri, "expand"),
        Some("transitions.fields".to_owned())
    );
}

/// get_issue với expand giữ lại transitions/renderedFields/names/editmeta.
#[tokio::test]
async fn get_issue_keeps_expanded_sections() {
    async fn expanded_issue_handler(
        State(recorder): State<Recorder>,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Body,
    ) -> Response {
        capture(&recorder, method, uri, headers, body).await;
        reply(
            StatusCode::OK,
            r#"{"key":"DEMO-1","fields":{"summary":"x"},"transitions":[{"id":"21","name":"To Test"}],"renderedFields":{"description":"<p>x</p>"},"names":{"summary":"Summary"},"editmeta":{"fields":{}}}"#,
        )
    }
    let recorder = Recorder::new();
    let app = Router::new()
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1",
            get(expanded_issue_handler),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let mut query = issue_query(0);
    query.expand = Some("transitions,renderedFields,names,editmeta".to_owned());

    let out = jira
        .get_issue(&Credential::new("PAT"), &query)
        .await
        .expect("issue");
    assert_eq!(out["transitions"][0]["id"], json!("21"));
    assert_eq!(out["renderedFields"]["description"], json!("<p>x</p>"));
    assert_eq!(out["names"]["summary"], json!("Summary"));
    assert_eq!(out["editmeta"], json!({"fields": {}}));
}

/// 400 với errors.resolution → Rejected nhắc tên field.
#[tokio::test]
async fn transition_400_errors_keeps_field_name() {
    async fn rejected_transition_handler(
        State(recorder): State<Recorder>,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Body,
    ) -> Response {
        capture(&recorder, method, uri, headers, body).await;
        reply(
            StatusCode::BAD_REQUEST,
            r#"{"errorMessages":[],"errors":{"resolution":"Resolution is required."}}"#,
        )
    }
    let recorder = Recorder::new();
    let app = Router::new()
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1/transitions",
            post(rejected_transition_handler),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let key = IssueKey::parse("DEMO-1").expect("issue key");
    let mut fields = serde_json::Map::new();
    fields.insert("resolution".to_owned(), json!({"name": "Won't Do"}));

    let err = jira
        .transition_issue(&Credential::new("PAT"), &key, "21", Some(&fields), None)
        .await
        .expect_err("400 must fail");
    match err {
        JiraError::Rejected(message) => assert!(
            message.contains("resolution") || message.contains("Resolution"),
            "message: {message}"
        ),
        other => panic!("expected Rejected, got {other:?}"),
    }
}

async fn create_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(StatusCode::OK, r#"{"id":"10001","key":"DEMO-2"}"#)
}

/// additional_fields ghi đè summary → Rejected, không có POST nào.
#[tokio::test]
async fn create_issue_rejects_reserved_fields_before_request() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route("/integrations/jira/rest/api/2/issue", post(create_handler))
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");

    let mut additional = serde_json::Map::new();
    additional.insert("summary".to_owned(), json!("hijack"));
    let issue = NewIssue {
        project: ProjectKey::parse("DEMO").expect("project"),
        summary: Text::parse("summary", "real summary").expect("summary"),
        issue_type: "Task".to_owned(),
        description: None,
        assignee: None,
        additional_fields: additional,
    };
    let err = jira
        .create_issue(&Credential::new("PAT"), &issue)
        .await
        .expect_err("reserved field must be rejected");
    assert!(matches!(err, JiraError::Rejected(_)), "got {err:?}");
    assert_eq!(recorder.len(), 0);
}

async fn echo_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(StatusCode::OK, "{}")
}

/// TRACE log của nhiều lời gọi không chứa credential.
#[tokio::test]
async fn logs_never_contain_credential() {
    let recorder = Recorder::new();
    let app = Router::new().fallback(echo_handler).with_state(recorder);
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let secret = "PAT-SUPER-SECRET-9f8e7d";
    let cred = Credential::new(secret);

    let buffer = fake_jira::logs();
    buffer.clear();

    jira.search(&cred, &search_query("x"))
        .await
        .expect("search");
    jira.get_user_profile(&cred, &UserRef::Me)
        .await
        .expect("myself");
    jira.add_comment(
        &cred,
        &IssueKey::parse("DEMO-1").expect("issue key"),
        &Text::parse("body", "hello").expect("text"),
    )
    .await
    .expect("comment");

    let logs = buffer.text();
    assert!(logs.contains("jira response"), "no logs captured: {logs}");
    assert!(!logs.contains(secret), "credential leaked into logs");
}

async fn worklog_handler(
    State(recorder): State<Recorder>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    capture(&recorder, method, uri, headers, body).await;
    reply(
        StatusCode::CREATED,
        r#"{"id":"777","timeSpent":"1h 30m","timeSpentSeconds":5400,"started":"2026-12-03T09:00:00.000+0700","author":{"name":"x"}}"#,
    )
}

/// POST worklog: đúng path, payload chỉ có field đã cho, output gọn.
#[tokio::test]
async fn add_worklog_posts_payload_and_compacts() {
    let recorder = Recorder::new();
    let app = Router::new()
        .route(
            "/integrations/jira/rest/api/2/issue/DEMO-1/worklog",
            post(worklog_handler),
        )
        .with_state(recorder.clone());
    let base = start(app).await;
    let jira = HttpJira::new(fake_jira::url(&base), None).expect("client");
    let key = IssueKey::parse("DEMO-1").expect("issue key");

    let full = NewWorklog {
        time_spent: TimeSpent::parse("1h 30m").expect("time"),
        started: Some(Started::parse("2026-12-03T09:00:00.000+0700").expect("started")),
        comment: Some(Text::parse("comment", "review MR").expect("comment")),
    };
    let out = jira
        .add_worklog(&Credential::new("PAT"), &key, &full)
        .await
        .expect("worklog");
    assert_eq!(out["id"], json!("777"));
    assert_eq!(out["timeSpentSeconds"], json!(5400));
    assert!(out.get("author").is_none(), "output must be compact: {out}");

    let bare = NewWorklog {
        time_spent: TimeSpent::parse("2d").expect("time"),
        started: None,
        comment: None,
    };
    jira.add_worklog(&Credential::new("PAT"), &key, &bare)
        .await
        .expect("worklog");

    let reqs = recorder.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, Method::POST);
    assert_eq!(
        reqs[0].body.as_ref().expect("body"),
        &json!({"timeSpent": "1h 30m", "started": "2026-12-03T09:00:00.000+0700", "comment": "review MR"})
    );
    assert_eq!(
        reqs[1].body.as_ref().expect("body"),
        &json!({"timeSpent": "2d"})
    );
}
