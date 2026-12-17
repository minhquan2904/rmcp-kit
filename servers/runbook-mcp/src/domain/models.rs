use crate::domain::error::RunbookError;

/// Relative path, only safe characters. Parse failure -> RunbookError::InvalidId.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct RunbookId(String);

impl RunbookId {
    pub fn parse(raw: &str) -> Result<Self, RunbookError> {
        if raw.is_empty() {
            return Err(RunbookError::InvalidId);
        }
        if raw.len() > 512 {
            return Err(RunbookError::InvalidId);
        }
        if raw.contains('\0') || raw.contains('\\') {
            return Err(RunbookError::InvalidId);
        }
        if raw.starts_with('/') {
            return Err(RunbookError::InvalidId);
        }
        if !raw.ends_with(".md") {
            return Err(RunbookError::InvalidId);
        }
        for part in raw.split('/') {
            if part.is_empty() || part == "." || part == ".." || part.starts_with('.') {
                return Err(RunbookError::InvalidId);
            }
        }
        Ok(Self(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Trim; empty -> InvalidQuery; > 200 chars -> InvalidQuery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query(String);

impl Query {
    pub fn parse(raw: &str) -> Result<Self, RunbookError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 200 {
            return Err(RunbookError::InvalidQuery);
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Clamped to [1, 50]. None -> 10.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit(u32);

impl Limit {
    pub fn new(raw: Option<u32>) -> Self {
        let n = raw.unwrap_or(10).clamp(1, 50);
        Self(n)
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct RunbookSummary {
    pub id: RunbookId,
    pub title: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Runbook {
    pub id: RunbookId,
    pub title: String,
    pub body: String,
    pub headings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SearchHit {
    pub id: RunbookId,
    pub line: u32,
    pub snippet: String,
}

/// Heading markdown: 1-6 dau '#' + space. Tra (cap, text da trim).
fn heading(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start();
    let level = t.chars().take_while(|&c| c == '#').count();
    let rest = &t[level..];
    ((1..=6).contains(&level) && rest.starts_with(' ')).then(|| (level, rest.trim()))
}

/// Duyet tung dong kem heading (None neu trong code fence ``` hoac ~~~: "# comment" cua bash khong phai heading).
fn lines_with_headings(body: &str) -> impl Iterator<Item = (&str, Option<(usize, &str)>)> {
    let mut in_fence = false;
    body.lines().map(move |line| {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            return (line, None);
        }
        (line, if in_fence { None } else { heading(line) })
    })
}

/// Title = first line starting "# " (strip "# ", trim); if none -> file name without ".md".
pub fn title_of(id: &RunbookId, body: &str) -> String {
    if let Some(t) = lines_with_headings(body).find_map(|(_, h)| h.filter(|(l, _)| *l == 1)) {
        return t.1.to_string();
    }
    let name = id.as_str().rsplit('/').next().unwrap_or("");
    name.strip_suffix(".md").unwrap_or(name).to_string()
}

/// Heading lines ("#".."######" + space), in order, stripped of '#' and trimmed.
pub fn headings_of(body: &str) -> Vec<String> {
    lines_with_headings(body)
        .filter_map(|(_, h)| h.map(|(_, t)| t.to_string()))
        .collect()
}

/// Return the part from heading `name` (case-insensitive, trimmed comparison) up to the next
/// heading of the same or higher level. Includes the heading line. None if not found.
pub fn section(body: &str, name: &str) -> Option<String> {
    let target = name.trim().to_lowercase();
    let mut start: Option<usize> = None;
    let mut out: Vec<&str> = Vec::new();
    for (line, h) in lines_with_headings(body) {
        match (start, h) {
            (Some(lvl), Some((l, _))) if l <= lvl => break,
            (Some(_), _) => out.push(line),
            (None, Some((l, t))) if t.to_lowercase() == target => {
                start = Some(l);
                out.push(line);
            }
            _ => {}
        }
    }
    start.map(|_| out.join("\n"))
}

/// Loc cua list: khong co filter -> nhan; co -> id hoac title chua filter (filter da lowercase).
pub fn matches_filter(filter: Option<&str>, id: &RunbookId, title: &str) -> bool {
    filter
        .is_none_or(|f| id.as_str().to_lowercase().contains(f) || title.to_lowercase().contains(f))
}

/// Cac dong chua `q` (da lowercase); snippet toi da 200 ky tu.
pub fn line_hits<'a>(
    id: &'a RunbookId,
    body: &'a str,
    q: &'a str,
) -> impl Iterator<Item = SearchHit> + 'a {
    body.lines()
        .enumerate()
        .filter(move |(_, line)| line.to_lowercase().contains(q))
        .map(move |(i, line)| SearchHit {
            id: id.clone(),
            line: u32::try_from(i + 1).unwrap_or(u32::MAX),
            snippet: line.chars().take(200).collect(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_parses_valid() {
        let cases = ["docs/runbook.md", "ops/RUNBOOK-deploy.md", "vận-hành.md"];
        for c in cases {
            assert!(RunbookId::parse(c).is_ok(), "should accept {c:?}");
        }
    }

    #[test]
    fn id_rejects_invalid() {
        let max = "x".repeat(512);
        let cases: Vec<String> = vec![
            String::new(),
            "/etc/passwd.md".to_string(),
            "../x.md".to_string(),
            "a/../../x.md".to_string(),
            "a/./b.md".to_string(),
            "a\\b.md".to_string(),
            "x.txt".to_string(),
            "a//b.md".to_string(),
            ".secrets/t.md".to_string(),
            "a/.env.md".to_string(),
            "a\0b.md".to_string(),
            format!("{max}.md"),
        ];
        for c in cases {
            assert_eq!(
                RunbookId::parse(&c),
                Err(RunbookError::InvalidId),
                "should reject {c:?}"
            );
        }
    }

    #[test]
    fn query_parse_rules() {
        assert_eq!(Query::parse(""), Err(RunbookError::InvalidQuery));
        assert_eq!(Query::parse("   "), Err(RunbookError::InvalidQuery));
        assert_eq!(
            Query::parse(&"ầ".repeat(201)),
            Err(RunbookError::InvalidQuery)
        );
        let ok = Query::parse(&"ầ".repeat(200));
        assert!(ok.is_ok(), "200 chars should be valid");
        assert_eq!(
            ok.expect("200 chars should be valid").as_str(),
            &"ầ".repeat(200)
        );
    }

    #[test]
    fn limit_new_clamps() {
        assert_eq!(Limit::new(None).get(), 10);
        assert_eq!(Limit::new(Some(0)).get(), 1);
        assert_eq!(Limit::new(Some(500)).get(), 50);
    }

    #[test]
    fn section_extraction() {
        let body =
            "# A\n\nintro\n\n## Rollback\n\nstep1\n\nstep2\n\n## Next\n\ntext\n\n# B\n\nlast";
        let rb = section(body, "rollback");
        let rb = rb.expect("rollback section should exist");
        assert!(
            rb.starts_with("## Rollback"),
            "must include heading line: {rb:?}"
        );
        assert!(rb.contains("step1"), "must include step1: {rb:?}");
        assert!(rb.contains("step2"), "must include step2: {rb:?}");
        assert!(!rb.contains("## Next"), "must stop before next heading");

        let a = section(body, "A");
        let a = a.expect("section A should exist");
        assert!(a.starts_with("# A"), "must start with # A: {a:?}");
        assert!(a.contains("## Rollback"), "A section spans until # B");
        assert!(!a.contains("# B"), "must stop before # B");

        assert_eq!(section(body, "zzz"), None);
    }

    #[test]
    fn fenced_hash_is_not_heading() {
        let body = "# A\n\n## Rollback\n\n```bash\n# stop service\nsystemctl stop x\n```\n\n## Next\n####### seven";
        assert_eq!(headings_of(body), vec!["A", "Rollback", "Next"]);
        let rb = section(body, "rollback").unwrap_or_default();
        assert!(
            rb.contains("systemctl stop x"),
            "section bi cat o comment bash: {rb:?}"
        );
        assert!(!rb.contains("## Next"));
        let id = RunbookId::parse("x/ops-runbook.md").expect("id");
        assert_eq!(title_of(&id, "```\n# not title\n```\nbody"), "ops-runbook");
    }
}
