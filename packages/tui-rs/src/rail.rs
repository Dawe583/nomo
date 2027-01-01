//! Tool text helpers for the NOMO pipeline.
//!
//! Pure functions for sanitizing, redacting, and formatting tool output.
//! The transcript renderer is the only consumer, so redaction, output
//! extraction, and failure detection live in one place instead of being
//! reimplemented per card. Nothing here renders, reads the clock, or
//! touches the terminal.

use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Small text helpers (the TS layout.ts sanitizeText/stripAnsi pair, reduced to
// what the transcript renderer reads)
// ---------------------------------------------------------------------------

static ANSI_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new("\x1b\\[[0-9;:]*[A-Za-z]|\x1b\\][^\x07]*\x07").unwrap());

fn strip_ansi_regex() -> &'static regex::Regex {
    &ANSI_RE
}

/// The TS stripAnsi: terminal control sequences removed, never interpreted.
pub fn strip_ansi(value: &str) -> String {
    strip_ansi_regex().replace_all(value, "").into_owned()
}

/// The TS sanitizeText: control characters become spaces so one row of text
/// can never inject a terminal control or a second line.
pub fn sanitize_text(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

// ---------------------------------------------------------------------------
// Tool detail redaction exactly the intent of the TS redactToolDetail
// (run-activity.ts:11-40).
// ---------------------------------------------------------------------------

/// The multiline private-key block shape, shared by the collapsing and the
/// line-preserving redactions.
static KEY_BLOCK: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)",
    )
    .unwrap()
});

pub fn redact_tool_detail(value: &str) -> String {
    static TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9_]{12,}|xox[baprs]-[A-Za-z0-9-]{12,})\b").unwrap()
    });
    // Consume a bearer scheme with its credential. Otherwise the assignment
    // replaces only "Bearer", leaving the following value unrecognizable.
    static ASSIGNMENT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)\b((?:api[_-]?key|private[_-]?key|access[_-]?token|refresh[_-]?token|token|credential|secret|password|authorization)(?:\\?["'])?\s*[:=]\s*)(?:Bearer[ \t]+)?(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\s,;&}]+)"#,
        )
        .unwrap()
    });
    static AUTHORIZATION: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)\b(authorization(?:\\?["'])?\s*[:=]\s*)(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\r\n]*)"#,
        )
        .unwrap()
    });
    static BEARER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/-]+=*").unwrap());
    static QUERY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)([?&](?:api[_-]?key|private[_-]?key|token|secret|password)=)[^&\s]+",
        )
        .unwrap()
    });
    let mut text = strip_ansi(value);
    text = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(sanitize_text)
        .collect::<Vec<_>>()
        .join("\n");
    text = KEY_BLOCK
        .replace_all(&text, "[redacted private key block]")
        .into_owned();
    text = TOKENS.replace_all(&text, "[redacted]").into_owned();
    text = AUTHORIZATION
        .replace_all(&text, "$1[redacted]")
        .into_owned();
    text = ASSIGNMENT.replace_all(&text, "$1[redacted]").into_owned();
    text = BEARER.replace_all(&text, "Bearer [redacted]").into_owned();
    QUERY.replace_all(&text, "$1[redacted]").into_owned()
}

/// Redact secrets while preserving the recorded line count.
///
/// A multiline private-key block is masked as one placeholder line followed
/// by the block's original newlines, so a numbered preview keeps its source
/// line numbers and its "more lines" count. Every other secret is single
/// line and redacts through the normal path.
pub fn redact_tool_detail_lines(value: &str) -> String {
    let stripped = strip_ansi(value);
    let mut out = String::with_capacity(stripped.len());
    let mut last = 0;
    for block in KEY_BLOCK.find_iter(&stripped) {
        out.push_str(&redact_tool_detail(&stripped[last..block.start()]));
        // Every source line of the block gets a nonempty placeholder, so
        // `str::lines()` yields the same count even when the block ends at
        // EOF without a trailing newline (a trailing "\n" alone would drop
        // the last empty row). An unterminated block matches through `$` and
        // can swallow the original trailing LF; that terminator is preserved
        // separately and never counted as an interior line break.
        let matched = block.as_str();
        let (content, terminator) = match matched.strip_suffix('\n') {
            Some(content) => (content, "\n"),
            None => (matched, ""),
        };
        let lines = content.matches('\n').count() + 1;
        out.push_str("[redacted private key block]");
        for _ in 1..lines {
            out.push_str("\n[redacted]");
        }
        out.push_str(terminator);
        last = block.end();
    }
    out.push_str(&redact_tool_detail(&stripped[last..]));
    out
}

// ---------------------------------------------------------------------------
// Output text extraction exactly the TS toolOutputText.
// ---------------------------------------------------------------------------

pub fn tool_output_text(value: &serde_json::Value) -> Vec<String> {
    if let Some(text) = value.as_str() {
        return vec![text.to_string()];
    }
    if let Some(items) = value.as_array() {
        return items.iter().flat_map(tool_output_text).collect();
    }
    let Some(record) = value.as_object() else {
        return Vec::new();
    };
    if let Some(content) = record.get("content").and_then(|v| v.as_array()) {
        let texts: Vec<String> = content
            .iter()
            .filter_map(|block| {
                block
                    .as_object()
                    .and_then(|item| item.get("text"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .collect();
        if !texts.is_empty() {
            return texts;
        }
    }
    ["stdout", "output", "text", "message", "stderr"]
        .iter()
        .filter_map(|key| record.get(*key).and_then(|v| v.as_str()))
        .map(str::to_string)
        .collect()
}

/// A tool result that reports its own failure exactly the TS toolResultFailed.
pub fn tool_result_failed(payload: Option<&serde_json::Value>) -> bool {
    let Some(payload) = payload else { return false };
    if payload.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        return true;
    }
    if payload
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(|v| v.as_bool())
        == Some(true)
    {
        return true;
    }
    let status = payload
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    status == "failed" || status == "error"
}

// ---------------------------------------------------------------------------
// Tests for the retained helpers
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_ansi_removes_control_sequences() {
        assert_eq!(strip_ansi("\x1b[31mhello\x1b[0m"), "hello");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn sanitize_text_replaces_control_chars() {
        assert_eq!(sanitize_text("hello\nworld"), "hello world");
        assert_eq!(sanitize_text("a\tb"), "a b");
        assert_eq!(sanitize_text(""), "");
    }

    #[test]
    fn redact_tool_detail_hides_secrets() {
        let redacted = redact_tool_detail("token=sk-abcdefghijklmnop");
        assert!(!redacted.contains("sk-abcdefghijklmnop"));
        let bearer = redact_tool_detail("Bearer abcdefghijklmnop");
        assert_eq!(bearer, "Bearer [redacted]");
        let basic = redact_tool_detail("Authorization: Basic dXNlcjpwYXNz");
        assert!(!basic.contains("dXNlcjpwYXNz"));
        let bearer_header = redact_tool_detail("Authorization: Bearer abc.def");
        assert!(!bearer_header.contains("abc.def"));
        let json_input = serde_json::json!({"authorization": "Basic abc", "trace": "keep"});
        let json_str = serde_json::to_string(&json_input).unwrap();
        let redacted_json = redact_tool_detail(&json_str);
        assert!(!redacted_json.contains("Basic abc"), "{redacted_json}");
        assert!(
            redacted_json.contains("keep"),
            "a JSON neighbour stays readable: {redacted_json}"
        );
        let plain = redact_tool_detail("X-Trace: keep");
        assert_eq!(plain, "X-Trace: keep", "non-auth headers are untouched");
    }

    #[test]
    fn tool_result_failed_detects_errors() {
        // The signature takes a reference, so each payload stays bound
        // until its assertion has read it.
        let direct = serde_json::json!({"isError": true});
        assert!(tool_result_failed(Some(&direct)));
        let nested = serde_json::json!({"result": {"isError": true}});
        assert!(tool_result_failed(Some(&nested)));
        let failed = serde_json::json!({"status": "failed"});
        assert!(tool_result_failed(Some(&failed)));
        let errored = serde_json::json!({"status": "error"});
        assert!(tool_result_failed(Some(&errored)));
        let done = serde_json::json!({"status": "done"});
        assert!(!tool_result_failed(Some(&done)));
        assert!(!tool_result_failed(None));
        let empty = serde_json::json!({});
        assert!(!tool_result_failed(Some(&empty)));
    }

    #[test]
    fn tool_output_text_basic() {
        assert_eq!(
            tool_output_text(&serde_json::json!("raw text")),
            vec!["raw text"]
        );
        assert_eq!(
            tool_output_text(&serde_json::json!({"stdout": "hello"})),
            vec!["hello"]
        );
    }
}
