/// Three fixed seed runbooks. Tests reuse these to generate files.
pub const SEED: [(&str, &str); 3] = [
    (
        "a/deploy-runbook.md",
        "# Deploy\n\nintro line\n\n## Rollback\n\nrestart service\n\nconfirm status\n\n## Next\n\ntext\n",
    ),
    ("b/RUNBOOK-db.md", "# DB\n\nline one\n\nline two\n"),
    ("c/ops-runbook.md", "no heading line\n\njust body\n"),
];

use std::path::Path;

/// Ghi `SEED` thanh file trong `dir`.
pub fn write_seed(dir: &Path) {
    for (id, body) in SEED {
        let path = dir.join(id);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&path, body).expect("write seed file");
    }
}
