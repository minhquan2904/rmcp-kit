use crate::secret::Secret;

/// Cách /mcp xác thực request.
#[derive(Debug, Clone)]
pub enum Auth {
    /// `Authorization: Bearer <token>` khớp token đọc từ `MCP_TOKEN_FILE` (mặc định).
    Bearer(std::sync::Arc<Secret>),
    /// `MCP_AUTH_MODE=user-credential`: mỗi request mang credential của chính user trong header
    /// `X-Mcp-User-Credential`; container không giữ credential nào, KHÔNG đọc `MCP_TOKEN_FILE`.
    UserCredential,
}

#[derive(Debug)]
pub struct KitConfig {
    pub bind: std::net::SocketAddr,
    pub allowed_hosts: Vec<String>,
    pub auth: Auth,
    pub max_inflight: usize,
}

impl KitConfig {
    /// Đọc env thật.
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_vars(|key| std::env::var(key).ok())
    }

    /// Bản dùng cho test: nhận map thay vì env thật.
    pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let auth = match get("MCP_AUTH_MODE").as_deref() {
            None | Some("bearer") => {
                let token_file = get("MCP_TOKEN_FILE")
                    .ok_or_else(|| anyhow::anyhow!("thieu bien env MCP_TOKEN_FILE"))?;
                Auth::Bearer(std::sync::Arc::new(Secret::from_file(
                    std::path::Path::new(&token_file),
                )?))
            }
            Some("user-credential") => Auth::UserCredential,
            Some(_) => {
                return Err(anyhow::anyhow!(
                    "MCP_AUTH_MODE khong hop le: bearer | user-credential"
                ));
            }
        };
        let allowed_hosts_raw = get("MCP_ALLOWED_HOSTS")
            .ok_or_else(|| anyhow::anyhow!("thieu bien env MCP_ALLOWED_HOSTS"))?;
        let allowed_hosts: Vec<String> = allowed_hosts_raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if allowed_hosts.is_empty() {
            return Err(anyhow::anyhow!(
                "MCP_ALLOWED_HOSTS rong (rmcp se cho moi Host qua)"
            ));
        }
        let bind = match get("MCP_BIND") {
            Some(s) => s
                .parse::<std::net::SocketAddr>()
                .map_err(|_| anyhow::anyhow!("MCP_BIND khong hop le: phai la host:port"))?,
            None => "0.0.0.0:8000".parse()?,
        };
        let max_inflight = match get("MCP_MAX_INFLIGHT") {
            Some(s) => s
                .parse::<usize>()
                .map_err(|_| anyhow::anyhow!("MCP_MAX_INFLIGHT khong hop le"))?,
            None => 16,
        };
        Ok(Self {
            bind,
            allowed_hosts,
            auth,
            max_inflight,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Auth, KitConfig};
    use tempfile::TempDir;

    struct Vars {
        _dir: TempDir,
        map: Vec<(String, String)>,
    }

    impl Vars {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("test setup");
            let token_path = dir.path().join("tok");
            std::fs::write(&token_path, "tok123\n").expect("test setup");
            Self {
                _dir: dir,
                map: vec![
                    (
                        "MCP_TOKEN_FILE".into(),
                        token_path.to_string_lossy().into_owned(),
                    ),
                    ("MCP_ALLOWED_HOSTS".into(), "a, b".into()),
                ],
            }
        }

        fn get(&self, key: &str) -> Option<String> {
            self.map
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        }

        fn without(&mut self, key: &str) {
            self.map.retain(|(k, _)| k != key);
        }

        fn set(&mut self, key: &str, value: &str) {
            self.map.retain(|(k, _)| k != key);
            self.map.push((key.into(), value.into()));
        }
    }

    #[test]
    fn missing_token_file_is_err_with_var_name() {
        let Err(err) = KitConfig::from_vars(|_| None) else {
            panic!("expected Err")
        };
        assert!(
            err.to_string().contains("MCP_TOKEN_FILE"),
            "expected MCP_TOKEN_FILE in error, got: {err}"
        );
    }

    #[test]
    fn missing_allowed_hosts_is_err_with_var_name() {
        let mut vs = Vars::new();
        vs.without("MCP_ALLOWED_HOSTS");
        let Err(err) = KitConfig::from_vars(|k| vs.get(k)) else {
            panic!("expected Err")
        };
        assert!(
            err.to_string().contains("MCP_ALLOWED_HOSTS"),
            "expected MCP_ALLOWED_HOSTS in error, got: {err}"
        );
    }

    #[test]
    fn blank_allowed_hosts_is_err_with_var_name() {
        let mut vs = Vars::new();
        vs.set("MCP_ALLOWED_HOSTS", " , ");
        let Err(err) = KitConfig::from_vars(|k| vs.get(k)) else {
            panic!("expected Err")
        };
        assert!(
            err.to_string().contains("MCP_ALLOWED_HOSTS"),
            "expected MCP_ALLOWED_HOSTS in error, got: {err}"
        );
    }

    #[test]
    fn allowed_hosts_are_split_trimmed() {
        let vs = Vars::new();
        let cfg = KitConfig::from_vars(|k| vs.get(k)).expect("test setup");
        assert_eq!(cfg.allowed_hosts, vec!["a", "b"]);
    }

    #[test]
    fn default_bind_when_unset() {
        let vs = Vars::new();
        let cfg = KitConfig::from_vars(|k| vs.get(k)).expect("test setup");
        assert_eq!(cfg.bind, "0.0.0.0:8000".parse().expect("test setup"));
    }

    #[test]
    fn invalid_bind_is_err_with_var_name() {
        let mut vs = Vars::new();
        vs.set("MCP_BIND", "x");
        let Err(err) = KitConfig::from_vars(|k| vs.get(k)) else {
            panic!("expected Err")
        };
        assert!(
            err.to_string().contains("MCP_BIND"),
            "expected MCP_BIND in error, got: {err}"
        );
    }

    #[test]
    fn default_max_inflight_is_16() {
        let vs = Vars::new();
        let cfg = KitConfig::from_vars(|k| vs.get(k)).expect("test setup");
        assert_eq!(cfg.max_inflight, 16);
    }

    #[test]
    fn default_mode_is_bearer() {
        let vs = Vars::new();
        let cfg = KitConfig::from_vars(|k| vs.get(k)).expect("test setup");
        assert!(matches!(cfg.auth, Auth::Bearer(_)));
    }

    #[test]
    fn user_credential_mode_does_not_need_token_file() {
        let mut vs = Vars::new();
        vs.without("MCP_TOKEN_FILE");
        vs.set("MCP_AUTH_MODE", "user-credential");
        let cfg = KitConfig::from_vars(|k| vs.get(k)).expect("test setup");
        assert!(matches!(cfg.auth, Auth::UserCredential));
    }

    #[test]
    fn unknown_auth_mode_is_err_with_var_name() {
        let mut vs = Vars::new();
        vs.set("MCP_AUTH_MODE", "none");
        let Err(err) = KitConfig::from_vars(|k| vs.get(k)) else {
            panic!("expected Err")
        };
        assert!(err.to_string().contains("MCP_AUTH_MODE"), "got: {err}");
    }
}
