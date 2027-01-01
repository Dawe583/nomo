//! Read-only snapshot of the terminal checkout, never a remote session's filesystem.
use std::{
    io::Read,
    process::{Command, Stdio},
};
fn read_git(root: &std::path::Path, args: &[&str]) -> Option<String> {
    let mut child = Command::new("git")
        .current_dir(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let ok = child
        .stdout
        .take()?
        .take(524289)
        .read_to_end(&mut bytes)
        .is_ok();
    if !ok || bytes.len() > 524288 {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if !child.wait().ok()?.success() {
        return None;
    }
    String::from_utf8(bytes).ok()
}
#[derive(Default)]
pub struct Snapshot {
    pub branch: String,
    pub status: String,
    pub tracked: Vec<String>,
    pub trees: Vec<String>,
    pub history: Vec<String>,
    pub changes: Vec<String>,
    pub refs: Vec<String>,
    pub paths: Vec<String>,
    pub pull_refs: Vec<String>,
    pub imports: Vec<String>,
}
pub fn snapshot(target: Option<String>, full: bool) -> Snapshot {
    let list = read_git(
        std::path::Path::new("."),
        &["worktree", "list", "--porcelain", "-z"],
    )
    .unwrap_or_default();
    let mut trees = Vec::new();
    let mut paths = Vec::new();
    for block in list.split("\0\0") {
        let mut lines = block.split('\0');
        let Some(path) = lines.next().and_then(|v| v.strip_prefix("worktree ")) else {
            continue;
        };
        let name = lines
            .find_map(|s| s.strip_prefix("branch refs/heads/"))
            .unwrap_or("detached");
        trees.push(format!(
            "{name}  {}",
            path.rsplit('/').next().unwrap_or(path)
        ));
        paths.push(path.to_string());
    }
    let root = target
        .as_deref()
        .filter(|v| paths.iter().any(|p| p == v))
        .unwrap_or(".");
    let git = |args: &[&str]| read_git(std::path::Path::new(root), args);

    let Some(raw) = git(&[
        "status",
        "--porcelain=v1",
        "--branch",
        "--untracked-files=normal",
    ]) else {
        return Snapshot::default();
    };
    let mut lines = raw.lines();
    let branch = lines
        .next()
        .unwrap_or("")
        .trim_start_matches("## ")
        .to_string();
    let mut staged = 0;
    let mut modified = 0;
    let mut new = 0;
    let mut changes = vec![];
    for row in lines {
        if row.starts_with("??") {
            new += 1
        } else if let [x, y, ..] = row.as_bytes() {
            staged += usize::from(*x != b' ');
            modified += usize::from(*y != b' ');
        }
        if changes.len() < 200 {
            changes.push(row.to_string())
        }
    }
    let history = git(&[
        "log",
        "--graph",
        "-15",
        "--format=%h %s",
        "--no-show-signature",
    ])
    .unwrap_or_default()
    .lines()
    .map(str::to_owned)
    .collect();
    let mut snapshot = Snapshot {
        branch,
        trees,
        paths,
        history,
        changes,
        status: format!("{staged} staged  {modified} unstaged  {new} untracked"),
        ..Default::default()
    };
    if !full {
        return snapshot;
    }
    snapshot.tracked = git(&["ls-files", "-z", "--cached"])
        .unwrap_or_default()
        .split_terminator('\0')
        .filter(|p| p.split('/').count() <= 40 && !p.chars().any(char::is_control))
        .take(1000)
        .map(str::to_owned)
        .collect();
    let refs = git(&[
        "branch",
        "--no-color",
        "--sort=-committerdate",
        "--format=%(HEAD) %(refname:short)  %(upstream:short) %(upstream:track)",
    ])
    .unwrap_or_default()
    .lines()
    .map(str::to_owned)
    .collect();
    let pull_refs = git(&[
        "for-each-ref",
        "--count=80",
        "--format=%(refname)  %(objectname:short)",
        "refs/pull/",
        "refs/remotes/*/pull/",
    ])
    .unwrap_or_default()
    .lines()
    .map(str::to_owned)
    .collect();
    // Import hints from committed text only. Never invoke parsers or package managers.
    let mut imports = std::collections::BTreeSet::new();
    if let Some(raw) = git(&[
        "grep",
        "-I",
        "--no-color",
        "--no-textconv",
        "-E",
        "^(pub )?use crate::|^import .* from |^from [a-zA-Z_]+ import ",
        "HEAD",
        "--",
        "*.rs",
        "*.ts",
        "*.tsx",
        "*.py",
    ]) {
        for line in raw.lines() {
            let Some((file, code)) = line.trim_start_matches("HEAD:").split_once(':') else {
                continue;
            };
            let module = if file.ends_with(".rs") {
                code.split_once("crate::")
                    .and_then(|(_, m)| m.split("::").next())
            } else if file.ends_with(".py") {
                code.split_whitespace().nth(1)
            } else {
                code.split_once(" from ")
                    .map(|(_, m)| m.trim_matches([';', '\'', '"']))
            };
            if let Some(m) = module.filter(|m| {
                !m.is_empty()
                    && m.len() < 120
                    && m.chars()
                        .all(|c| c.is_alphanumeric() || "_@./-".contains(c))
            }) {
                imports.insert(format!("{file} -> {m}"));
                if imports.len() == 200 {
                    break;
                }
            }
        }
    }
    snapshot.refs = refs;
    snapshot.pull_refs = pull_refs;
    snapshot.imports = imports.into_iter().collect();
    snapshot
}

/// Stream cadence from server timestamps. A replay without deltas has no rate.
#[derive(Default)]
pub struct Stream {
    prompt: Option<i64>,
    first: Option<i64>,
    last: Option<i64>,
    chars: usize,
}
impl Stream {
    pub fn record(&mut self, event: &crate::protocol::WireTranscriptEvent) {
        if event.kind == "user" {
            *self = Self {
                prompt: crate::render::parse_iso_ms(&event.at),
                ..Self::default()
            };
        } else if event.event_type.as_deref() == Some("message.delta") && !event.text.is_empty() {
            let Some(at) = crate::render::parse_iso_ms(&event.at) else {
                return;
            };
            if self.first.is_none() {
                self.first = Some(at)
            } else if self.last.is_none_or(|last| last <= at) {
                self.chars = self.chars.saturating_add(event.text.chars().count())
            } else {
                return;
            }
            self.last = Some(at);
        }
    }
    pub fn summary(&self) -> Option<String> {
        let first = self.first?;
        let mut labels = Vec::new();
        if let Some(wait) = self
            .prompt
            .and_then(|p| first.checked_sub(p))
            .filter(|n| *n >= 0)
        {
            labels.push(format!("First text {wait} ms"));
        }
        if let Some(ms) = self.last?.checked_sub(first).filter(|n| *n >= 250) {
            labels.push(format!(
                "{:.0} chars/s",
                self.chars as f64 * 1000. / ms as f64
            ));
        }
        (!labels.is_empty()).then(|| labels.join("  "))
    }
}

/// Manual refresh only. gh owns credentials. Never forward a local path or
/// a remote URL with embedded credentials to the GitHub CLI.
fn github_slug(remote: &str) -> Option<&str> {
    let path = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .into_iter()
    .find_map(|prefix| remote.trim().strip_prefix(prefix))?;
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    [owner, repo]
        .iter()
        .all(|v| {
            !v.is_empty()
                && !v.starts_with(['-', '.'])
                && v.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
        .then_some(path)
}

pub fn pull_requests() -> Vec<String> {
    let remote =
        read_git(std::path::Path::new("."), &["remote", "get-url", "origin"]).unwrap_or_default();
    let Some(slug) = github_slug(&remote) else {
        return vec!["No GitHub origin".into()];
    };
    let result = Command::new("gh")
        .args([
            "pr",
            "list",
            "--repo",
            &format!("github.com/{slug}"),
            "--limit",
            "30",
            "--state",
            "all",
            "--json",
            "number,state,isDraft,headRefName,baseRefName,title,additions,deletions",
        ])
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Some(rows) = result
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<Vec<serde_json::Value>>(&o.stdout).ok())
    else {
        return vec!["GitHub unavailable · check gh auth".into()];
    };
    if rows.is_empty() {
        return vec!["No pull requests".into()];
    }
    rows.into_iter()
        .map(|r| {
            format!(
                "#{}  {}  +{} -{}  {}  ·  {} → {}",
                r["number"],
                if r["isDraft"] == true && r["state"] == "OPEN" {
                    "DRAFT"
                } else {
                    r["state"].as_str().unwrap_or("?")
                },
                r["additions"],
                r["deletions"],
                r["title"].as_str().unwrap_or("?"),
                r["headRefName"].as_str().unwrap_or("?"),
                r["baseRefName"].as_str().unwrap_or("?")
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_github_origins() {
        assert_eq!(github_slug("git@github.com:org/demo.git"), Some("org/demo"));
        assert_eq!(github_slug("https://github.com/org/demo"), Some("org/demo"));
        for url in [
            "https://token@github.com/org/demo",
            "https://github.com/org/demo/other",
            "https://github.com/../repo",
            "https://github.com.evil/org/demo",
            "file:///tmp/checkout",
        ] {
            assert_eq!(github_slug(url), None);
        }
    }
    #[test]
    fn stream_requires_measured_intervals() {
        assert_eq!(Stream::default().summary(), None);
        let speed = Stream {
            prompt: Some(100),
            first: Some(440),
            last: Some(940),
            chars: 24,
        };
        assert_eq!(
            speed.summary().as_deref(),
            Some("First text 340 ms  48 chars/s")
        );
    }
}

pub fn pull_diff(number: u64) -> Result<String, String> {
    let remote =
        read_git(std::path::Path::new("."), &["remote", "get-url", "origin"]).unwrap_or_default();
    let slug = github_slug(&remote).ok_or("Missing GitHub origin")?;
    let result = Command::new("gh")
        .args([
            "pr",
            "diff",
            &number.to_string(),
            "--repo",
            &format!("github.com/{slug}"),
            "--color",
            "never",
        ])
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "Cannot start gh")?;
    if !result.status.success() {
        return Err("GitHub did not return this diff. Check gh auth and the PR size.".into());
    }
    String::from_utf8(result.stdout).map_err(|_| "Diff contains non-UTF-8 data".into())
}
