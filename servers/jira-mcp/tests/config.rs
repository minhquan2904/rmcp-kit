use jira_mcp::config::JiraConfig;

const BASE: &str = "https://jira.example.com/jira";

struct Vars {
    map: Vec<(String, String)>,
}

impl Vars {
    /// JIRA_BASE_URL is required, so every case starts from a valid one.
    fn new() -> Self {
        Self {
            map: vec![("JIRA_BASE_URL".to_owned(), BASE.to_owned())],
        }
    }

    fn without(&mut self, key: &str) {
        self.map.retain(|(k, _)| k != key);
    }

    fn set(&mut self, key: &str, value: &str) {
        self.map.retain(|(k, _)| k != key);
        self.map.push((key.to_owned(), value.to_owned()));
    }

    fn get(&self, key: &str) -> Option<String> {
        self.map
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }
}

fn from_vars(vs: &Vars) -> anyhow::Result<JiraConfig> {
    JiraConfig::from_vars(|k| vs.get(k))
}

fn err_of(vs: &Vars) -> String {
    let Err(err) = from_vars(vs) else {
        panic!("expected Err")
    };
    err.to_string()
}

#[test]
fn missing_base_url_is_rejected() {
    let mut vs = Vars::new();
    vs.without("JIRA_BASE_URL");
    let err = err_of(&vs);
    assert!(err.contains("JIRA_BASE_URL"), "got: {err}");
}

#[test]
fn defaults_when_unset() {
    let cfg = from_vars(&Vars::new()).expect("defaults must parse");
    assert_eq!(cfg.base_url.as_str(), BASE);
    assert_eq!(cfg.https_proxy, None);
    assert!(!cfg.read_only);
}

#[test]
fn http_base_url_is_rejected() {
    let mut vs = Vars::new();
    vs.set("JIRA_BASE_URL", "http://jira.example.com/jira");
    let err = err_of(&vs);
    assert!(err.contains("JIRA_BASE_URL"), "got: {err}");
}

#[test]
fn foreign_host_is_rejected() {
    let mut vs = Vars::new();
    vs.set("JIRA_ALLOWED_HOST", "jira.example.com");
    vs.set("JIRA_BASE_URL", "https://evil.example.com/jira");
    let err = err_of(&vs);
    assert!(err.contains("JIRA_BASE_URL"), "got: {err}");
}

#[test]
fn userinfo_is_rejected() {
    let mut vs = Vars::new();
    vs.set("JIRA_BASE_URL", "https://u:p@jira.example.com/jira");
    let err = err_of(&vs);
    assert!(err.contains("JIRA_BASE_URL"), "got: {err}");
}

#[test]
fn trailing_slash_is_trimmed() {
    let mut vs = Vars::new();
    vs.set("JIRA_BASE_URL", &format!("{BASE}/"));
    let cfg = from_vars(&vs).expect("trailing slash must parse");
    assert_eq!(cfg.base_url.as_str(), BASE);
    assert_eq!(cfg.base_url.path(), "/jira");
}

#[test]
fn matching_allowed_host_is_accepted() {
    let mut vs = Vars::new();
    vs.set("JIRA_ALLOWED_HOST", "JIRA.example.com");
    let cfg = from_vars(&vs).expect("matching allowed host must parse");
    assert_eq!(cfg.base_url.host_str(), Some("jira.example.com"));
}

#[test]
fn proxy_http_or_https_is_kept() {
    for proxy in ["http://proxy.local:3128", "https://proxy.local"] {
        let mut vs = Vars::new();
        vs.set("JIRA_HTTPS_PROXY", proxy);
        let cfg = from_vars(&vs).expect("proxy must parse");
        assert_eq!(cfg.https_proxy.as_deref(), Some(proxy));
    }
}

#[test]
fn bad_proxy_is_rejected() {
    for proxy in ["socks5://proxy.local", "not a url", ""] {
        let mut vs = Vars::new();
        vs.set("JIRA_HTTPS_PROXY", proxy);
        let err = err_of(&vs);
        assert!(err.contains("JIRA_HTTPS_PROXY"), "got: {err}");
    }
}

#[test]
fn read_only_true_and_false() {
    let mut vs = Vars::new();
    vs.set("JIRA_READ_ONLY", "true");
    assert!(from_vars(&vs).expect("true must parse").read_only);
    vs.set("JIRA_READ_ONLY", "false");
    assert!(!from_vars(&vs).expect("false must parse").read_only);
}

#[test]
fn read_only_maybe_is_rejected() {
    let mut vs = Vars::new();
    vs.set("JIRA_READ_ONLY", "maybe");
    let err = err_of(&vs);
    assert!(err.contains("JIRA_READ_ONLY"), "got: {err}");
}
