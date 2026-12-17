use rmcp::model::{CallToolResult, ContentBlock};

/// Lỗi validate đầu vào: `<field>: <reason>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputError {
    pub field: &'static str,
    pub reason: &'static str,
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

impl std::error::Error for InputError {}

/// Moi loi nghiep vu cua moi server impl trait nay. message() KHONG chua duong dan host, stacktrace.
pub trait ToolFailure {
    fn code(&self) -> &'static str; // snake_case, on dinh (LLM dua vao)
    fn message(&self) -> String;
    fn retryable(&self) -> bool {
        false
    }
    fn next(&self) -> Option<&'static str> {
        None
    }
}

/// -> CallToolResult isError=true, structuredContent = {"code","message","retryable","next"},
///    content[0] = text message.
pub fn tool_error(e: &impl ToolFailure) -> CallToolResult {
    let next = e
        .next()
        .map_or(serde_json::Value::Null, serde_json::Value::from);
    let value = serde_json::json!({
        "code": e.code(),
        "message": e.message(),
        "retryable": e.retryable(),
        "next": next,
    });
    let mut r = CallToolResult::structured_error(value);
    // structured_error de JSON vao content[0]; contract: content[0] = text message.
    r.content = vec![ContentBlock::text(e.message())];
    r
}

/// -> CallToolResult isError=false, structuredContent = value, content[0] = JSON pretty.
pub fn tool_ok(value: impl serde::Serialize) -> Result<CallToolResult, rmcp::ErrorData> {
    let value = serde_json::to_value(&value).map_err(|e| {
        rmcp::ErrorData::internal_error(
            "fail to serialize value",
            Some(serde_json::json!({"reason": e.to_string()})),
        )
    })?;
    let pretty = serde_json::to_string_pretty(&value).map_err(|e| {
        rmcp::ErrorData::internal_error(
            "fail to serialize value",
            Some(serde_json::json!({"reason": e.to_string()})),
        )
    })?;
    let mut r = CallToolResult::structured(value);
    r.content = vec![ContentBlock::text(pretty)];
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    enum TestFailure {
        NotFound,
        InvalidQuery,
    }

    impl ToolFailure for TestFailure {
        fn code(&self) -> &'static str {
            match self {
                Self::NotFound => "not_found",
                Self::InvalidQuery => "invalid_query",
            }
        }
        fn message(&self) -> String {
            match self {
                Self::NotFound => "resource not found".to_string(),
                Self::InvalidQuery => "query must be non-empty".to_string(),
            }
        }
        fn retryable(&self) -> bool {
            matches!(self, Self::InvalidQuery)
        }
        fn next(&self) -> Option<&'static str> {
            match self {
                Self::NotFound => Some("call list to get valid ids"),
                Self::InvalidQuery => None,
            }
        }
    }

    #[test]
    fn tool_error_sets_error_and_structured_content() {
        let err = TestFailure::NotFound;
        let result = tool_error(&err);

        assert_eq!(result.is_error, Some(true));

        let sc = result
            .structured_content
            .as_ref()
            .expect("structured_content must be set");
        let obj = sc
            .as_object()
            .expect("structured_content must be an object");
        assert_eq!(
            obj.len(),
            4,
            "structured_content must have exactly 4 keys, got {}",
            obj.len()
        );
        assert_eq!(obj.get("code"), Some(&serde_json::json!("not_found")));
        assert_eq!(
            obj.get("message"),
            Some(&serde_json::json!("resource not found"))
        );
        assert_eq!(obj.get("retryable"), Some(&serde_json::json!(false)));
        assert_eq!(
            obj.get("next"),
            Some(&serde_json::json!("call list to get valid ids"))
        );

        assert!(!result.content.is_empty());
        let tc = result.content[0]
            .as_text()
            .expect("content[0] must be text");
        assert_eq!(tc.text, "resource not found");
    }

    #[test]
    fn tool_error_retryable_variant() {
        let err = TestFailure::InvalidQuery;
        let result = tool_error(&err);

        let sc = result
            .structured_content
            .as_ref()
            .expect("structured_content must be set");
        let obj = sc
            .as_object()
            .expect("structured_content must be an object");
        assert_eq!(obj.get("code"), Some(&serde_json::json!("invalid_query")));
        assert_eq!(obj.get("retryable"), Some(&serde_json::json!(true)));
        assert_eq!(obj.get("next"), Some(&serde_json::Value::Null));
        assert_eq!(result.is_error, Some(true));
    }

    #[test]
    fn tool_ok_sets_success_and_structured_content() {
        let value = serde_json::json!({"key": "value"});
        let expected = value.clone();
        let result = tool_ok(value).expect("tool_ok should succeed");

        assert_ne!(
            result.is_error,
            Some(true),
            "tool_ok must not set is_error to true"
        );

        let sc = result
            .structured_content
            .as_ref()
            .expect("structured_content must be set");
        assert_eq!(sc, &expected);

        assert!(!result.content.is_empty());
        let tc = result.content[0]
            .as_text()
            .expect("content[0] must be text");
        let expected_str =
            serde_json::to_string_pretty(&expected).expect("serialization should succeed");
        assert_eq!(tc.text, expected_str);
    }

    #[test]
    fn input_error_display_formats_field_and_reason() {
        let err = InputError {
            field: "limit",
            reason: "must be positive",
        };
        assert_eq!(err.to_string(), "limit: must be positive");
    }
}
