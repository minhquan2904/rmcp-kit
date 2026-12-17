use jira_mcp::domain::models::{
    CommentLimit, Credential, IssueKey, Jql, Limit, ProjectKey, Started, Text, TimeSpent, UserRef,
};

#[test]
fn issue_key_accepts() {
    for s in ["DEMO-1", "AB_2-99"] {
        let key = IssueKey::parse(s).unwrap_or_else(|e| panic!("{s} must parse: {e}"));
        assert_eq!(key.as_str(), s);
    }
}

#[test]
fn issue_key_rejects() {
    for s in ["fte-1", "../../x", "A-1/../../myself", "A-", "-1", ""] {
        assert!(IssueKey::parse(s).is_err(), "{s:?} must be rejected");
    }
}

#[test]
fn project_key_accepts() {
    for s in ["PROJ", "AB_2", "A1"] {
        let key = ProjectKey::parse(s).unwrap_or_else(|e| panic!("{s} must parse: {e}"));
        assert_eq!(key.as_str(), s);
    }
}

#[test]
fn project_key_rejects() {
    for s in ["proj", "A", "", "A-1", "AB 2"] {
        assert!(ProjectKey::parse(s).is_err(), "{s:?} must be rejected");
    }
}

#[test]
fn jql_length_bounds() {
    assert!(Jql::parse("").is_err());
    assert!(Jql::parse(" \t\n ").is_err());
    let max = "x".repeat(2000);
    let jql = Jql::parse(&max).expect("2000 chars must parse");
    assert_eq!(jql.as_str(), max);
    assert!(Jql::parse(&"x".repeat(2001)).is_err());
}

#[test]
fn limit_default_and_bounds() {
    assert_eq!(Limit::parse(None).expect("default").get(), 10);
    assert_eq!(Limit::parse(Some(1)).expect("1").get(), 1);
    assert_eq!(Limit::parse(Some(50)).expect("50").get(), 50);
    assert!(Limit::parse(Some(0)).is_err());
    assert!(Limit::parse(Some(51)).is_err());
}

#[test]
fn comment_limit_default_and_bounds() {
    assert_eq!(CommentLimit::parse(None).expect("default").get(), 10);
    assert_eq!(CommentLimit::parse(Some(0)).expect("0").get(), 0);
    assert_eq!(CommentLimit::parse(Some(100)).expect("100").get(), 100);
    assert!(CommentLimit::parse(Some(101)).is_err());
}

#[test]
fn text_is_non_empty_and_bounded() {
    assert!(Text::parse("summary", "").is_err());
    assert!(Text::parse("summary", "  \n ").is_err());
    let max = "a".repeat(32 * 1024);
    assert!(Text::parse("summary", &max).is_ok());
    assert!(Text::parse("summary", &"a".repeat(32 * 1024 + 1)).is_err());
}

#[test]
fn user_ref_parses() {
    assert_eq!(UserRef::parse("me").expect("me"), UserRef::Me);
    assert_eq!(UserRef::parse("ME").expect("ME"), UserRef::Me);
    assert_eq!(
        UserRef::parse("bob").expect("bob"),
        UserRef::Username("bob".to_owned())
    );
    assert!(UserRef::parse("").is_err());
}

#[test]
fn credential_debug_never_leaks() {
    let secret = "secretsecret123456";
    let dbg = format!("{:?}", Credential::new(secret));
    assert!(!dbg.contains(secret), "debug leaked secret: {dbg}");
}

#[test]
fn layering() {
    rmcp_kit::testing::assert_layering(env!("CARGO_MANIFEST_DIR"));
}

#[test]
fn time_spent_accepts_jira_durations_only() {
    for ok in ["1h", "1h 30m", "2d", "0.5h", "1w 2d 3h 4m", " 45m "] {
        assert!(TimeSpent::parse(ok).is_ok(), "{ok}");
    }
    for bad in ["", "1", "1x", "h", "1h30", "1h,30m", "-1h", "1h; drop"] {
        assert!(TimeSpent::parse(bad).is_err(), "{bad}");
    }
    assert_eq!(TimeSpent::parse(" 45m ").expect("trim").as_str(), "45m");
}

#[test]
fn started_requires_jira_v2_format() {
    assert!(Started::parse("2026-12-03T09:00:00.000+0700").is_ok());
    for bad in [
        "2026-12-03",
        "2026-12-03T09:00:00+07:00",
        "2026-12-03T09:00:00.000Z",
        "",
    ] {
        assert!(Started::parse(bad).is_err(), "{bad}");
    }
}
