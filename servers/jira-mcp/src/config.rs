//! Cấu hình env của jira-mcp.
//!
//! Không có biến nào nhận token/PAT: credential của user đi theo từng request.

use reqwest::Url;

#[derive(Debug)]
pub struct JiraConfig {
    pub base_url: Url,
    pub https_proxy: Option<String>,
    pub read_only: bool,
}

impl JiraConfig {
    /// Đọc env thật.
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_vars(|key| std::env::var(key).ok())
    }

    /// Bản dùng cho test: nhận map thay vì env thật.
    pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let raw_base =
            get("JIRA_BASE_URL").ok_or_else(|| anyhow::anyhow!("thieu bien env JIRA_BASE_URL"))?;
        // Tuy chon: neu dat thi host cua JIRA_BASE_URL phai khop (rao chong cau hinh nham).
        let allowed_host = get("JIRA_ALLOWED_HOST").map(|s| s.trim().to_owned());
        let base_url = parse_base_url(&raw_base, allowed_host.as_deref())?;
        let https_proxy = match get("JIRA_HTTPS_PROXY") {
            Some(raw) => Some(parse_proxy(&raw)?),
            None => None,
        };
        let read_only = match get("JIRA_READ_ONLY").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => {
                return Err(anyhow::anyhow!(
                    "JIRA_READ_ONLY khong hop le: phai la true | false"
                ));
            }
        };
        Ok(Self {
            base_url,
            https_proxy,
            read_only,
        })
    }
}

fn parse_base_url(raw: &str, allowed_host: Option<&str>) -> anyhow::Result<Url> {
    let invalid = |reason: &str| anyhow::anyhow!("JIRA_BASE_URL khong hop le: {reason}");
    let mut url = Url::parse(raw).map_err(|_| invalid("khong phai URL"))?;
    if url.scheme() != "https" {
        return Err(invalid("phai dung https"));
    }
    let Some(host) = url.host_str() else {
        return Err(invalid("thieu host"));
    };
    if allowed_host.is_some_and(|allowed| !host.eq_ignore_ascii_case(allowed)) {
        return Err(invalid("host khong khop JIRA_ALLOWED_HOST"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("khong duoc chua username/password"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid("khong duoc chua query/fragment"));
    }
    trim_trailing_slashes(&mut url);
    Ok(url)
}

fn trim_trailing_slashes(url: &mut Url) {
    let path = url.path();
    if path.len() <= 1 || !path.ends_with('/') {
        return;
    }
    let trimmed = path.trim_end_matches('/').to_owned();
    if trimmed.is_empty() {
        url.set_path("/");
        return;
    }
    url.set_path(&trimmed);
}

fn parse_proxy(raw: &str) -> anyhow::Result<String> {
    let url = Url::parse(raw)
        .map_err(|_| anyhow::anyhow!("JIRA_HTTPS_PROXY khong hop le: khong phai URL"))?;
    match url.scheme() {
        "http" | "https" => Ok(raw.to_owned()),
        _ => Err(anyhow::anyhow!(
            "JIRA_HTTPS_PROXY khong hop le: phai la http:// hoac https://"
        )),
    }
}
