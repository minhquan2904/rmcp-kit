#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunbookError {
    NotFound, // id hop le nhung khong co trong walk
    SectionNotFound,
    InvalidId,
    InvalidQuery,
    TooLarge, // > 512 KiB
    Io,       // KHONG mang chuoi: chi tiet chi log o server (OWASP A05)
}

impl rmcp_kit::ToolFailure for RunbookError {
    fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::SectionNotFound => "section_not_found",
            Self::InvalidId => "invalid_id",
            Self::InvalidQuery => "invalid_query",
            Self::TooLarge => "too_large",
            Self::Io => "io",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::NotFound => "runbook not found".to_string(),
            Self::SectionNotFound => "section not found".to_string(),
            Self::InvalidId => "invalid runbook id".to_string(),
            Self::InvalidQuery => "invalid query".to_string(),
            Self::TooLarge => "runbook too large".to_string(),
            Self::Io => "io error".to_string(),
        }
    }

    fn retryable(&self) -> bool {
        matches!(self, Self::Io)
    }

    fn next(&self) -> Option<&'static str> {
        match self {
            Self::NotFound => Some("call list_runbooks to get valid ids"),
            Self::SectionNotFound => Some("call get_runbook without section to see headings"),
            Self::InvalidId => Some("use an id returned by list_runbooks"),
            Self::InvalidQuery => Some("send 1-200 characters"),
            Self::TooLarge | Self::Io => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp_kit::ToolFailure;

    /// Table test: for each variant, check code, retryable, next.
    #[test]
    fn error_table() {
        let cases: &[(RunbookError, &str, bool, Option<&str>)] = &[
            (
                RunbookError::NotFound,
                "not_found",
                false,
                Some("call list_runbooks to get valid ids"),
            ),
            (
                RunbookError::SectionNotFound,
                "section_not_found",
                false,
                Some("call get_runbook without section to see headings"),
            ),
            (
                RunbookError::InvalidId,
                "invalid_id",
                false,
                Some("use an id returned by list_runbooks"),
            ),
            (
                RunbookError::InvalidQuery,
                "invalid_query",
                false,
                Some("send 1-200 characters"),
            ),
            (RunbookError::TooLarge, "too_large", false, None),
            (RunbookError::Io, "io", true, None),
        ];

        for (err, expected_code, expected_retryable, expected_next) in cases {
            assert_eq!(err.code(), *expected_code, "code mismatch for {err:?}");
            assert_eq!(
                err.retryable(),
                *expected_retryable,
                "retryable mismatch for {err:?}"
            );
            assert_eq!(err.next(), *expected_next, "next mismatch for {err:?}");
        }
    }

    /// Test: message() of every variant must not contain '/'.
    #[test]
    fn messages_do_not_contain_slash() {
        let all = [
            RunbookError::NotFound,
            RunbookError::SectionNotFound,
            RunbookError::InvalidId,
            RunbookError::InvalidQuery,
            RunbookError::TooLarge,
            RunbookError::Io,
        ];
        for e in &all {
            let msg = e.message();
            assert!(!msg.contains('/'), "message of {e:?} contains '/': '{msg}'");
        }
    }
}
