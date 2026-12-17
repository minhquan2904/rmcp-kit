pub use rmcp_kit::InputError;

/// Lỗi của một lời gọi Jira. KHÔNG bao giờ mang header hay credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JiraError {
    Input(InputError),
    /// Jira 401.
    Unauthorized,
    /// Jira 403.
    Forbidden,
    /// Jira 404.
    NotFound,
    /// Jira 400 hoặc tham số sai theo Jira: `errorMessages`/`errors` đã cắt ≤ 500 ký tự ở infra.
    Rejected(String),
    /// 5xx, timeout, không kết nối được, hoặc Jira trả 3xx (không đi theo redirect).
    Unavailable,
    /// body > 2 MiB.
    TooLarge,
}

impl From<InputError> for JiraError {
    fn from(e: InputError) -> Self {
        Self::Input(e)
    }
}

impl rmcp_kit::ToolFailure for JiraError {
    fn code(&self) -> &'static str {
        match self {
            Self::Input(_) | Self::Rejected(_) => "invalid_input",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::Unavailable => "jira_unavailable",
            Self::TooLarge => "too_large",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Input(e) => e.to_string(),
            Self::Rejected(m) => m.clone(),
            Self::Unauthorized => "jira rejected the credential".to_owned(),
            Self::Forbidden => "no permission for this jira resource".to_owned(),
            Self::NotFound => "jira resource not found".to_owned(),
            Self::Unavailable => "jira unavailable".to_owned(),
            Self::TooLarge => "jira response too large".to_owned(),
        }
    }

    fn retryable(&self) -> bool {
        matches!(self, Self::Unavailable)
    }

    fn next(&self) -> Option<&'static str> {
        match self {
            Self::Input(_) | Self::Rejected(_) => Some("fix the input using the message"),
            Self::Unauthorized => Some(
                "check your PAT in header X-Mcp-User-Credential (Jira > Profile > Personal Access Tokens)",
            ),
            Self::TooLarge => Some("request fewer fields or a lower limit"),
            _ => None,
        }
    }
}
