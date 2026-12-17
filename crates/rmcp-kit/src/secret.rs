use std::fmt;

pub struct Secret(String);

impl Secret {
    /// Đọc nội dung file, bỏ dòng cuối mới (newline) cuối file.
    pub fn from_file(path: &std::path::Path) -> anyhow::Result<Self> {
        let bytes = std::fs::read(path)
            .map_err(|e| anyhow::anyhow!("doc file {} bat loi: {}", path.display(), e))?;
        let mut s = String::from_utf8_lossy(&bytes).into_owned();
        if s.ends_with('\n') {
            s.pop();
        }
        if s.is_empty() {
            return Err(anyhow::anyhow!("file token {} trong rong", path.display()));
        }
        Ok(Self(s))
    }

    /// Nội dung token. CHỈ để so sánh constant-time.
    pub fn expose(&self) -> &str {
        &self.0
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn for_test(s: &str) -> Self {
        Self(s.to_string())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret(***)")
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn from_file_reads_content_without_trailing_newline() {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("token.txt");
        std::fs::write(&path, "abc\n").expect("test setup");
        let s = Secret::from_file(&path).expect("test setup");
        assert_eq!(s.expose(), "abc");
    }

    #[test]
    fn from_file_empty_is_err_with_path_in_message() {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("empty.txt");
        std::fs::write(&path, "").expect("test setup");
        let Err(err) = Secret::from_file(&path) else {
            panic!("expected Err")
        };
        let msg = err.to_string();
        assert!(
            msg.contains(path.to_string_lossy().as_ref()),
            "error message should contain path, got: {msg}"
        );
    }

    #[test]
    fn from_file_missing_is_err() {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("nope.txt");
        assert!(Secret::from_file(&path).is_err());
    }

    #[test]
    fn debug_does_not_leak_secret() {
        let dir = tempfile::tempdir().expect("test setup");
        let path = dir.path().join("token.txt");
        std::fs::write(&path, "super-secret-value").expect("test setup");
        let s = Secret::from_file(&path).expect("test setup");
        assert_eq!(format!("{s:?}"), "Secret(***)");
    }
}
