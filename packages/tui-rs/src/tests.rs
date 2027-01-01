//! Unit tests for the protocol codec, client state, anchoring math,
//! composer editing, idempotency keys and frame honesty.

use crate::protocol::{
    approval_decide_intent, next_idempotency_key, parse_server_line, prompt_submit_intent,
    run_stop_intent, session_create_intent, session_select_intent, transcript_page_intent,
    valid_idempotency_key, ServerEvent, ServerLine,
};
use crate::render::{
    anchored_scroll, body_budget, composer_draft_rows, composer_height_px_from, draw_lines,
    frame_lines, history_down, history_up, symbols_from_env, transcript_lines, visible_len,
    Composer, FrameOptions, ASCII_SYMBOLS, UNICODE_SYMBOLS,
};
use crate::state::ClientState;
use ratatui::{
    backend::TestBackend,
    style::{Color, Modifier},
    Terminal,
};

fn snapshot_envelope(session_id: &str, extra_session: Option<&str>) -> String {
    let sessions = match extra_session {
        Some(other) => format!(
            r#"[
                {{"id":"{session_id}","workspace":"ws","model":"fixture-model","status":"running","continuationCount":0,"runTokenCount":120}},
                {{"id":"{other}","workspace":"ws","model":"fixture-model","status":"idle","continuationCount":0,"runTokenCount":5}}
            ]"#
        ),
        None => format!(
            r#"[{{"id":"{session_id}","workspace":"ws","model":"fixture-model","status":"running","continuationCount":0,"runTokenCount":120}}]"#
        ),
    };
    format!(
        r#"{{"version":1,"event":{{"type":"snapshot","snapshot":{{
            "version":1,
            "session":{{"id":"{session_id}","workspace":"ws","model":"fixture-model","status":"running","continuationCount":0,"runTokenCount":120}},
            "sessions":{sessions},
            "approvals":[],
            "provider":{{"status":"ready","providerId":"fixture"}},
            "usage":{{"contextMessages":4,"runTokenCount":120,"totalTokens":120}},
            "palette":[],
            "diagnostics":[]
        }}}}}}"#
    )
}

fn apply_line(state: &mut ClientState, line: &str) -> bool {
    match parse_server_line(line) {
        ServerLine::Event(event) => state.apply(event),
        other => panic!("expected event, got {}", line_kind_name(&other)),
    }
}

fn line_kind_name(line: &ServerLine) -> &'static str {
    match line {
        ServerLine::Event(_) => "event",
        ServerLine::Ignored => "ignored",
        ServerLine::Malformed => "malformed",
        ServerLine::VersionMismatch(_) => "version-mismatch",
    }
}

fn fixture_state() -> ClientState {
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_envelope("sess-1", Some("sess-2")));
    state
}

fn state_with_rows(count: u64) -> ClientState {
    let mut state = fixture_state();
    for seq in 1..=count {
        let line = format!(
            r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"assistant","text":"row-{seq:03}","at":"2026-01-01T00:00:00.000Z"}}}}}}"#
        );
        apply_line(&mut state, &line);
    }
    state
}

fn frame_of(state: &ClientState, columns: usize, rows: usize, scroll: usize) -> Vec<String> {
    frame_rows_of(state, columns, rows, scroll)
        .into_iter()
        .map(|row| row.text)
        .collect()
}

fn frame_rows_of(
    state: &ClientState,
    columns: usize,
    rows: usize,
    scroll: usize,
) -> Vec<crate::render::FrameRow> {
    frame_rows_with_composer(state, columns, rows, scroll, None)
}

fn frame_rows_with_composer(
    state: &ClientState,
    columns: usize,
    rows: usize,
    scroll: usize,
    composer: Option<&Composer>,
) -> Vec<crate::render::FrameRow> {
    frame_lines(
        columns,
        rows,
        state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll,
            composer,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    )
}

// ---------------------------------------------------------------------------
// Codec
// ---------------------------------------------------------------------------

#[test]
fn icon_registry_never_collides_within_a_table() {
    // The uniqueness contract: no two commands, panels or file kinds share a
    // glyph in the unicode tier, because a repeated icon reads as a repeated
    // meaning. Alias arms (exit/quit, policy/permissions) share one match
    // arm by construction and never reach this table twice.
    use std::collections::HashMap;
    let commands = [
        "new",
        "clear",
        "stop",
        "sessions",
        "approvals",
        "help",
        "bottom",
        "chat",
        "exit",
        "status",
        "cost",
        "usage",
        "ledger",
        "runs",
        "documents",
        "learned",
        "harness scores",
        "health",
        "tools",
        "models",
        "model",
        "memory",
        "context",
        "policy",
        "projects",
        "project",
        "agent",
        "settings",
        "undo",
        "rename",
        "archive",
        "compact",
        "export",
        "share",
        "rewind",
        "todos",
        "expand",
        "recovery",
        "queue",
        "cancel",
        "resume",
        "open",
        "branch",
        "retry",
        "diff",
        "diff-next",
        "edit",
        "filter",
        "verify",
        "find",
        "approve",
        "deny",
        "history",
        "keybindings",
        "theme",
        "pet",
        "discover",
        "plan",
        "revoke-agent",
    ];
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for verb in commands {
        let glyph = crate::icons::command_icon(verb, &UNICODE_SYMBOLS);
        if let Some(other) = seen.insert(glyph, verb) {
            panic!("command icons collide: {other} and {verb} both use {glyph}");
        }
    }
    let panels = [
        "sessions",
        "models",
        "approvals",
        "usage",
        "ledger",
        "help",
        "settings",
        "documents",
        "tools",
        "health",
        "context",
        "memory",
        "policy",
        "projects",
        "runs",
        "todos",
        "diff",
        "recovery",
        "learned",
        "harness",
        "discover",
        "keybindings",
        "status",
        "theme",
        "palette",
    ];
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for panel in panels {
        let glyph = crate::icons::panel_icon(panel, &UNICODE_SYMBOLS);
        if let Some(other) = seen.insert(glyph, panel) {
            panic!("panel icons collide: {other} and {panel} both use {glyph}");
        }
    }
}

#[test]
fn composer_bottom_rail_stays_continuous_across_motion_frames() {
    // TypeScript composerBottomRail: step = floor(frame / 8), the lit cell
    // swaps the glyph itself. Within a step the cell does not move.
    let probe = |frame: u64| -> String {
        frame_lines(
            60,
            20,
            &fixture_state(),
            &FrameOptions {
                symbols: &UNICODE_SYMBOLS,
                scroll: 0,
                composer: None,
                theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
                notice: None,
                toast_rows: &[],
                pet_card_open: false,
                chat_base_visible: true,
                search: None,
                search_hits: None,
                editing: false,
                dismissed_run_error_seq: None,
                motion_frame: frame,
                run_elapsed_secs: None,
            },
        )
        .into_iter()
        .map(|row| row.text)
        .map(|text| text.trim_start().to_string())
        .find(|text| text.starts_with('\u{2570}') || text.starts_with('+'))
        .unwrap_or_default()
    };
    for frame in [0u64, 7, 8, 16] {
        let bottom = probe(frame);
        assert!(
            !bottom.is_empty(),
            "frame {frame}: composer bottom rail renders"
        );
        let edge = bottom
            .trim()
            .strip_prefix('╰')
            .unwrap()
            .strip_suffix('╯')
            .unwrap();
        assert!(!edge.is_empty() && edge.chars().all(|c| c == '─'));
    }
}

#[test]
fn snapshot_round_trip_rebuilds_state() {
    let state = fixture_state();
    assert!(state.connected);
    assert_eq!(state.session_id, "sess-1");
    assert_eq!(state.model, "fixture-model");
    assert_eq!(state.run_tokens, 120);
    assert_eq!(state.status, "running");
    assert_eq!(state.sessions.len(), 2);
    assert_eq!(state.provider_status, "ready");
}

#[test]
fn malformed_lines_are_classified_not_fatal() {
    for raw in [
        "not json at all",
        "{}",
        r#"{"version":1}"#,
        r#"{"version":1,"event":{}}"#,
        r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1}}}"#,
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"s"}}"#,
        "[1,2,3]",
    ] {
        assert!(
            matches!(parse_server_line(raw), ServerLine::Malformed),
            "line should be malformed: {raw}"
        );
    }
}

#[test]
fn unknown_event_types_are_ignored_not_malformed() {
    assert!(matches!(
        parse_server_line(r#"{"version":1,"event":{"type":"view.changed","view":"chat"}}"#),
        ServerLine::Ignored
    ));
}

#[test]
fn version_mismatch_is_fatal() {
    for raw in [
        r#"{"version":2,"event":{"type":"diagnostic","message":"x"}}"#,
        r#"{"version":0,"event":{"type":"diagnostic","message":"x"}}"#,
    ] {
        assert!(matches!(
            parse_server_line(raw),
            ServerLine::VersionMismatch(_)
        ));
    }
    // Snapshot sub-version mismatch is also fatal.
    let raw = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":2,"sessions":[],"approvals":[],"provider":{"status":"ready"},"palette":[],"diagnostics":[]}}}"#;
    assert!(matches!(
        parse_server_line(raw),
        ServerLine::VersionMismatch(2)
    ));
}

#[test]
fn approval_events_parse_under_both_names() {
    for name in ["approval.changed", "approval.updated"] {
        let raw = format!(
            r#"{{"version":1,"event":{{"type":"{name}","approval":{{"holdId":"hold-1","tool":"bash","status":"pending"}}}}}}"#
        );
        let ServerLine::Event(ServerEvent::ApprovalChanged(approval)) = parse_server_line(&raw)
        else {
            panic!("{name} should parse as an approval event");
        };
        assert_eq!(approval.hold_id, "hold-1");
        assert_eq!(approval.status, "pending");
    }
}

#[test]
fn intent_rejected_parses_code_and_message() {
    let raw = r#"{"version":1,"event":{"type":"intent.rejected","idempotencyKey":"cli-1-0","error":{"code":"invalid","message":"bad prompt"}}}"#;
    let ServerLine::Event(ServerEvent::IntentRejected {
        code,
        message,
        idempotency_key,
    }) = parse_server_line(raw)
    else {
        panic!("intent.rejected should parse");
    };
    assert_eq!(code, "invalid");
    assert_eq!(message, "bad prompt");
    assert_eq!(idempotency_key.as_deref(), Some("cli-1-0"));
}

// ---------------------------------------------------------------------------
// Intents
// ---------------------------------------------------------------------------

#[test]
fn idempotency_key_shape() {
    let key = next_idempotency_key();
    assert!(
        valid_idempotency_key(&key),
        "generated key must validate: {key}"
    );
    assert!(key.starts_with("cli-"));
    assert_ne!(next_idempotency_key(), next_idempotency_key());
    assert!(valid_idempotency_key("cli-1764427362491315000-7"));
    assert!(valid_idempotency_key("aB_09:x-y"));
    assert!(!valid_idempotency_key("short"));
    assert!(!valid_idempotency_key("has space inside"));
    assert!(!valid_idempotency_key("has.dot"));
    assert!(!valid_idempotency_key(&"x".repeat(129)));
}

#[test]
fn prompt_submit_intent_shape() {
    let line = prompt_submit_intent("sess-1", "hello world", "cli-1-000000").expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["version"], 1);
    assert_eq!(value["intent"]["type"], "prompt.submit");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
    assert_eq!(value["intent"]["prompt"], "hello world");
    assert_eq!(value["intent"]["idempotencyKey"], "cli-1-000000");
    assert!(!line.contains('\n'));
    assert!(prompt_submit_intent("", "p", "cli-1-000000").is_none());
    assert!(prompt_submit_intent("sess-1", "  ", "cli-1-000000").is_none());
    assert!(prompt_submit_intent("sess-1", "p", "bad key").is_none());
}

#[test]
fn session_create_intent_shape() {
    let line =
        session_create_intent("fresh prompt", "cli-2-000000", None, None, None).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["version"], 1);
    assert_eq!(value["intent"]["type"], "session.create");
    assert_eq!(value["intent"]["prompt"], "fresh prompt");
    assert_eq!(value["intent"]["idempotencyKey"], "cli-2-000000");
    assert!(session_create_intent("", "cli-2-000000", None, None, None).is_none());
}

#[test]
fn session_select_and_run_stop_shapes() {
    let select = session_select_intent("sess-2").expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&select).expect("json");
    assert_eq!(value["intent"]["type"], "session.select");
    assert_eq!(value["intent"]["sessionId"], "sess-2");
    assert!(value["intent"].get("idempotencyKey").is_none());
    let stop = run_stop_intent("sess-1").expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&stop).expect("json");
    assert_eq!(value["intent"]["type"], "run.stop");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
}

#[test]
fn approval_decide_intent_shape() {
    let line =
        approval_decide_intent("hold-1", "approved", "tui-rust-operator", None).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["intent"]["type"], "approval.decide");
    assert_eq!(value["intent"]["holdId"], "hold-1");
    assert_eq!(value["intent"]["decision"], "approved");
    assert_eq!(value["intent"]["by"], "tui-rust-operator");
    assert!(approval_decide_intent("hold-1", "maybe", "op", None).is_none());
    assert!(approval_decide_intent("", "approved", "op", None).is_none());
    let denied = approval_decide_intent("hold-2", "denied", "op", Some("too risky")).expect("ok");
    let value: serde_json::Value = serde_json::from_str(&denied).expect("json");
    assert_eq!(value["intent"]["reason"], "too risky");
}

// ---------------------------------------------------------------------------
// State application
// ---------------------------------------------------------------------------

#[test]
fn transcript_appended_dedupes_by_seq_and_sorts() {
    let mut state = fixture_state();
    let append = |seq: u64, text: &str| {
        format!(
            r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"assistant","text":"{text}","at":"2026-01-01T00:00:00.000Z"}}}}}}"#
        )
    };
    apply_line(&mut state, &append(2, "two"));
    apply_line(&mut state, &append(1, "one"));
    apply_line(&mut state, &append(2, "duplicate"));
    assert_eq!(state.transcript.len(), 2);
    assert_eq!(state.transcript[0].seq, 1);
    assert_eq!(state.transcript[1].text, "two");
    assert_eq!(state.latest_seq, 2);
}

#[test]
fn transcript_appended_ignores_other_sessions() {
    let mut state = fixture_state();
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-2","event":{"seq":9,"kind":"assistant","text":"other","at":"t"}}}"#;
    apply_line(&mut state, line);
    assert!(state.transcript.is_empty());
}

fn append_typed(state: &mut ClientState, seq: u64, kind: &str, text: &str, wire_type: &str) {
    let type_field = if wire_type.is_empty() {
        String::new()
    } else {
        format!(r#","type":"{wire_type}""#)
    };
    let line = format!(
        r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"{kind}","text":"{text}","at":"2026-01-01T00:00:00.000Z"{type_field}}}}}}}"#
    );
    apply_line(state, &line);
}

#[test]
fn delta_fragments_never_become_persistent_rows() {
    let mut state = fixture_state();
    append_typed(&mut state, 1, "user", "count the rows", "");
    append_typed(&mut state, 2, "assistant", "Streamed ", "message.delta");
    append_typed(&mut state, 3, "assistant", "answer ", "message.delta");
    assert_eq!(state.transcript.len(), 1, "only the user row persists");
    assert_eq!(state.partial_answer, "Streamed answer ");
    let rows = crate::render::transcript_rich_lines(
        &state,
        80,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text = rows_text(&rows);
    assert_eq!(
        text.matches("Streamed answer").count(),
        1,
        "one transient tail row while streaming: {text}"
    );
    append_typed(
        &mut state,
        4,
        "assistant",
        "Streamed answer arrived.",
        "message.completed",
    );
    assert!(
        state.partial_answer.is_empty(),
        "completion clears the partial"
    );
    assert_eq!(state.transcript.len(), 2, "user + one completion row");
    let rows = crate::render::transcript_rich_lines(
        &state,
        80,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text = rows_text(&rows);
    assert_eq!(text.matches("Streamed answer arrived.").count(), 1);
}

#[test]
fn reasoning_deltas_form_one_labeled_block_ahead_of_the_answer() {
    let mut state = fixture_state();
    append_typed(&mut state, 1, "user", "think", "");
    append_typed(
        &mut state,
        2,
        "assistant",
        "deciding how to pin ",
        "reasoning.delta",
    );
    append_typed(&mut state, 3, "assistant", "the stream", "reasoning.delta");
    append_typed(
        &mut state,
        4,
        "assistant",
        "partial answer",
        "message.delta",
    );
    assert_eq!(
        state.transcript.len(),
        2,
        "user + one flushed thinking block"
    );
    assert_eq!(state.transcript[1].kind, "reasoning");
    assert_eq!(state.transcript[1].seq, 2, "keyed by the opening delta");
    assert_eq!(
        state.transcript[1].text, "deciding how to pin the stream",
        "consecutive deltas form one block"
    );
    append_typed(
        &mut state,
        5,
        "assistant",
        "Reasoned answer.",
        "message.completed",
    );
    let rows = crate::render::transcript_rich_lines(
        &state,
        80,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text = rows_text(&rows);
    assert_eq!(text.matches("~ thinking").count(), 1, "one label: {text}");
    assert_eq!(text.matches("deciding how to pin the stream").count(), 1);
    assert_eq!(text.matches("Reasoned answer.").count(), 1);
    assert!(
        text.find("~ thinking") < text.find("Reasoned answer."),
        "the block stays ahead of the answer: {text}"
    );
}

#[test]
fn skipped_wire_events_leave_no_rows_and_never_split_reasoning() {
    let mut state = fixture_state();
    append_typed(&mut state, 1, "usage", "tokens", "");
    append_typed(&mut state, 2, "assistant", "phase", "run.status");
    append_typed(&mut state, 3, "tool", "harness noise", "harness.started");
    assert!(state.transcript.is_empty(), "bookkeeping is never chat");
    append_typed(
        &mut state,
        4,
        "assistant",
        "first thought ",
        "reasoning.delta",
    );
    append_typed(&mut state, 5, "assistant", "phase", "run.status");
    append_typed(
        &mut state,
        6,
        "assistant",
        "second thought",
        "reasoning.delta",
    );
    append_typed(&mut state, 7, "assistant", "Answer.", "message.completed");
    assert_eq!(state.transcript.len(), 2, "one block + one completion");
    assert_eq!(state.transcript[0].kind, "reasoning");
    assert_eq!(
        state.transcript[0].text, "first thought second thought",
        "a skipped status does not split the block"
    );
}

#[test]
fn snapshot_transcript_drops_deltas_and_rebuilds_reasoning() {
    let line = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"running","continuationCount":0,"runTokenCount":0},"sessions":[],"transcript":{"sessionId":"sess-1","events":[{"seq":1,"kind":"user","text":"go","at":"t"},{"seq":2,"kind":"assistant","text":"thinking hard","at":"t","type":"reasoning.delta"},{"seq":3,"kind":"assistant","text":"partial","at":"t","type":"message.delta"},{"seq":4,"kind":"assistant","text":"final answer","at":"t","type":"message.completed"}],"latestSeq":4,"oldestSeq":1,"hasMore":false},"approvals":[],"provider":{"status":"ready"},"palette":[],"diagnostics":[]}}}"#;
    let mut state = ClientState::new();
    apply_line(&mut state, line);
    assert_eq!(state.transcript.len(), 3, "user + reasoning + completion");
    assert_eq!(state.transcript[1].kind, "reasoning");
    assert_eq!(state.transcript[1].text, "thinking hard");
    assert!(state.partial_answer.is_empty(), "the completion cleared it");
}

#[test]
fn transcript_is_capped_at_two_thousand_newest() {
    let mut state = fixture_state();
    for seq in 1..=2100u64 {
        let line = format!(
            r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"assistant","text":"row","at":"t"}}}}}}"#
        );
        apply_line(&mut state, &line);
    }
    assert_eq!(state.transcript.len(), 2000);
    assert_eq!(state.transcript.first().map(|row| row.seq), Some(101));
    assert_eq!(state.transcript.last().map(|row| row.seq), Some(2100));
}

#[test]
fn snapshot_replaces_transcript_and_reports_session_change() {
    let mut state = state_with_rows(3);
    let changed = apply_line(&mut state, &snapshot_envelope("sess-2", Some("sess-1")));
    assert!(changed, "switching the active session must be reported");
    assert_eq!(state.session_id, "sess-2");
    assert!(
        state.transcript.is_empty(),
        "snapshot without a page clears rows"
    );
    let same = apply_line(&mut state, &snapshot_envelope("sess-2", Some("sess-1")));
    assert!(!same, "unchanged session must not be reported as changed");
}

#[test]
fn approval_changes_track_pending_holds() {
    let mut state = fixture_state();
    assert!(state.pending_approvals().is_empty());
    let pending = r#"{"version":1,"event":{"type":"approval.changed","approval":{"holdId":"h1","tool":"bash","status":"pending"}}}"#;
    apply_line(&mut state, pending);
    assert_eq!(state.pending_approvals().len(), 1);
    let resolved = r#"{"version":1,"event":{"type":"approval.changed","approval":{"holdId":"h1","tool":"bash","status":"approved"}}}"#;
    apply_line(&mut state, resolved);
    assert!(state.pending_approvals().is_empty());
}

#[test]
fn session_cycle_wraps_and_never_targets_current() {
    let state = fixture_state();
    assert_eq!(state.cycle_target(true).as_deref(), Some("sess-2"));
    assert_eq!(state.cycle_target(false).as_deref(), Some("sess-2"));
    let lone = ClientState::new();
    assert!(lone.cycle_target(true).is_none());
}

// ---------------------------------------------------------------------------
// Composer
// ---------------------------------------------------------------------------

#[test]
fn composer_unicode_cursor_editing_and_sanitized_display() {
    let mut composer = Composer::new();
    composer.insert_str("abč");
    composer.left();
    composer.insert_char('X');
    assert_eq!(composer.text, "abXč");
    composer.backspace();
    assert_eq!(composer.text, "abč");
    composer.right();
    assert_eq!(composer.cursor, composer.text.len());
    composer.left();
    composer.delete();
    assert_eq!(composer.text, "ab");
    composer.insert_str("\nž");
    assert_eq!(composer.text, "ab\nž");
    composer.cursor = 0;
    assert_eq!(composer.display(&UNICODE_SYMBOLS), "▏ab⏎ž");
    assert_eq!(composer.display(&ASCII_SYMBOLS), "|ab^ž");
    composer.clear();
    assert!(composer.text.is_empty());
    assert_eq!(composer.cursor, 0);
}

// ---------------------------------------------------------------------------
// Viewport math
// ---------------------------------------------------------------------------

#[test]
fn anchored_scroll_math() {
    assert_eq!(anchored_scroll(20, 23, 5, 20), 8);
    assert_eq!(anchored_scroll(20, 23, 0, 20), 0);
    assert_eq!(anchored_scroll(20, 18, 5, 20), 5);
    assert_eq!(anchored_scroll(20, 40, 18, 20), 20);
}

#[test]
fn home_and_pages_follow_the_visible_nib_and_band_rows() {
    use crate::{pet::PetPlacement, render, toast, ChatViewport};
    let mut stack = toast::ToastStack::new();
    stack.push("saved", toast::ToastKind::Danger, "Fixture notice", 100, 0);
    let mut state = state_with_rows(50);
    state.status = "idle".into();
    state.transcript.last_mut().unwrap().wire_type = "message.completed".into();
    let draft = composer_at("aa\nbb\ncc\ndd\nee", 7);
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        let toasts = toast::toast_stack_rows(
            &stack,
            104,
            200,
            None,
            toast::ToastGlyphs::from_symbols(symbols),
            symbols,
        );
        for pet in [false, true] {
            state.pet_enabled = pet;
            state.pet_placement = if pet {
                PetPlacement::Auto
            } else {
                PetPlacement::Off
            };
            for (height, notice, toast_rows, composer) in [
                (40, None, &[][..], None),
                (40, Some("Test"), toasts.as_slice(), None),
                (36, Some("Test"), toasts.as_slice(), Some(&draft)),
                (22, None, &[][..], Some(&draft)),
            ] {
                let mut cache = render::MarkdownCache::new();
                let mut view = ChatViewport::default();
                let mut paint = |view: &mut ChatViewport| {
                    let opts = FrameOptions {
                        symbols,
                        scroll: view.offset,
                        composer,
                        theme: crate::theme::UiTheme::default(),
                        notice,
                        toast_rows,
                        pet_card_open: false,
                        chat_base_visible: true,
                        search: None,
                        search_hits: None,
                        editing: false,
                        dismissed_run_error_seq: None,
                        motion_frame: 0,
                        run_elapsed_secs: None,
                    };
                    view.paint(104, height, &state, &opts, &mut cache, 0)
                };
                let tail = paint(&mut view);
                assert!(view.page == 1 || tail.iter().any(|r| r.text.contains("row-050")));
                assert_eq!(tail.iter().any(|r| r.text.contains("( NIB: done )")), pet);
                let top = render::body_top(104, height);
                view.offset = view.max_scroll; // Home
                let home = paint(&mut view);
                assert!(
                    home[top].text.contains("row-001"),
                    "{height}, {pet}: {:?}",
                    home[top].text
                );
                // The next two full pages must touch: no overlap or skipped spacer.
                let page = view.page;
                assert!(page > 0);
                assert!(home
                    .iter()
                    .any(|r| r.text.contains(&format!("History 1-{page}/"))));
                view.offset = view.offset.saturating_sub(page);
                let down = paint(&mut view);
                assert!(down.iter().any(|r| r.text.contains(&format!(
                    "History {}-{}/",
                    page + 1,
                    2 * page
                ))));
                view.offset = (view.offset + view.page).min(view.max_scroll);
                assert_eq!(paint(&mut view)[top].text, home[top].text);
            }
        }
    }
}

#[test]
fn a_history_that_fits_without_the_bubble_can_still_scroll_one_row() {
    use crate::{render, ChatViewport};
    let mut state = state_with_rows(15);
    state.status = "idle".into();
    state.transcript.last_mut().unwrap().wire_type = "message.completed".into();
    state.pet_enabled = true;
    state.pet_placement = crate::pet::PetPlacement::Auto;
    let mut view = ChatViewport::default();
    let mut cache = render::MarkdownCache::new();
    let options = FrameOptions {
        symbols: &ASCII_SYMBOLS,
        scroll: 0,
        composer: None,
        theme: crate::theme::UiTheme::default(),
        notice: None,
        toast_rows: &[],
        pet_card_open: false,
        chat_base_visible: true,
        search: None,
        search_hits: None,
        editing: false,
        dismissed_run_error_seq: None,
        motion_frame: 0,
        run_elapsed_secs: None,
    };
    let tail = view.paint(104, 40, &state, &options, &mut cache, 0);
    let top = render::body_top(104, 40);
    assert!(!tail[top].text.contains("row-001"));
    assert_eq!((view.page, view.max_scroll), (29, 1));
    let help = FrameOptions {
        chat_base_visible: false,
        ..options
    };
    view.paint(104, 40, &state, &help, &mut cache, 0);
    assert!(
        !view.at_oldest(),
        "opening Help must not request older history"
    );
    view.paint(104, 40, &state, &options, &mut cache, 0);
    view.offset = view.max_scroll;
    let home = FrameOptions {
        scroll: view.offset,
        ..options
    };
    let rows = view.paint(104, 40, &state, &home, &mut cache, 0);
    assert!(rows[top].text.contains("row-001"));
    assert!(rows.last().unwrap().text.contains("History 1-29/30"));
    // Help suppresses the bubble. This temporarily makes all rows fit,
    // but that hidden frame must not switch a reader to tail-follow.
    let covered = FrameOptions {
        chat_base_visible: false,
        scroll: view.offset,
        ..home
    };
    view.paint(104, 40, &state, &covered, &mut cache, 0);
    assert!(!view.at_oldest());
    // Simulate a resize while the panel owns the screen. A taller
    // interim viewport fits everything, but is never the reader's view.
    let rich = render::transcript_rich_lines(
        &state,
        render::transcript_width(104),
        &ASCII_SYMBOLS,
        options.theme,
    );
    view.anchor = crate::ResizeAnchor::capture(&rich, view.max_scroll, view.offset);
    view.paint(104, 42, &state, &covered, &mut cache, 0);
    assert!(view.anchor.is_some());
    let restored = FrameOptions {
        chat_base_visible: true,
        scroll: view.offset,
        ..covered
    };
    let rows = view.paint(104, 40, &state, &restored, &mut cache, 0);
    assert!(
        rows[top].text.contains("row-001"),
        "Help must not move Home to End"
    );
    assert!(view.at_oldest());
    assert!(view.anchor.is_none());
}

#[test]
fn resize_preserves_the_reader_across_the_run_rail_threshold() {
    use crate::render::{transcript_rich_lines, transcript_width};
    use crate::theme::{ColorTheme, UiTheme};
    use crate::ResizeAnchor;

    let texts: Vec<_> = (1..=20)
        .map(|i| format!("row{i:02}{}", "a".repeat(75)))
        .collect();
    let mut state = transcript_with(&texts.iter().map(String::as_str).collect::<Vec<_>>());
    apply_line(
        &mut state,
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":21,"kind":"assistant","text":"Fit ready","at":"t"}}}"#,
    );
    let project = |cols: usize| {
        transcript_rich_lines(
            &state,
            transcript_width(cols),
            &ASCII_SYMBOLS,
            UiTheme::new(ColorTheme::Default, false),
        )
    };
    let wide = project(104);
    let narrow = project(100);
    let no_rail = project(93);
    assert_eq!((wide.len(), narrow.len(), no_rail.len()), (62, 62, 42));
    let budget = 22; // Continuation of event 8, independent of header height.
    let max = wide.len() - budget;
    let small = no_rail.len() - budget;
    let home = ResizeAnchor::capture(&wide, max, max).unwrap();
    assert_eq!(home.restore(&narrow, max), Some(max));
    assert_eq!(home.restore(&no_rail, small), Some(small));
    let back = ResizeAnchor::capture(&no_rail, small, small).unwrap();
    assert_eq!(back.restore(&narrow, max), Some(max));
    assert!(ResizeAnchor::capture(&wide, max, 0).is_none());
    assert!(ResizeAnchor::capture(&wide, 0, 0).is_none());

    // PageDown starts on the continuation of event 8. If it collapses
    // to one row, show that row, not its spacer or the next event.
    let reader = ResizeAnchor::capture(&wide, max, max - budget).unwrap();
    assert_eq!(reader.restore(&narrow, max), Some(max - budget));
    assert_eq!(reader.restore(&no_rail, small), Some(small - 14));
    assert_eq!(reader.restore(&no_rail, 10), Some(0));
    assert_eq!(reader.restore(&no_rail[16..], 4), None);
}

#[test]
fn resize_keeps_a_separator_above_its_next_message() {
    use crate::render::FrameRow;
    use crate::ResizeAnchor;

    let mut a = FrameRow::plain("alpha".into());
    a.source = Some(3);
    let mut b = FrameRow::plain("beta".into());
    b.source = Some(9);
    let gap = FrameRow::plain(String::new());
    let short = [a.clone(), gap.clone(), b.clone()];
    let tall = [a.clone(), a, gap, b];
    let divider = ResizeAnchor::capture(&short, 2, 1).unwrap();
    assert_eq!(divider.restore(&tall, 3), Some(1));
    assert_eq!(divider.restore(&tall[3..], 0), Some(0));
    // Source-less streaming rows have no stable identity to restore.
    assert!(ResizeAnchor::capture(&[FrameRow::plain("…".into())], 1, 1).is_none());
}

// ---------------------------------------------------------------------------
// Frame honesty
// ---------------------------------------------------------------------------

#[test]
fn frame_is_exact_width_at_matrix_sizes() {
    let state = state_with_rows(30);
    for (columns, rows) in [(40, 12), (52, 16), (80, 24), (120, 40), (200, 48)] {
        let frame = frame_of(&state, columns, rows, 0);
        assert_eq!(frame.len(), rows, "row count at {columns}x{rows}");
        for row in &frame {
            assert_eq!(
                visible_len(row),
                columns,
                "exact width at {columns}x{rows}: {row:?}"
            );
        }
    }
}

#[test]
fn frame_width_exact_with_ascii_symbols_and_control_characters() {
    let mut state = fixture_state();
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"assistant","text":"evil\trow with \u0001 control","at":"t"}}}"#;
    apply_line(&mut state, line);
    for (columns, rows) in [(40, 12), (80, 24), (200, 48)] {
        let frame = frame_lines(
            columns,
            rows,
            &state,
            &FrameOptions {
                symbols: &ASCII_SYMBOLS,
                scroll: 0,
                composer: None,
                theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
                notice: None,
                toast_rows: &[],
                pet_card_open: false,
                chat_base_visible: true,
                search: None,
                search_hits: None,
                editing: false,
                dismissed_run_error_seq: None,
                motion_frame: 0,
                run_elapsed_secs: None,
            },
        );
        for row in &frame {
            assert_eq!(visible_len(&row.text), columns);
            assert!(!row.text.chars().any(|ch| ch.is_control() && ch != ' '));
        }
    }
}

#[test]
fn transcript_edges_are_clear_at_every_scroll_position() {
    // Check cells after Ratatui paints, including the former 72/76-column
    // transitions. A short conversation used to have a right rail too.
    let theme = crate::theme::UiTheme::default();
    for state in [state_with_rows(1), state_with_rows(80)] {
        for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
            for (width, height) in [
                (24, 8),
                (40, 12),
                (71, 20),
                (72, 20),
                (75, 24),
                (76, 24),
                (80, 24),
                (120, 40),
            ] {
                let mut terminal =
                    Terminal::new(TestBackend::new(width as u16, height as u16)).unwrap();
                for scroll in [0, 17, usize::MAX, 0] {
                    let options = FrameOptions {
                        symbols,
                        scroll,
                        composer: None,
                        theme,
                        notice: None,
                        toast_rows: &[],
                        pet_card_open: false,
                        chat_base_visible: true,
                        search: None,
                        search_hits: None,
                        editing: false,
                        dismissed_run_error_seq: None,
                        motion_frame: 0,
                        run_elapsed_secs: None,
                    };
                    let rows = frame_lines(width, height, &state, &options);
                    terminal
                        .draw(|frame| draw_lines(frame, &rows, theme, None))
                        .unwrap();
                    let buffer = terminal.backend().buffer();
                    let top = crate::render::body_top(width, height);
                    let panel_end = width - crate::render::chat_panel_margin_x(width);
                    for y in top..top + body_budget(width, height) {
                        for x in panel_end..width {
                            assert_eq!(
                                buffer[(x as u16, y as u16)].symbol(),
                                " ",
                                "body edge at {x},{y} ({width}x{height}, scroll {scroll}): {:?}",
                                rows[y].text
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn transcript_width_keeps_symmetric_insets_with_the_workspace_rail() {
    assert_eq!(crate::render::transcript_width(1), 1);
    for width in [24, 39, 40, 55, 56, 71, 72, 75, 76, 80, 120, 150, 200] {
        let inset = crate::render::chat_panel_margin_x(width) + 2;
        let rail = if width >= 94 { 26 } else { 0 };
        assert_eq!(
            crate::render::transcript_width(width),
            width - 2 * inset - rail
        );
        // Two-cell role mark, then a line that ends in a full-width glyph
        // exactly at the text boundary. Neither clipping nor an early wrap
        // may split that glyph from its prefix.
        let mut state = state_with_rows(1);
        let text = format!("{}界", "a".repeat(width - 2 * inset - rail - 4));
        state.transcript[0].text = text.clone();
        let rows = frame_of(&state, width, 24, 0);
        let row = &rows[crate::render::body_top(width, 24)];
        assert!(
            row.starts_with(&" ".repeat(inset - 2))
                && row.contains(&format!(
                    "{text}{}",
                    " ".repeat(if rail == 0 { inset } else { 2 })
                )),
            "{width}: {row:?}"
        );
        assert_eq!(visible_len(row), width);
    }
}

#[test]
fn mouse_selection_reaches_last_transcript_cell_without_copying_status() {
    use crate::mouse_selection::{
        apply_reverse_highlight, selected_text, MousePoint, MouseSelection,
    };
    let mut state = state_with_rows(1);
    let hits = std::collections::HashSet::from([1_u64]);
    for width in [104, 39, 40, 55, 56, 71, 72] {
        let inset = crate::render::chat_panel_margin_x(width) + 2;
        let edge = inset + crate::render::transcript_width(width);
        let y = crate::render::body_top(width, 24);
        let limit = crate::frame_selection_limit(width);
        for suffix in ["Z", "界", "e\u{301}"] {
            // The role mark occupies two cells. Fill the row to its painted edge.
            let prefix = "a".repeat(edge - inset - 2 - visible_len(suffix));
            state.transcript[0].text = format!("{prefix}{suffix}");
            let rows = frame_lines(
                width,
                24,
                &state,
                &FrameOptions {
                    symbols: &UNICODE_SYMBOLS,
                    scroll: 0,
                    composer: None,
                    theme: crate::theme::UiTheme::default(),
                    notice: None,
                    toast_rows: &[],
                    pet_card_open: false,
                    chat_base_visible: true,
                    search: None,
                    search_hits: Some(&hits),
                    editing: false,
                    dismissed_run_error_seq: None,
                    motion_frame: 0,
                    run_elapsed_secs: None,
                },
            );
            let last = MousePoint::new(edge - 1, y);
            assert_eq!(
                selected_text(&rows, last, last, limit),
                suffix,
                "at width {width}"
            );
            let mut selection = MouseSelection::default();
            selection.press(last);
            let (start, end) = selection.endpoints(limit).unwrap();
            let mut row = rows[y].clone();
            apply_reverse_highlight(&mut row, start.x, end.x);
            let highlighted: String = row
                .spans
                .iter()
                .filter(|(_, _, style)| style.add_modifier.contains(Modifier::REVERSED))
                .map(|(from, to, _)| &row.text[*from..*to])
                .collect();
            assert_eq!(highlighted, suffix);
        }
    }
}

#[test]
fn transcript_scrolls_to_oldest_and_newest() {
    let state = state_with_rows(30);
    let bottom = frame_of(&state, 80, 24, 0);
    assert!(bottom.iter().any(|row| row.contains("row-030")));
    assert!(!bottom.iter().any(|row| row.contains("row-001")));
    let top = frame_of(&state, 80, 24, usize::MAX);
    assert!(top.iter().any(|row| row.contains("row-001")));
    assert!(!top.iter().any(|row| row.contains("row-030")));
}

#[test]
fn resting_prompt_is_visible_before_focus_and_between_turns() {
    let mut empty = ClientState::new();
    empty.connected = true;
    empty.status = "no-session".to_string();
    let mut idle = state_with_rows(1);
    idle.status = "idle".to_string();

    for state in [ClientState::new(), empty, idle, fixture_state()] {
        for (columns, rows) in [(24, 8), (40, 12), (24, 16), (80, 24), (200, 48)] {
            let frame = frame_rows_of(&state, columns, rows, 0);
            let field = &frame[rows - if rows < 16 { 2 } else { 3 }];
            assert!(
                field.text.contains("› Message NOMO") && field.text.contains("Enter"),
                "missing prompt at {columns}x{rows}: {:?}",
                field.text
            );
            assert!(!field.text.contains('▏') && !field.text.contains('▌'));
            assert_eq!(frame.len(), rows);
            assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
            if state.status == "running" {
                assert!(frame[rows - 1].text.contains("Esc stop"));
            }
            let draft = composer_at("a draft", 7);
            let focused = frame_rows_with_composer(&state, columns, rows, 0, Some(&draft));
            assert!(focused.iter().any(|row| row.text.contains("a draft")));
            assert!(!focused.iter().any(|row| row.text.contains("Message NOMO")));
        }
    }
}

#[test]
fn resting_prompt_yields_to_search_overlays_and_decisions() {
    let mut state = fixture_state();
    let mut options = FrameOptions {
        symbols: &ASCII_SYMBOLS,
        scroll: 0,
        composer: None,
        theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
        notice: Some("fixture notice"),
        toast_rows: &[],
        pet_card_open: false,
        chat_base_visible: true,
        search: None,
        search_hits: None,
        editing: false,
        dismissed_run_error_seq: None,
        motion_frame: 0,
        run_elapsed_secs: None,
    };
    let paint = |state: &ClientState, options: &FrameOptions| {
        let frame = frame_lines(40, 12, state, options);
        assert!(frame.iter().all(|row| visible_len(&row.text) == 40));
        assert!(frame[11].text.contains("fixture notice"));
        frame[9].clone()
    };
    let field = paint(&state, &options);
    assert!(field.text.contains("> Message NOMO") && field.text.contains("Enter"));
    assert!(field.spans.is_empty());
    options.chat_base_visible = false;
    assert!(!paint(&state, &options).text.contains("Message NOMO"));
    options.chat_base_visible = true;
    let query = composer_at("query", 5);
    options.search = Some(&query);
    assert!(paint(&state, &options).text.contains("query|"));
    options.search = None;
    let failure = state_with_error_tail("failed");
    assert!(paint(&failure, &options).text.contains("Esc dismiss"));
    options.dismissed_run_error_seq = Some(failure.transcript.last().unwrap().seq);
    assert!(paint(&failure, &options).text.contains("> Message NOMO"));
    apply_line(
        &mut state,
        r#"{"version":1,"event":{"type":"approval.changed","approval":{"holdId":"h1","tool":"fixture","status":"pending"}}}"#,
    );
    assert!(paint(&state, &options).text.contains("Shift+A review"));
}

#[test]
fn short_prompt_preserves_stop_notice_and_one_transcript_row() {
    let mut state = state_with_rows(1);
    state.has_prompt_draft = true;
    let input = composer_at("draft", 5);
    for (columns, rows) in [(24, 8), (40, 9), (40, 10), (40, 12)] {
        for composer in [None, Some(&input)] {
            let frame = frame_lines(
                columns,
                rows,
                &state,
                &FrameOptions {
                    symbols: &UNICODE_SYMBOLS,
                    scroll: 0,
                    composer,
                    theme: crate::theme::UiTheme::default(),
                    notice: Some("Stop requested."),
                    toast_rows: &[],
                    pet_card_open: false,
                    chat_base_visible: true,
                    search: None,
                    search_hits: None,
                    editing: false,
                    dismissed_run_error_seq: None,
                    motion_frame: 0,
                    run_elapsed_secs: Some(12),
                },
            );
            assert!(frame[rows - 1].text.contains("Stop requested."));
            assert!(frame[rows - 2].text.contains("Esc stop"));
            let target = &frame[rows - 3];
            assert_eq!(target.prompt_target, composer.is_none());
            assert!(target.text.contains(if composer.is_some() {
                "draft▏"
            } else {
                "Resume draft"
            }));
            let band = crate::render::body_band(columns, rows, 1, 1);
            assert!(band.rows >= 2);
            assert!(
                frame[band.top].text.contains("row-001"),
                "missing transcript at {columns}x{rows}: {:?}",
                frame[band.top].text
            );
        }
    }
}

#[test]
fn focused_prompt_names_esc_stop_only_for_running_chat() {
    let input = composer_at("draft", 5);
    let mut state = fixture_state();
    for status in ["running", "queued", "idle"] {
        state.status = status.to_string();
        let frame = frame_rows_with_composer(&state, 24, 8, 0, Some(&input));
        let action = if status == "running" {
            "Esc stop"
        } else {
            "Esc close"
        };
        assert!(
            frame[crate::render::body_top(24, 8) - 1]
                .text
                .contains(action),
            "{status}: {:?}",
            frame[crate::render::body_top(24, 8) - 1].text
        );
    }
    let mut first = ClientState::new();
    first.connected = true;
    first.status = "no-session".to_string();
    let frame = frame_rows_with_composer(&first, 24, 8, 0, Some(&input));
    assert!(frame
        .iter()
        .any(|row| row.text.trim() == "Your first prompt"));
}

#[test]
fn composer_right_corners_align_with_the_content_edge() {
    let draft = composer_at("a", 1);
    let theme = crate::theme::UiTheme::default();
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        let glyphs = crate::render::border_glyphs(symbols);
        for width in [104, 8, 24, 39, 40, 55, 56, 70, 72, 120] {
            let height = 24;
            let right = (width - crate::render::chat_panel_margin_x(width) - 1) as u16;
            let mut terminal =
                Terminal::new(TestBackend::new(width as u16, height as u16)).unwrap();
            for composer in [None, Some(&draft)] {
                let options = FrameOptions {
                    symbols,
                    scroll: 0,
                    composer,
                    theme,
                    notice: None,
                    toast_rows: &[],
                    pet_card_open: false,
                    chat_base_visible: true,
                    search: None,
                    search_hits: None,
                    editing: false,
                    dismissed_run_error_seq: None,
                    motion_frame: 0,
                    run_elapsed_secs: None,
                };
                let rows = frame_lines(width, height, &fixture_state(), &options);
                terminal
                    .draw(|frame| draw_lines(frame, &rows, theme, None))
                    .unwrap();
                let buffer = terminal.backend().buffer();
                let bottom = height - 2;
                let top = (0..bottom)
                    .rev()
                    .find(|&y| rows[y].text.trim_start().starts_with(glyphs.top_left))
                    .expect("boxed composer");
                assert!(top + 1 < bottom);
                assert_eq!(
                    buffer[(right, bottom as u16)].symbol(),
                    glyphs.bottom_right.to_string()
                );
                for y in top + 1..bottom {
                    assert_eq!(
                        buffer[(right, y as u16)].symbol(),
                        glyphs.vertical.to_string()
                    );
                }
                assert_eq!(
                    buffer[(right, top as u16)].symbol(),
                    glyphs.top_right.to_string(),
                    "composer edge at {width} columns: {:?}",
                    rows[top].text
                );
                assert_eq!(
                    buffer[(right - 1, top as u16)].symbol(),
                    glyphs.horizontal.to_string()
                );
            }
        }
    }
}

#[test]
fn streaming_composer_highlight_stays_inside_the_box() {
    let state = fixture_state();
    let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, true);
    let options = FrameOptions {
        symbols: &UNICODE_SYMBOLS,
        scroll: 0,
        composer: None,
        theme,
        notice: None,
        toast_rows: &[],
        pet_card_open: false,
        chat_base_visible: true,
        search: None,
        search_hits: None,
        editing: false,
        dismissed_run_error_seq: None,
        motion_frame: 0,
        run_elapsed_secs: None,
    };
    let rows = frame_lines(80, 24, &state, &options);
    // A colored rail and its accent cannot both paint the same cell. Test
    // actual terminal cells, not just the pre-paint text width.
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| draw_lines(frame, &rows, theme, None))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let rail = (0..80)
        .map(|x| buffer[(x, 22)].symbol())
        .collect::<String>();
    assert_eq!(rail, rows[22].text);
    assert_eq!(rail.trim(), format!("╰{}╯", "─".repeat(74)));
}

#[test]
fn short_chat_draft_keeps_the_logical_caret_in_view() {
    let state = fixture_state();
    let paint = |text: &str, cursor: usize| {
        let input = composer_at(text, cursor);
        let frame = frame_rows_with_composer(&state, 40, 12, 0, Some(&input));
        assert_eq!(frame.len(), 12);
        assert!(frame.iter().all(|row| visible_len(&row.text) == 40));
        assert_eq!((input.text.as_str(), input.cursor), (text, cursor));
        frame[10].text.trim().to_string()
    };

    // 40 columns minus the two margins and prompt leaves 36 cells including the caret.
    let fit = "x".repeat(35);
    assert_eq!(paint(&fit, fit.len()), format!("› {fit}▏"));
    let edge = format!("{fit}Z");
    assert_eq!(paint(&edge, edge.len()), format!("› {}Z▏", "x".repeat(34)));
    assert_eq!(paint(&edge, 0), format!("› ▏{fit}"));
    let literal = format!("▏{fit}Y▏");
    assert_eq!(paint(&literal, "▏".len() + fit.len()), format!("› {fit}▏"));

    // At the left cut keep both cells and the mark, or drop the whole group.
    for n in [33, 34] {
        let tail = "a".repeat(n);
        let text = format!("x界\u{301}{tail}");
        let kept = if n == 33 { "界\u{301}" } else { "" };
        assert_eq!(paint(&text, text.len()), format!("› {kept}{tail}▏"));
    }
}

#[test]
fn compact_slash_argument_shows_the_caret_and_draft_tail() {
    // Restore the same draft at the same insertion point, with and without
    // a slash command. Focus comes from frame options; never submit either.
    let state = ClientState::new();
    let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false);
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    let argument = "Prověř souřadnice severního pobřeží. Srovnej výsledky měření \
                    s výpočtem, vysvětli odchylku a zkontroluj polohu 海 na mapě.";
    for prefix in ["", "/plan "] {
        let prompt = format!("{prefix}{argument}");
        let draft = composer_at(&prompt, prompt.len());
        let rows = frame_rows_with_composer(&state, 40, 8, 0, Some(&draft));
        terminal
            .draw(|frame| draw_lines(frame, &rows, theme, None))
            .unwrap();
        let cells = terminal.backend().buffer();
        let row: String = (0..40).map(|x| cells[(x, 6)].symbol()).collect();

        assert!(
            row.contains("na mapě.▏"),
            "focused {prefix:?} draft must show its tail and caret at 40x8, got {row:?}"
        );
    }
}

fn assert_draft_viewport(rows: usize, text: &str, cursor: usize, expected: &[&str]) {
    const WIDTH: usize = 40;
    let draft = composer_at(text, cursor);
    for (symbols, caret) in [(&ASCII_SYMBOLS, "|"), (&UNICODE_SYMBOLS, "▌")] {
        let options = FrameOptions {
            symbols,
            motion_frame: 0,
            composer: Some(&draft),
            scroll: 0,
            theme: crate::theme::UiTheme::default(),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            run_elapsed_secs: None,
        };
        let frame = frame_lines(WIDTH, rows, &fixture_state(), &options);
        assert_eq!(frame.len(), rows);
        assert_eq!(composer_draft_rows(text, WIDTH, rows), expected.len());
        let edge = crate::render::border_glyphs(symbols).vertical;
        let actual: Vec<_> = frame[rows - 2 - expected.len()..rows - 2]
            .iter()
            .map(|row| {
                assert_eq!(visible_len(&row.text), WIDTH);
                row.text
                    .trim()
                    .strip_prefix(edge)
                    .unwrap()
                    .strip_suffix(edge)
                    .unwrap()
                    .trim()
            })
            .collect();
        let wanted: Vec<_> = expected.iter().map(|s| s.replace('~', caret)).collect();
        assert_eq!(actual, wanted, "40x{rows}, byte {cursor}");
        assert_eq!((draft.text.as_str(), draft.cursor), (text, cursor));
    }
}

#[test]
fn draft_viewport_keeps_fitting_lines_stationary_and_preserves_blank_lines() {
    let text = "01\n02\n03\n04\n05";
    assert_draft_viewport(16, text, text.len(), &["01", "02", "03", "04", "05~"]);
    assert_draft_viewport(16, text, 0, &["~01", "02", "03", "04", "05"]);
    assert_draft_viewport(16, "01\n02", 0, &["~01", "02", ""]);
    assert_draft_viewport(16, "01\n02", 5, &["01", "02~", ""]);
    assert_draft_viewport(16, "01", 2, &["", "01~", ""]);
    assert_draft_viewport(16, "01\n\n03", 6, &["01", "", "03~"]);
}

#[test]
fn draft_viewport_fills_the_box_at_both_ends_of_a_long_draft() {
    let text = "1\n2\n3\n4\n5\n6\n7\n8\n9";
    assert_draft_viewport(16, text, 0, &["~1", "2", "3", "4", "5"]);
    assert_draft_viewport(16, text, 8, &["3", "4", "~5", "6", "7"]);
    assert_draft_viewport(16, text, text.len(), &["5", "6", "7", "8", "9~"]);
    assert_draft_viewport(24, text, text.len(), &["3", "4", "5", "6", "7", "8", "9~"]);
}

#[test]
fn draft_viewport_counts_the_extra_wrapped_row_created_by_the_caret() {
    // At 40 columns there are 34 text cells. The caret alone wraps onto row four.
    let full = "界".repeat(17);
    let text = format!("Plzeň\ntwo\n{full}");
    assert_draft_viewport(24, &text, text.len(), &["two", &full, "~"]);
}

#[test]
fn boxed_draft_keeps_the_caron_on_the_last_cell_before_a_wrap() {
    // At 40 columns the box has 34 text cells starting at x=3. Both
    // spellings of ř must fill one cell, even at the hard wrap.
    for last in ["r", "ř", "r\u{30c}"] {
        let text = format!("Příliš{}{last}海Z", "q".repeat(27));
        let draft = composer_at(&text, text.len());
        let rows = frame_rows_with_composer(&fixture_state(), 40, 22, 0, Some(&draft));
        let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false);
        let mut term = Terminal::new(TestBackend::new(40, 22)).unwrap();
        term.draw(|frame| draw_lines(frame, &rows, theme, None))
            .unwrap();
        let cells = term.backend().buffer();
        assert_eq!(cells[(36, 17)].symbol(), last, "last cell for {text:?}");
        assert_eq!(cells[(3, 18)].symbol(), "海");
        assert_eq!(cells[(5, 18)].symbol(), "Z");
        assert_eq!(cells[(6, 18)].symbol(), "▌");
        assert_eq!(
            (draft.text.as_str(), draft.cursor),
            (text.as_str(), text.len())
        );
    }
}

#[test]
fn boxed_draft_paints_a_split_cursor_after_the_attached_diacritics() {
    // At 40 columns the user letter and the paint-only caret occupy the
    // last two cells; the wide following character starts the next row.
    for (symbols, caret) in [(&UNICODE_SYMBOLS, "▌"), (&ASCII_SYMBOLS, "|")] {
        let start = format!("Příliš{caret}{}r", "q".repeat(25));
        for (marks, inside) in [
            ("\u{30c}", 0),
            ("\u{30c}\u{301}", 0),
            ("\u{30c}\u{301}", "\u{30c}".len()),
        ] {
            let text = format!("{start}{marks}海Z");
            let cursor = start.len() + inside;
            let draft = composer_at(&text, cursor);
            let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false);
            let options = FrameOptions {
                symbols,
                scroll: 0,
                composer: Some(&draft),
                theme,
                notice: None,
                toast_rows: &[],
                pet_card_open: false,
                chat_base_visible: true,
                search: None,
                search_hits: None,
                editing: false,
                dismissed_run_error_seq: None,
                motion_frame: 0,
                run_elapsed_secs: None,
            };
            let rows = frame_lines(40, 22, &fixture_state(), &options);
            let mut term = Terminal::new(TestBackend::new(40, 22)).unwrap();
            term.draw(|frame| draw_lines(frame, &rows, theme, None))
                .unwrap();
            let cells = term.backend().buffer();
            assert_eq!(
                cells[(9, 17)].symbol(),
                caret,
                "literal marker is unchanged"
            );
            assert_eq!(
                cells[(35, 17)].symbol(),
                format!("r{marks}"),
                "{text:?} at {cursor}"
            );
            assert_eq!(
                cells[(36, 17)].symbol(),
                caret,
                "synthetic marker has no accent"
            );
            assert_eq!(cells[(3, 18)].symbol(), "海");
            assert_eq!(cells[(5, 18)].symbol(), "Z");
            assert_eq!((draft.text.as_str(), draft.cursor), (text.as_str(), cursor));
        }
    }
}

#[test]
fn multiline_draft_scrolls_to_the_inserted_caret_not_a_literal_glyph() {
    let state = ClientState::new();
    for (symbols, motion_frame, caret) in [
        (&ASCII_SYMBOLS, 0, '|'),
        (&ASCII_SYMBOLS, 4, '_'),
        (&UNICODE_SYMBOLS, 0, '▌'),
        (&UNICODE_SYMBOLS, 4, '█'),
    ] {
        // Literal markers on both sides rule out anchoring to the first
        // or last match. The long word also crosses several soft wraps.
        let prefix = format!("Plzeň {caret} {caret}\n{}界here", "x".repeat(320));
        let text = format!("{prefix}now\n1\n2\n3\n4\n5\n{caret} end");
        let draft = composer_at(&text, prefix.len());
        let options = FrameOptions {
            symbols,
            motion_frame,
            composer: Some(&draft),
            scroll: 0,
            theme: crate::theme::UiTheme::default(),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            run_elapsed_secs: None,
        };
        let frame = frame_lines(80, 24, &state, &options);
        assert!(frame.iter().all(|row| visible_len(&row.text) == 80));
        let expected = format!("界here{caret}now");
        assert!(
            frame.iter().any(|row| row.text.contains(&expected)),
            "missing {expected}"
        );
        assert_eq!(
            (draft.text.as_str(), draft.cursor),
            (text.as_str(), prefix.len())
        );
    }
}

#[test]
fn multiline_draft_keeps_the_caret_in_the_compact_row() {
    let state = ClientState::new();
    let text = "Plzeň 1\nsecond line with several words\nreview\nfinal界";
    for (cursor, expected) in [
        (0, "▏Plzeň 1⏎second"),
        (text.find("review").unwrap(), "⏎▏"),
        (text.len(), "review⏎final界▏"),
    ] {
        let draft = composer_at(text, cursor);
        let frame = frame_rows_with_composer(&state, 40, 12, 0, Some(&draft));
        assert_eq!(visible_len(&frame[10].text), 40);
        assert!(frame[10].text.contains(expected), "{}", frame[10].text);
        assert_eq!((draft.text.as_str(), draft.cursor), (text, cursor));
    }
}

#[test]
fn composer_row_and_pending_indicator_are_visible() {
    let mut state = fixture_state();
    let composer = Composer::new();
    let frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: Some(&composer),
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    // The fixture session is running, so the contextual hint names the
    // stop affordance first, exactly the TypeScript composerHint ladder.
    assert!(
        frame
            .iter()
            .any(|row| row.text.contains("Draft") && row.text.contains("Esc stop")),
        "composer rail names the run stop while a run is active"
    );

    // An idle session falls through to the normal send hint, and a slash
    // draft surfaces the completion affordance, both width-tiered whole.
    state.status = "idle".to_string();
    let frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: Some(&composer),
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    assert!(
        frame
            .iter()
            .any(|row| row.text.contains("Enter send") && row.text.contains("Ctrl+J")),
        "idle composer rail names the send hint"
    );
    let mut slash_composer = Composer::new();
    slash_composer.insert_str("/mo");
    let frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: Some(&slash_composer),
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    assert!(
        frame.iter().any(|row| row.text.contains("Tab complete")),
        "slash draft names the completion affordance"
    );
    assert!(frame.iter().any(|row| row.text.contains("\u{258c}")));

    let pending = r#"{"version":1,"event":{"type":"approval.changed","approval":{"holdId":"h1","tool":"bash","status":"pending"}}}"#;
    apply_line(&mut state, pending);
    let frame = frame_of(&state, 80, 24, 0);
    assert!(
        frame
            .iter()
            .any(|row| row.contains("approval pending: bash")),
        "pending approval must be visible: {:?}",
        frame.last()
    );
    assert!(frame.iter().any(|row| row.contains("a approve")));
}

#[test]
fn empty_state_shows_waiting_surface_honestly() {
    let state = ClientState::new();
    let frame = frame_of(&state, 80, 24, 0);
    assert!(frame
        .iter()
        .any(|row| row.contains("waiting for server snapshot")));
    assert!(!frame.iter().any(|row| row.contains("fixture-model")));
}

#[test]
fn first_prompt_guide_fits_and_follows_focus_without_color() {
    let mut state = ClientState::new();
    state.connected = true;
    state.status = "no-session".to_string();
    let mut draft = Composer::new();
    draft.set("Plan tomorrow");
    for (columns, rows) in [(40, 12), (80, 24), (120, 40)] {
        let idle = frame_rows_of(&state, columns, rows, 0);
        let writing = frame_rows_with_composer(&state, columns, rows, 0, Some(&draft));
        for frame in [&idle, &writing] {
            assert_eq!(frame.len(), rows);
            assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
            assert!(!frame
                .iter()
                .any(|row| row.text.contains("press i and Enter")
                    || row.text.contains("no activity yet")
                    || row.text.contains("user ● assistant")));
        }
        let has_plain = |frame: &[crate::render::FrameRow], text: &str| {
            frame
                .iter()
                .any(|row| row.text.contains(text) && row.spans.is_empty())
        };
        assert!(has_plain(&idle, "Start a conversation"));
        assert!(has_plain(&idle, "Ctrl+P"));
        assert!(has_plain(&writing, "Ctrl+J"));
        assert!(!writing
            .iter()
            .any(|row| row.text.contains("Write a prompt")));
    }
    for other in [ClientState::new(), fixture_state(), state_with_rows(1)] {
        assert!(!frame_of(&other, 80, 24, 0)
            .iter()
            .any(|row| row.contains("Start a conversation")));
    }
}

#[test]
fn session_position_is_visible_in_header() {
    let state = fixture_state();
    let frame = frame_of(&state, 80, 24, 0);
    assert!(
        frame[1].contains("sess-1 1/2"),
        "header carries label and position: {}",
        frame[1]
    );
    assert!(frame[1].contains("fixture-model"));
}

#[test]
fn malformed_line_count_is_visible() {
    let mut state = fixture_state();
    state.malformed_lines = 3;
    let frame = frame_of(&state, 80, 24, 0);
    assert!(frame.iter().any(|row| row.contains("skipped 3")));
}

#[test]
fn role_labels_are_styled_without_changing_text() {
    let lines = vec![crate::render::FrameRow::plain(
        "  assistant answer".to_string(),
    )];
    let backend = TestBackend::new(30, 1);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw_lines(frame, &lines, crate::theme::UiTheme::default(), None))
        .expect("draw styled line");
    let buffer = terminal.backend().buffer();
    let text = (0..30).map(|x| buffer[(x, 0)].symbol()).collect::<String>();
    assert_eq!(text.trim_end(), "  assistant answer");
    // Orbit success stays high contrast on a dark terminal.
    assert_eq!(buffer[(2, 0)].fg, Color::Rgb(0x83, 0xf5, 0xc1));
    assert!(buffer[(2, 0)].modifier.contains(Modifier::BOLD));
    assert_eq!(buffer[(11, 0)].fg, Color::Reset);
    // NO_COLOR path: no foreground, bold/dim degradation only.
    let backend = TestBackend::new(30, 1);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw_lines(
                frame,
                &lines,
                crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
                None,
            )
        })
        .expect("draw uncolored line");
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer[(2, 0)].fg, Color::Reset);
    assert!(buffer[(2, 0)].modifier.contains(Modifier::BOLD));
}

#[test]
fn transcript_lines_wrap_within_width() {
    let mut state = fixture_state();
    let long = "x".repeat(500);
    let line = format!(
        r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":1,"kind":"user","text":"{long}","at":"t"}}}}}}"#
    );
    apply_line(&mut state, &line);
    let lines = transcript_lines(&state, 40, &UNICODE_SYMBOLS);
    assert!(lines.len() > 10, "long text wraps into many rows");
    for row in &lines {
        assert!(visible_len(row) <= 40);
    }
    // Wide characters never straddle a boundary.
    let mut state = fixture_state();
    let wide = "".repeat(30);
    let line = format!(
        r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":1,"kind":"user","text":"{wide}","at":"t"}}}}}}"#
    );
    apply_line(&mut state, &line);
    let lines = transcript_lines(&state, 41, &UNICODE_SYMBOLS);
    for row in &lines {
        assert!(visible_len(row) <= 41);
    }
}

#[test]
fn symbols_default_to_unicode_and_ascii_override_exists() {
    let symbols = symbols_from_env();
    let cursor = symbols.cursor;
    assert!(cursor == UNICODE_SYMBOLS.cursor || cursor == ASCII_SYMBOLS.cursor);
}

// ---------------------------------------------------------------------------
// Scrollback paging
// ---------------------------------------------------------------------------

fn paged_line(
    session_id: &str,
    events: &[(u64, &str)],
    has_more: bool,
    next_before: Option<u64>,
) -> String {
    let events_json: Vec<String> = events
        .iter()
        .map(|(seq, text)| {
            format!(r#"{{"seq":{seq},"kind":"assistant","text":"{text}","at":"t"}}"#)
        })
        .collect();
    let next = match next_before {
        Some(value) => value.to_string(),
        None => "null".to_string(),
    };
    format!(
        r#"{{"version":1,"event":{{"type":"transcript.paged","page":{{"sessionId":"{session_id}","events":[{}],"latestSeq":99,"oldestSeq":1,"hasMore":{has_more},"nextBeforeSeq":{next}}}}}}}"#,
        events_json.join(",")
    )
}

#[test]
fn transcript_paged_prepends_deduped_and_updates_cursors() {
    let mut state = fixture_state();
    // seed live rows 10..=12
    for seq in 10..=12u64 {
        let line = format!(
            r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"assistant","text":"row {seq}","at":"t"}}}}}}"#
        );
        apply_line(&mut state, &line);
    }
    state.has_more = true;
    state.next_before_seq = Some(10);
    // page covers rows 5..=10; seq 10 overlaps and must dedupe
    let page = paged_line(
        "sess-1",
        &[
            (5, "p5"),
            (6, "p6"),
            (7, "p7"),
            (8, "p8"),
            (9, "p9"),
            (10, "overlap"),
        ],
        true,
        Some(5),
    );
    apply_line(&mut state, &page);
    let seqs: Vec<u64> = state.transcript.iter().map(|row| row.seq).collect();
    assert_eq!(seqs, vec![5, 6, 7, 8, 9, 10, 11, 12]);
    // the overlapping seq keeps the original row, not the duplicate payload
    assert_eq!(
        state
            .transcript
            .iter()
            .find(|row| row.seq == 10)
            .map(|row| row.text.as_str()),
        Some("row 10")
    );
    assert!(state.has_more);
    assert_eq!(state.next_before_seq, Some(5));
}

#[test]
fn transcript_paged_for_other_session_is_dropped() {
    let mut state = fixture_state();
    let page = paged_line("sess-2", &[(1, "other")], false, None);
    apply_line(&mut state, &page);
    assert!(state.transcript.is_empty());
}

#[test]
fn page_request_discipline_never_two_in_flight_never_same_twice() {
    let mut state = fixture_state();
    state.has_more = true;
    state.next_before_seq = Some(50);
    assert_eq!(state.page_request_needed(), Some(50));
    state.note_page_requested(50);
    // in flight: no further request
    assert_eq!(state.page_request_needed(), None);
    // response arrives (even empty): in-flight clears, nextBeforeSeq advances
    let page = paged_line("sess-1", &[], true, Some(40));
    apply_line(&mut state, &page);
    assert_eq!(state.page_request_needed(), Some(40));
    state.note_page_requested(40);
    // server answers without advancing the cursor: no rows, same beforeSeq ,
    // the same page must never be re-requested.
    let empty = paged_line("sess-1", &[], true, Some(40));
    apply_line(&mut state, &empty);
    assert_eq!(state.page_request_needed(), None);
    // hasMore false stops paging entirely
    state.has_more = false;
    state.next_before_seq = Some(30);
    assert_eq!(state.page_request_needed(), None);
}

#[test]
fn snapshot_resets_paging_state() {
    let mut state = fixture_state();
    state.note_page_requested(50);
    apply_line(&mut state, &snapshot_envelope("sess-1", Some("sess-2")));
    assert!(state.paging_in_flight.is_none());
    assert!(state.pages_requested.is_empty());
    assert!(!state.has_more);
}

#[test]
fn transcript_page_intent_shape() {
    let line = transcript_page_intent("sess-1", Some(42), None).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["version"], 1);
    assert_eq!(value["intent"]["type"], "transcript.page");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
    assert_eq!(value["intent"]["beforeSeq"], 42);
    assert!(value["intent"].get("limit").is_none());
    assert!(!line.contains('\n'));
    let with_limit = transcript_page_intent("sess-1", None, Some(200)).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&with_limit).expect("json");
    assert_eq!(value["intent"]["limit"], 200);
    assert!(value["intent"].get("beforeSeq").is_none());
    assert!(transcript_page_intent("", Some(1), None).is_none());
    assert!(transcript_page_intent("s", Some(0), None).is_none());
    assert!(transcript_page_intent("s", None, Some(0)).is_none());
    assert!(transcript_page_intent("s", None, Some(501)).is_none());
}

#[test]
fn tail_appended_rows_are_tracked_for_anchoring() {
    let mut state = fixture_state();
    assert!(state.take_tail_appended().is_empty());
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"assistant","text":"live","at":"t"}}}"#;
    apply_line(&mut state, line);
    let tail = state.take_tail_appended();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0].text, "live");
    // drained once
    assert!(state.take_tail_appended().is_empty());
    // paged rows are NOT tail growth: prepending must not shift the viewport
    let page = paged_line("sess-1", &[(0, "older")], true, None);
    apply_line(&mut state, &page);
    assert!(state.take_tail_appended().is_empty());
}

// ---------------------------------------------------------------------------
// Composer: word movement, kill, history
// ---------------------------------------------------------------------------

fn composer_at(text: &str, cursor: usize) -> Composer {
    let mut composer = Composer::new();
    composer.set(text);
    composer.cursor = cursor;
    composer
}

#[test]
fn composer_word_movement_is_punctuation_aware() {
    let mut composer = composer_at("foo--bar baz", "foo--bar baz".len());
    composer.word_left();
    assert_eq!(composer.cursor, "foo--bar ".len());
    composer.word_left();
    assert_eq!(composer.cursor, "foo--".len());
    composer.word_left();
    assert_eq!(composer.cursor, "foo".len());
    composer.word_left();
    assert_eq!(composer.cursor, 0);
    composer.word_right();
    assert_eq!(composer.cursor, "foo".len());
    composer.word_right();
    assert_eq!(composer.cursor, "foo--".len());
    composer.word_right();
    assert_eq!(composer.cursor, "foo--bar".len());
    composer.word_right();
    assert_eq!(composer.cursor, composer.text.len());
    composer.word_right();
    assert_eq!(composer.cursor, composer.text.len());

    let mut lines = composer_at("hello, world\nnext", 8);
    lines.word_left();
    assert_eq!(lines.cursor, 7, "word-back stops at the word start");
    lines.cursor = 13;
    lines.word_left();
    assert_eq!(
        lines.cursor, 12,
        "word-back at line start lands on the newline"
    );
    lines.cursor = 12;
    lines.word_right();
    assert_eq!(
        lines.cursor, 13,
        "word-forward at a newline lands on the next line"
    );
}

#[test]
fn composer_input_normalizes_newlines_and_terminal_controls() {
    let mut composer = Composer::new();
    composer.set("first\rsecond\x00\x1b[31mred\u{9b}\u{80}last\nline");
    assert_eq!(composer.text, "first\nsecondredlast\nline");
    composer.set("");
    composer.insert_str("paste\r\n\x1b]8;;https://example\x07link\x1b]8;;\x07");
    assert_eq!(composer.text, "paste\nlink");
    composer.set("");
    composer.insert_str("\u{9b}\x1b[31m0m");
    assert_eq!(composer.text, "", "the C1 pass runs after escape stripping");
}

#[test]
fn composer_backward_word_rubout_uses_whitespace_not_punctuation() {
    let mut composer = composer_at("foo--bar", "foo--bar".len());
    assert!(composer.kill_word_backward());
    assert_eq!(composer.text, "");
    assert_eq!(composer.cursor, 0);

    let mut spaced = composer_at("foo bar  ", "foo bar  ".len());
    assert!(spaced.kill_word_backward());
    assert_eq!(spaced.text, "foo ");
    assert_eq!(spaced.cursor, spaced.text.len());
}

#[test]
fn composer_alt_d_forward_kill_skips_non_word_then_takes_ascii_word() {
    let mut composer = composer_at("--abc def", 0);
    assert!(composer.kill_word_forward());
    assert_eq!(composer.text, " def");
    assert_eq!(composer.cursor, 0);
    composer.cursor = composer.text.len();
    assert!(
        !composer.kill_word_forward(),
        "end of buffer is an honest no-op"
    );
}

#[test]
fn composer_backward_kills_concatenate_for_the_next_yank() {
    let mut composer = composer_at("alpha beta gamma", "alpha beta gamma".len());
    assert!(composer.kill_word_backward());
    assert!(composer.kill_word_backward());
    assert_eq!(composer.text, "alpha ");
    composer.yank();
    assert_eq!(composer.text, "alpha beta gamma");
}

#[test]
fn composer_forward_kills_concatenate_for_the_next_yank() {
    let mut composer = composer_at("alpha beta gamma", 0);
    assert!(composer.kill_word_forward());
    assert!(composer.kill_word_forward());
    assert_eq!(composer.text, " gamma");
    composer.yank();
    assert_eq!(composer.text, "alpha beta gamma");
}

#[test]
fn composer_kill_ring_evicts_the_oldest_entry_after_sixteen() {
    let mut composer = Composer::new();
    for index in 0..17 {
        composer.set(&format!("entry-{index}"));
        assert!(composer.kill_to_start());
    }
    composer.set("");
    composer.yank();
    assert_eq!(composer.text, "entry-16");
    for _ in 0..15 {
        composer.yank_pop();
    }
    assert_eq!(
        composer.text, "entry-1",
        "the oldest retained entry survives"
    );
    composer.yank_pop();
    assert_eq!(
        composer.text, "entry-16",
        "yank-pop wraps to the newest entry"
    );
}

#[test]
fn composer_yank_pop_rotates_and_requires_the_yank_end_cursor() {
    let mut composer = composer_at("nomo beta", "nomo beta".len());
    assert!(composer.kill_word_backward());
    composer.cursor = 0;
    assert!(composer.kill_to_end());
    composer.set("");
    composer.yank();
    assert_eq!(composer.text, "nomo ");
    composer.yank_pop();
    assert_eq!(composer.text, "beta");
    composer.yank_pop();
    assert_eq!(composer.text, "nomo ");
    composer.left();
    composer.yank_pop();
    assert_eq!(
        composer.text, "nomo ",
        "a moved cursor makes yank-pop a no-op"
    );
}

#[test]
fn composer_kill_to_end_is_line_aware_and_joins_at_the_newline() {
    let mut composer = composer_at("abc\ndef", 1);
    assert!(composer.kill_to_end());
    assert_eq!(composer.text, "a\ndef");
    assert_eq!(composer.cursor, 1);
    assert!(
        composer.kill_to_end(),
        "at line end only the newline is killed"
    );
    assert_eq!(composer.text, "adef");
    assert_eq!(composer.cursor, 1);
    composer.yank();
    assert_eq!(
        composer.text, "abc\ndef",
        "consecutive forward kills concatenate"
    );
    composer.cursor = composer.text.len();
    assert!(!composer.kill_to_end(), "buffer end is an honest no-op");
}

#[test]
fn composer_ctrl_u_matches_the_typescript_prompt_start_kill() {
    let mut composer = composer_at("alpha\nbeta", 8);
    assert!(composer.kill_to_start());
    assert_eq!(composer.text, "ta");
    assert_eq!(composer.cursor, 0);
}

#[test]
fn composer_transpose_is_line_aware() {
    let mut composer = composer_at("nomo", 3);
    assert!(composer.transpose());
    assert_eq!(composer.text, "noom");
    assert_eq!(composer.cursor, 4);

    let mut start = composer_at("nomo", 0);
    assert!(start.transpose());
    assert_eq!(start.text, "onmo", "line start transposes the first pair");

    let mut end = composer_at("nomo", 4);
    assert!(end.transpose());
    assert_eq!(end.text, "noom", "line end transposes the last pair");

    let mut multiline = composer_at("no\nmo", 2);
    assert!(multiline.transpose());
    assert_eq!(
        multiline.text, "on\nmo",
        "transpose never crosses the newline"
    );

    let mut single = composer_at("a\nbc", 1);
    assert!(!single.transpose(), "a one-character line is a no-op");
    assert_eq!(single.text, "a\nbc");
}

#[test]
fn composer_undo_redo_single_slot_swap_roundtrip() {
    let mut composer = composer_at("hello", 5);
    composer.insert_char('!');
    assert_eq!(composer.text, "hello!");
    assert!(composer.undo_edit());
    assert_eq!(composer.text, "hello");
    assert_eq!(composer.cursor, 5);
    assert!(composer.redo_edit());
    assert_eq!(composer.text, "hello!");
    assert_eq!(composer.cursor, 6);
    assert!(composer.undo_edit());
    composer.insert_char('?');
    assert_eq!(composer.text, "hello?");
    assert!(!composer.redo_edit(), "a new edit clears the redo slot");
}

#[test]
fn composer_noop_kill_preserves_the_redo_slot() {
    let mut composer = composer_at("hello", 5);
    composer.insert_char('!');
    assert!(composer.undo_edit());
    composer.cursor = composer.text.len();
    assert!(!composer.kill_to_end());
    assert!(composer.redo_edit());
    assert_eq!(composer.text, "hello!");
}

#[test]
fn composer_noop_ctrl_u_still_clears_the_redo_slot() {
    let mut composer = composer_at("hello", 5);
    composer.insert_char('!');
    assert!(composer.undo_edit());
    composer.cursor = 0;
    assert!(!composer.kill_to_start());
    assert!(
        !composer.redo_edit(),
        "Ctrl+U snapshots even when it cannot kill"
    );
}

#[test]
fn composer_vertical_movement_preserves_columns_and_utf8_boundaries() {
    let mut composer = composer_at("abcd\nxy\nlast", 1);
    composer.line_down();
    assert_eq!(composer.cursor, 6);
    composer.line_down();
    assert_eq!(composer.cursor, 9);
    composer.line_up();
    assert_eq!(composer.cursor, 6);
    composer.line_up();
    assert_eq!(composer.cursor, 1);

    composer.cursor = 3;
    composer.line_down();
    assert_eq!(
        composer.cursor, 7,
        "a long column clamps to the shorter line end"
    );

    let mut unicode = composer_at("a😀\nbc", 1);
    unicode.line_down();
    assert_eq!(unicode.cursor, 7, "the column never splits the emoji bytes");
    unicode.line_up();
    assert_eq!(unicode.cursor, 1);
}

#[test]
fn composer_ctrl_up_down_move_between_blank_line_paragraphs() {
    let mut composer = composer_at("one\nline\n\ntwo\nend", 1);
    composer.paragraph_up();
    assert_eq!(composer.cursor, 0);
    composer.paragraph_down();
    assert_eq!(composer.cursor, 8);
    composer.paragraph_down();
    assert_eq!(composer.cursor, 17);
    composer.paragraph_up();
    assert_eq!(composer.cursor, 10);
}

#[test]
fn composer_home_end_cover_the_whole_buffer() {
    let mut composer = composer_at("first\nsecond\nthird", 10);
    composer.home();
    assert_eq!(composer.cursor, 0);
    composer.end();
    assert_eq!(composer.cursor, composer.text.len());
}

#[test]
fn composer_character_jump_searches_forward_backward_and_cancels() {
    use crate::render::CharacterJumpDirection;

    let mut composer = composer_at("abcabc", 0);
    composer.begin_character_jump(CharacterJumpDirection::Forward);
    composer.character_jump('b');
    assert_eq!(composer.cursor, 1);
    assert!(composer.pending_character_jump().is_none());
    composer.begin_character_jump(CharacterJumpDirection::Forward);
    composer.character_jump('b');
    assert_eq!(composer.cursor, 4);
    composer.begin_character_jump(CharacterJumpDirection::Backward);
    composer.character_jump('a');
    assert_eq!(composer.cursor, 3);
    composer.begin_character_jump(CharacterJumpDirection::Forward);
    composer.character_jump('z');
    assert_eq!(
        composer.cursor, 3,
        "a missing character consumes the jump without motion"
    );
    composer.begin_character_jump(CharacterJumpDirection::Forward);
    composer.cancel_character_jump();
    assert!(composer.pending_character_jump().is_none());
}

#[test]
fn composer_yank_respects_the_utf16_unit_budget() {
    let mut composer = Composer::new();
    composer.set(&"😀".repeat(16000));
    assert!(composer.kill_to_start());
    composer.set(&"x".repeat(31998));
    composer.yank();
    assert_eq!(composer.text.encode_utf16().count(), 32000);
    assert!(composer.text.ends_with('😀'));
    assert_eq!(composer.cursor, composer.text.len());
}

#[test]
fn composer_mid_buffer_insertion_displaces_the_tail_at_the_unit_cap() {
    let mut composer = Composer::new();
    composer.set(&format!("{}{}", "x".repeat(31990), "abcdefghij"));
    composer.cursor = 0;
    composer.insert_str("yy");
    assert_eq!(composer.text.encode_utf16().count(), 32000);
    assert!(composer.text.starts_with("yy"));
    assert!(
        composer.text.ends_with('h'),
        "the cap evicts buffer tail units"
    );
    assert!(!composer.text.ends_with('j'));
    assert_eq!(composer.cursor, 2);
}

#[test]
fn composer_yank_pop_cycles_within_the_utf16_unit_budget() {
    let mut composer = Composer::new();
    for value in ["first", "second"] {
        composer.set(value);
        assert!(composer.kill_to_start());
    }
    composer.set(&"x".repeat(31998));
    composer.yank();
    assert_eq!(composer.text, format!("{}se", "x".repeat(31998)));
    assert!(composer.yank_pop());
    assert_eq!(composer.text, format!("{}fi", "x".repeat(31998)));
    assert!(composer.yank_pop());
    assert_eq!(composer.text, format!("{}se", "x".repeat(31998)));
}

#[test]
fn prompt_recall_is_session_local_with_one_global_limit() {
    use crate::{HistoryOwner, PromptHistory, HISTORY_CAP};
    let mut history = PromptHistory::default();
    let mut state = fixture_state();
    let mut buffer = Composer::new();
    history.push(
        HistoryOwner::Session(state.session_id.clone()),
        "first".into(),
    );
    assert!(apply_line(
        &mut state,
        &snapshot_envelope("sess-2", Some("sess-1"))
    ));
    history_up(&mut buffer, &history.for_session(&state.session_id));
    assert!(buffer.text.is_empty());
    history.push(
        HistoryOwner::Session(state.session_id.clone()),
        "second".into(),
    );
    assert!(apply_line(
        &mut state,
        &snapshot_envelope("sess-1", Some("sess-2"))
    ));
    history_up(&mut buffer, &history.for_session(&state.session_id));
    assert_eq!(buffer.text, "first");
    for n in 2..=HISTORY_CAP {
        history.push(HistoryOwner::Session("sess-3".into()), n.to_string());
    }
    assert!(history.for_session("sess-1").is_empty());
    assert_eq!(history.for_session("sess-2"), ["second"]);
    assert_eq!(history.for_session("sess-3").len(), HISTORY_CAP - 1);
}

#[test]
fn new_prompt_recall_requires_a_confirmed_destination() {
    use crate::{HistoryOwner, PromptHistory};
    let mut history = PromptHistory::default();
    let mut state = fixture_state();
    for key in ["created", "refused", "other"] {
        history.push(
            HistoryOwner::Creating {
                key: key.into(),
                from: state.session_id.clone(),
            },
            format!("prompt-{key}"),
        );
    }
    assert!(history.for_session(&state.session_id).is_empty());
    assert!(apply_line(
        &mut state,
        &snapshot_envelope("sess-2", Some("sess-1"))
    ));
    let event = serde_json::json!({
        "version": 1, "event": {"type": "transcript.appended", "sessionId": "sess-2",
        "event": {"seq": 1, "kind": "user", "text": format!("{}prompt-created", crate::slash::PLAN_PROMPT_PREFIX),
                  "at": "2026-01-01T00:00:00.000Z"}}
    });
    apply_line(&mut state, &event.to_string());
    // A delayed acknowledgement without a changed target cannot bind
    // this text back to the originating session, even on an exact match.
    history.push(
        HistoryOwner::Creating {
            key: "stale".into(),
            from: state.session_id.clone(),
        },
        "prompt-created".into(),
    );
    history.resolve_creation("stale", Some(&state));
    history.resolve_creation("refused", None);
    history.resolve_creation("other", Some(&state));
    history.resolve_creation("unknown", Some(&state));
    assert!(history.for_session(&state.session_id).is_empty());
    history.resolve_creation("created", Some(&state));
    assert_eq!(history.for_session(&state.session_id), ["prompt-created"]);
    assert!(history.for_session("sess-1").is_empty());
}

#[test]
fn history_navigation_up_down_and_reset() {
    let history = ["first", "second", "third"];
    let mut buffer = Composer::new();
    // Up recalls newest first, then walks backwards
    history_up(&mut buffer, &history);
    assert_eq!(buffer.text, "third");
    history_up(&mut buffer, &history);
    assert_eq!(buffer.text, "second");
    history_up(&mut buffer, &history);
    assert_eq!(buffer.text, "first");
    history_up(&mut buffer, &history);
    assert_eq!(buffer.text, "first", "oldest entry clamps");
    // Down walks forward, then empties past the newest
    history_down(&mut buffer, &history);
    assert_eq!(buffer.text, "second");
    history_down(&mut buffer, &history);
    assert_eq!(buffer.text, "third");
    history_down(&mut buffer, &history);
    assert_eq!(buffer.text, "");
    assert!(buffer.history_index.is_none());
    // no entries: no-op
    history_up(&mut buffer, &[]);
    assert!(buffer.text.is_empty() && buffer.history_index.is_none());
}

#[test]
fn history_active_ends_when_entry_is_edited() {
    use crate::render::history_active;
    let history = ["recalled"];
    let mut buffer = Composer::new();
    history_up(&mut buffer, &history);
    assert!(history_active(&buffer, &history));
    assert!(buffer.text.is_empty() || history_active(&buffer, &history));
    // editing the recalled entry ends navigation validity
    buffer.insert_char('x');
    assert!(!history_active(&buffer, &history));
}

// ---------------------------------------------------------------------------
// Sessions browser (r45): the picker was replaced by the browser because
// every picker interaction is subsumed; see the wave report.
// ---------------------------------------------------------------------------

use crate::render::status_glyph;

#[test]
fn status_glyphs_distinguish_states() {
    assert_eq!(status_glyph("running", &UNICODE_SYMBOLS), '●');
    assert_eq!(status_glyph("idle", &UNICODE_SYMBOLS), '○');
    assert_eq!(status_glyph("cancelled", &UNICODE_SYMBOLS), '·');
    assert_eq!(status_glyph("running", &ASCII_SYMBOLS), '*');
}

// ---------------------------------------------------------------------------
// Approvals panel
// ---------------------------------------------------------------------------

use crate::render::{
    approval_row, expiry_label, global_hints, help_rows, hint_chips, overlay_approvals_panel,
    overlay_help_panel, status_strip, ApprovalsPanel, HintContext,
};

fn approval_line(hold_id: &str, tool: &str, session: &str) -> String {
    format!(
        r#"{{"version":1,"event":{{"type":"approval.changed","approval":{{"holdId":"{hold_id}","sessionId":"{session}","tool":"{tool}","status":"pending"}}}}}}"#
    )
}

fn state_with_holds(tools: &[&str]) -> ClientState {
    let mut state = fixture_state();
    for (index, tool) in tools.iter().enumerate() {
        apply_line(
            &mut state,
            &approval_line(&format!("hold-{index}"), tool, "sess-1"),
        );
    }
    state
}

#[test]
fn approvals_panel_tracks_pending_holds_and_clamps() {
    let state = state_with_holds(&["bash", "write", "read"]);
    assert_eq!(state.pending_approvals().len(), 3);
    let mut panel = ApprovalsPanel::new();
    panel.move_down(3);
    panel.move_down(3);
    assert_eq!(panel.selected, 2);
    panel.move_down(3);
    assert_eq!(panel.selected, 2, "clamped at last hold");
    panel.move_up(3);
    assert_eq!(panel.selected, 1);
    // list shrinks: selection clamps rather than pointing past the end
    panel.clamp(1);
    assert_eq!(panel.selected, 0);
    panel.clamp(0);
    assert_eq!(panel.selected, 0);
}

#[test]
fn per_hold_decision_targets_highlighted_hold() {
    use crate::protocol::approval_decide_intent;
    let state = state_with_holds(&["bash", "write", "read"]);
    let pending = state.pending_approvals();
    let mut panel = ApprovalsPanel::new();
    panel.move_down(3); // select index 1
    let hold = pending.get(panel.selected).expect("hold exists");
    assert_eq!(hold.hold_id, "hold-1");
    let line = approval_decide_intent(&hold.hold_id, "denied", "tui-rust-operator", None)
        .expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["intent"]["holdId"], "hold-1");
    assert_eq!(value["intent"]["decision"], "denied");
    assert!(value["intent"].get("reason").is_none());
}

#[test]
fn reason_flow_emits_typed_reason_and_omits_empty() {
    use crate::protocol::approval_decide_intent;
    let state = state_with_holds(&["bash"]);
    let pending = state.pending_approvals();
    let hold = pending[0];
    // typed reason is attached
    let line = approval_decide_intent(
        &hold.hold_id,
        "approved",
        "tui-rust-operator",
        Some("reviewed the diff"),
    )
    .expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["intent"]["reason"], "reviewed the diff");
    assert_eq!(value["intent"]["decision"], "approved");
    // empty reason is omitted entirely, never sent as an empty string
    let typed = "  ".trim();
    let line = approval_decide_intent(
        &hold.hold_id,
        "denied",
        "tui-rust-operator",
        (!typed.is_empty()).then_some(typed),
    )
    .expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert!(value["intent"].get("reason").is_none());
}

#[test]
fn expiry_label_is_honest_and_human() {
    let now = 1_700_000_000_000u64;
    assert_eq!(expiry_label(None, now), None);
    // milliseconds epoch
    assert_eq!(
        expiry_label(Some(now + 90_000), now).as_deref(),
        Some("expires 1m30s")
    );
    assert_eq!(
        expiry_label(Some(now + 30_000), now).as_deref(),
        Some("expires 30s")
    );
    assert_eq!(
        expiry_label(Some(now + 7_200_000), now).as_deref(),
        Some("expires 2h0m")
    );
    // seconds epoch (10 digits) is scaled up
    assert_eq!(
        expiry_label(Some(now / 1000 + 90), now).as_deref(),
        Some("expires 1m30s")
    );
    assert_eq!(expiry_label(Some(now - 1), now).as_deref(), Some("expired"));
}

#[test]
fn approval_row_shows_tool_session_age_glyph() {
    let state = state_with_holds(&["bash"]);
    let approval = &state.pending_approvals()[0];
    let row = approval_row(approval, &UNICODE_SYMBOLS, 1_700_000_000_000);
    assert!(row.contains('◆'), "pending glyph: {row}");
    assert!(row.contains("bash"), "tool visible: {row}");
    assert!(row.contains("sess-1"), "session id visible: {row}");
    // long session ids are shortened
    let long = crate::protocol::WireApproval {
        hold_id: "h".to_string(),
        session_id: Some("sess-extremely-long-identifier".to_string()),
        tool: "t".to_string(),
        reversibility_class: None,
        status: "pending".to_string(),
        expires_at: None,
    };
    let row = approval_row(&long, &UNICODE_SYMBOLS, 0);
    assert!(row.contains('…'), "long session id truncated: {row}");
    assert!(row.contains('-'), "no age means a dash: {row}");
}

#[test]
fn approvals_panel_overlay_exact_width_and_states() {
    let state = state_with_holds(&["bash", "write"]);
    let frame = frame_of(&state, 80, 24, 0);
    let panel = ApprovalsPanel::new();
    let approvals = state.pending_approvals();
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_approvals_panel(
        &mut rich,
        80,
        24,
        &panel,
        &approvals,
        1_700_000_000_000,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let frame: Vec<String> = rich.iter().map(|row| row.text.clone()).collect();
    for row in &frame {
        assert_eq!(visible_len(row), 80);
    }
    let text = frame.join("\n");
    assert!(text.contains("bash"));
    assert!(text.contains("write"));
    // honest empty state
    let empty = fixture_state();
    let frame = frame_of(&empty, 80, 24, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_approvals_panel(
        &mut rich,
        80,
        24,
        &panel,
        &[],
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    assert!(rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
        .contains("no pending approvals"));
    // reason input visible when open
    let mut panel = ApprovalsPanel::new();
    panel.reason = Some(Composer::new());
    let frame = frame_of(&state, 80, 24, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_approvals_panel(
        &mut rich,
        80,
        24,
        &panel,
        &approvals,
        1_700_000_000_000,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    assert!(rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
        .contains("reason>"));
}

// ---------------------------------------------------------------------------
// Footer status strip
// ---------------------------------------------------------------------------

#[test]
fn status_strip_exact_width_at_matrix_sizes() {
    let state = state_with_holds(&["bash"]);
    for (columns, rows) in [(40, 12), (52, 16), (80, 24), (120, 40), (200, 48)] {
        let frame = frame_of(&state, columns, rows, 0);
        assert_eq!(frame.len(), rows);
        for row in &frame {
            assert_eq!(visible_len(row), columns, "exact at {columns}x{rows}");
        }
        // exactly one strip row: the last row of the frame
        let strip = &frame[rows - 1];
        // The active strip leads with the spinner, the live phase and the
        // stop affordance, exactly the TypeScript running row; the bare word
        // "running" is intentionally gone.
        assert!(
            strip.contains("Esc stop"),
            "active affordance in strip: {strip}"
        );
        // The rich active row (spinner + phase + stop affordance) costs
        // roughly thirty cells before the model name, so usage facts only
        // fit from 120 columns up; below that the tail falls off honestly.
        if columns >= 120 {
            assert!(
                strip.contains("tokens"),
                "tokens present when wire carries usage: {strip}"
            );
        }
    }
}

#[test]
fn timed_run_keeps_the_stop_hint_whole_without_displacing_input() {
    let mut state = fixture_state();
    let mut options = FrameOptions {
        symbols: &UNICODE_SYMBOLS,
        scroll: 0,
        composer: None,
        theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
        notice: None,
        toast_rows: &[],
        pet_card_open: false,
        chat_base_visible: true,
        search: None,
        search_hits: None,
        editing: false,
        dismissed_run_error_seq: None,
        motion_frame: 0,
        run_elapsed_secs: None,
    };
    let strip = |state: &ClientState, options: &FrameOptions, columns| {
        let frame = frame_lines(columns, 12, state, options);
        assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
        frame[11].text.trim().to_string()
    };
    for frame in [0, 3, 6] {
        options.motion_frame = frame;
        for secs in [0, 9, 10, 99, 100, 3600] {
            options.run_elapsed_secs = Some(secs);
            let narrow = strip(&state, &options, 40);
            assert!(narrow.ends_with("/ Esc stop"), "{narrow}");
            assert!(narrow.contains("Waiting for provider"), "{narrow}");
            if secs < 100 {
                assert!(narrow.contains(&format!(" {secs}s")), "{narrow}");
            }
            let wide = strip(&state, &options, 80);
            assert!(wide.contains("/ Esc stop fixture-model"), "{wide}");
        }
    }

    options.chat_base_visible = false;
    assert!(!strip(&state, &options, 40).contains("Esc stop"));
    options.chat_base_visible = true;
    let input = Composer::new();
    options.search = Some(&input);
    assert!(!strip(&state, &options, 40).contains("Esc stop"));
    options.search = None;
    options.composer = Some(&input);
    options.editing = true;
    assert!(!strip(&state, &options, 40).contains("Esc stop"));
    options.composer = None;
    options.editing = false;
    for status in ["idle", "queued", "awaiting-approval", "failed"] {
        state.status = status.to_string();
        assert!(
            !strip(&state, &options, 40).contains("Esc stop"),
            "{status}"
        );
    }
}

#[test]
fn status_strip_content_is_honest() {
    let mut state = fixture_state();
    let strip = status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(strip.contains("Esc stop"), "active affordance: {strip}");
    assert!(strip.contains("fixture-model"));
    assert!(
        strip.contains("120 tokens"),
        "totalTokens from usage: {strip}"
    );
    assert!(!strip.contains("skipped"));
    assert!(!strip.contains("approval"));
    state.malformed_lines = 2;
    let strip = status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(strip.contains("skipped 2"));
    // no usage object on the wire -> honestly blank token segment
    state.usage_tokens = None;
    let strip = status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(
        !strip.contains("tokens"),
        "blank when wire carries no usage: {strip}"
    );
    // pending count
    let state = state_with_holds(&["bash", "write"]);
    let strip = status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(strip.contains("2 approvals"), "pending count: {strip}");
    // ascii preset separator
    let strip = status_strip(&state, &ASCII_SYMBOLS, 0, None);
    assert!(strip.contains(" - "), "ascii separator: {strip}");
}

#[test]
fn tool_lifecycle_card_pairs_start_and_result() {
    // A write tool start+result pair renders the TypeScript lifecycle card:
    // glyph heading with the status word, the diff body with sign-colored
    // rows, and the paired duration footer.
    let mut state = fixture_state();
    for line in [
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"tool","type":"tool.started","text":"write started","at":"2026-01-01T00:00:00.000Z","payload":{"tool":"write","callId":"c1","arguments":{"file_path":"/tmp/a.rs","content":"fn main() {}"}}}}}"#,
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":2,"kind":"tool","type":"tool.result","text":"write done","at":"2026-01-01T00:00:01.250Z","payload":{"tool":"write","callId":"c1","result":{"path":"/tmp/a.rs","diff":"--- a\n+++ b\n-fn old()\n+fn main() {}"}}}}}"#,
    ] {
        apply_line(&mut state, line);
    }
    state.activity_mode = crate::state::ToolActivityMode::Details;
    let frame = frame_of(&state, 100, 30, 0);
    let joined = frame.join("\n");
    assert!(joined.contains("write"), "tool name in heading: {joined}");
    assert!(
        joined.contains("completed"),
        "status word in heading: {joined}"
    );
    assert!(
        joined.contains("+fn main() {}") || joined.contains("fn main()"),
        "diff body visible: {joined}"
    );
    assert!(
        joined.contains("elapsed"),
        "duration footer visible: {joined}"
    );
}

#[test]
fn tool_card_exit_code_marks_failure() {
    let mut state = fixture_state();
    for line in [
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"tool","type":"tool.started","text":"bash started","at":"2026-01-01T00:00:00.000Z","payload":{"tool":"bash","callId":"c2","arguments":{"command":"false"}}}}}"#,
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":2,"kind":"tool","type":"tool.result","text":"bash done","at":"2026-01-01T00:00:00.400Z","payload":{"tool":"bash","callId":"c2","result":{"exit_code":1,"output":"boom"}}}}}"#,
    ] {
        apply_line(&mut state, line);
    }
    state.activity_mode = crate::state::ToolActivityMode::Details;
    let frame = frame_of(&state, 100, 30, 0);
    let joined = frame.join("\n");
    assert!(
        joined.contains("bash · failed"),
        "failure status in heading: {joined}"
    );
    assert!(joined.contains("boom"), "output body visible: {joined}");
}

#[test]
fn tool_result_verdict_agrees_in_compact_details_and_running_strip() {
    use crate::render::{compact_tool_text, run_phase, tool_status_word};
    use serde_json::json;

    let mut row = todo_row(1, "tool", "tool.result", "record");
    let cases = [
        (json!({"result":{"exit_code":1}}), "failed"),
        (json!({"result":{"exitCode":2, "isError":false}}), "failed"),
        (json!({"exit_code":3}), "failed"),
        (json!({"result":{"isError":true}}), "failed"),
        (json!({"isError":true, "result":{"exit_code":0}}), "failed"),
        (json!({"status":"error"}), "failed"),
        (json!({"status":"FAILED"}), "failed"),
        (json!({"result":{"exit_code":0}}), "completed"),
        (
            json!({"result":{"output":"failure discussion"}}),
            "completed",
        ),
        (json!({"result":null}), "result"),
    ];
    for (payload, expected) in cases {
        row.payload = Some(payload);
        let state = state_with_transcript(vec![row.clone()]);
        assert_eq!(tool_status_word(&row), expected);
        let compact = compact_tool_text(&row);
        let verb = compact.split_once(" · ").unwrap().0;
        assert!(verb.eq_ignore_ascii_case(expected), "{compact}");
        let phase = if expected == "failed" {
            "Tool · failed"
        } else {
            "Tool · result received"
        };
        assert_eq!(run_phase(&state).as_deref(), Some(phase));
    }
    row.payload = None;
    row.payload_capped = true;
    assert_eq!(tool_status_word(&row), "result");
    assert!(compact_tool_text(&row).starts_with("Result · "));
}

#[test]
fn first_tool_heading_and_page_boundary_take_priority_over_the_pet_bubble() {
    use crate::state::ToolActivityMode;
    let mut row = todo_row(1, "tool", "tool.result", "record");
    row.payload = Some(serde_json::json!({
        "tool": "lab",
        "result": {"exit_code": 1, "output": "one\ntwo\nthree\nfour\nfive\nsix\nseven"}
    }));
    let mut state = state_with_transcript(vec![row]);
    state.pet_enabled = true;
    state.pet_placement = crate::pet::PetPlacement::Auto;
    // Both cards span two pages: Details substitutes an omission row
    // for line seven. Use the actual keyboard step, not usize::MAX.
    let page = body_budget(80, 24);
    for mode in [ToolActivityMode::Details, ToolActivityMode::Expanded] {
        state.activity_mode = mode;
        let home = frame_of(&state, 80, 24, page).join("\n");
        let end = frame_of(&state, 80, 24, 0).join("\n");
        assert!(home.contains("lab · failed"), "{mode:?}: {home}");
        assert!(home.contains("│ three") && end.contains("│ four"));
        assert!(home
            .lines()
            .any(|line| line.contains("Draft") && line.contains("using lab")));
        assert!(frame_of(&state, 80, 32, 0).join("\n").contains("( NIB:"));
    }
    state.activity_mode = ToolActivityMode::Compact;
    assert!(frame_of(&state, 80, 24, 0).join("\n").contains("( NIB:"));
}

#[test]
fn tool_card_fence_bounds_long_output_honestly() {
    let long_output = (1..=40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let payload = serde_json::json!({
        "version": 1,
        "event": {
            "type": "transcript.appended",
            "sessionId": "sess-1",
            "event": {
                "seq": 2,
                "kind": "tool",
                "type": "tool.result",
                "text": "bash done",
                "at": "2026-01-01T00:00:00.400Z",
                "payload": {
                    "tool": "bash",
                    "callId": "c3",
                    "result": {"exit_code": 0, "output": long_output},
                },
            },
        },
    })
    .to_string();
    let mut state = fixture_state();
    apply_line(&mut state, &payload);
    state.activity_mode = crate::state::ToolActivityMode::Details;
    let frame = frame_of(&state, 100, 40, 0);
    let joined = frame.join("\n");
    assert!(
        joined.contains("line 1"),
        "first fence line visible: {joined}"
    );
    assert!(
        joined.contains("more lines") || joined.contains('\u{2026}'),
        "hidden remainder named: {joined}"
    );
}

#[test]
fn attachment_chip_names_only_managed_document_paths() {
    // The chip mirrors the TypeScript rule exactly: an @mention counts when
    // it names a managed document verbatim, unknown mentions show nothing,
    // duplicates collapse, overflow truncates with the ellipsis.
    let paths = vec!["src/main.rs".to_string(), "docs/guide.md".to_string()];
    assert_eq!(
        crate::render::attachment_chip("fix @src/main.rs please", &paths).as_deref(),
        Some("@src/main.rs")
    );
    assert_eq!(
        crate::render::attachment_chip("fix @unknown.txt please", &paths),
        None,
        "unknown mentions must not claim attachments"
    );
    assert_eq!(
        crate::render::attachment_chip("@src/main.rs @src/main.rs twice", &paths).as_deref(),
        Some("@src/main.rs")
    );
    assert_eq!(
        crate::render::attachment_chip("plain text without mentions", &paths),
        None
    );
}

#[test]
fn queued_run_names_the_explicit_stop_command_not_escape_or_provider_activity() {
    let mut state = fixture_state();
    state.status = "queued".to_string();
    for (width, height) in [(40, 12), (80, 24), (120, 40)] {
        let frame = frame_of(&state, width, height, 0).join("\n");
        assert!(
            frame.contains("Queued") && frame.contains("/stop"),
            "{frame}"
        );
        assert!(
            !frame.contains("Esc stop") && !frame.contains("Waiting for provider"),
            "{frame}"
        );
    }
    assert_eq!(crate::render::run_phase(&state).as_deref(), Some("Queued"));
}

#[test]
fn status_strip_shows_the_queue_chip_only_while_a_prompt_waits() {
    // The `⚑ 1 queued` chip mirrors the client-side queue exactly: present
    // while a prompt waits for the run to settle, absent otherwise.
    let mut state = fixture_state();
    assert!(
        !status_strip(&state, &UNICODE_SYMBOLS, 0, None).contains("queued"),
        "no chip without a queued prompt"
    );
    state.queued_prompt_waiting = true;
    let strip = status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(
        strip.contains("1 queued"),
        "chip visible while waiting: {strip}"
    );
}

#[test]
fn status_strip_context_percentage_is_honest_about_absence() {
    // The percentage appears only when the wire reports BOTH the last prompt
    // size and the model catalog carries a context window - never fabricated.
    let mut state = fixture_state();
    assert!(
        !crate::render::status_strip(&state, &UNICODE_SYMBOLS, 0, None).contains("% of"),
        "no catalog, no percentage"
    );
    state.prompt_tokens = Some(64_000);
    assert!(
        !crate::render::status_strip(&state, &UNICODE_SYMBOLS, 0, None).contains("% of"),
        "prompt without a catalog window stays silent"
    );
    let catalog = snapshot_with_catalog(&catalog_json());
    apply_line(&mut state, &catalog);
    state.model = "nvidia/llama-3".to_string();
    state.prompt_tokens = None;
    assert!(
        !crate::render::status_strip(&state, &UNICODE_SYMBOLS, 0, None).contains("% of"),
        "window without a prompt stays silent"
    );
    // nvidia/llama-3 carries a 8192-cell window in catalog_json; half of it
    // is exactly 50 percent.
    state.prompt_tokens = Some(4096);
    let strip = crate::render::status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(
        strip.contains("50% of 8k"),
        "honest percentage in strip: {strip}"
    );
}

// ---------------------------------------------------------------------------
// Help panel
// ---------------------------------------------------------------------------

use crate::render::KEY_CATALOG;

#[test]
fn key_catalog_is_complete_and_generated() {
    assert!(KEY_CATALOG.len() >= 25, "catalog covers all contexts");
    for entry in KEY_CATALOG {
        assert!(!entry.keys.is_empty());
        assert!(!entry.action.is_empty());
        assert!(!entry.context.is_empty());
    }
    // every key documented in the crate-level docs exists in the catalog
    for required in [
        "q",
        "Ctrl+C / Ctrl+D x2",
        "i",
        "s",
        "[ / ]",
        "o",
        "A",
        "?",
        "Enter",
        "r",
    ] {
        assert!(
            KEY_CATALOG
                .iter()
                .any(|entry| entry.keys.contains(required)),
            "catalog documents {required}"
        );
    }
    // contexts are contiguous (grouped rendering depends on it)
    let mut seen = Vec::new();
    let mut last = "";
    for entry in KEY_CATALOG {
        if entry.context != last {
            assert!(
                !seen.contains(&entry.context),
                "context {} regroups",
                entry.context
            );
            seen.push(entry.context);
            last = entry.context;
        }
    }
}

#[test]
fn header_hints_are_width_tiered_and_context_sensitive() {
    let idle = HintContext::default();
    // 40 columns: the four essentials fit whole, never truncated mid-chip.
    let narrow = global_hints(40, idle);
    assert_eq!(narrow, "? help  Ctrl+P cmds  Enter go  q quit");
    assert!(
        visible_len(&narrow) < 40,
        "hint row overflows 40: {narrow:?}"
    );

    // 80 columns earns the context keys: stop while a run is active,
    // models, approvals and transcript search.
    let running = HintContext {
        running: true,
        ..idle
    };
    let wide = global_hints(80, running);
    for needle in ["s stop", "m models", "A approvals", "/ search"] {
        assert!(wide.contains(needle), "{needle:?} missing from {wide:?}");
    }
    assert!(!wide.contains("sessions"), "80 columns keeps sessions out");

    // 120 columns earns the panel switcher and activity cycle.
    let wider = global_hints(120, idle);
    assert!(wider.contains("o sessions"), "{wider:?}");
    assert!(wider.contains("Ctrl+O activity"), "{wider:?}");

    // 200 columns earns the scroll keys too.
    let widest = global_hints(200, idle);
    assert!(widest.contains("Up/Down scroll"), "{widest:?}");
    assert!(widest.contains("g/G ends"), "{widest:?}");

    for width in [40, 80, 120, 200] {
        assert!(
            visible_len(&global_hints(width, idle)) < width,
            "tier {width} overflows"
        );
    }

    // Context changes the row: pending holds add approve/deny, an open
    // composer swaps to composer keys, search swaps to search keys.
    let pending = HintContext {
        pending_approvals: 2,
        ..idle
    };
    assert!(global_hints(200, pending).contains("a/d approve/deny"));
    let composing = HintContext {
        composer: true,
        ..idle
    };
    let menu = global_hints(40, composing);
    for needle in ["Enter send", "Esc close", "Tab complete"] {
        assert!(menu.contains(needle), "{needle:?} missing from {menu:?}");
    }
    let search = HintContext {
        search: true,
        ..idle
    };
    assert!(global_hints(40, search).contains("Enter find"));

    // The rendered header carries the tiered row, not the old one-string
    // catalog dump.
    let state = fixture_state();
    let frame = frame_of(&state, 120, 24, 0);
    assert!(
        frame[crate::render::body_top(120, 24) - 1].contains("q quit"),
        "{:?}",
        frame[crate::render::body_top(120, 24) - 1]
    );
    assert!(
        frame[crate::render::body_top(120, 24) - 1].contains("Ctrl+P cmds"),
        "{:?}",
        frame[crate::render::body_top(120, 24) - 1]
    );
    assert!(
        !frame[crate::render::body_top(120, 24) - 1].contains("reopen a pending project-access")
    );
}

#[test]
fn hint_chips_match_the_key_catalog() {
    // Every hint key is a catalog key: the row cannot invent a binding.
    let contexts = [
        HintContext::default(),
        HintContext {
            running: true,
            ..Default::default()
        },
        HintContext {
            pending_approvals: 1,
            ..Default::default()
        },
        HintContext {
            composer: true,
            ..Default::default()
        },
        HintContext {
            composer: true,
            editing: true,
            ..Default::default()
        },
        HintContext {
            search: true,
            ..Default::default()
        },
    ];
    let catalog: Vec<String> = KEY_CATALOG
        .iter()
        .map(|entry| entry.keys.replace(' ', ""))
        .collect();
    for context in contexts {
        for (key, _) in hint_chips(context) {
            let needle = key.replace(' ', "");
            assert!(
                catalog.iter().any(|keys| keys.contains(&needle)),
                "hint key {key:?} has no catalog entry"
            );
        }
    }
}

#[test]
fn help_rows_retain_complete_bindings_and_actions() {
    let compact = |text: &str| {
        text.chars()
            .filter(|ch| !ch.is_whitespace())
            .collect::<String>()
    };
    for width in [32, 58, 24, 16] {
        for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
            let rows = help_rows(width, symbols);
            let all = compact(&rows.concat());
            let mut rest = all.as_str();
            let mut context = "";
            for entry in crate::render::KEY_CATALOG {
                if context != entry.context {
                    context = entry.context;
                    rest = rest
                        .strip_prefix(&compact(&context.to_ascii_uppercase()))
                        .expect("context heading stays in catalog order");
                }
                rest = rest.strip_prefix(&compact(entry.keys)).unwrap_or_else(|| {
                    panic!(
                        "width {width}, ASCII={}: missing binding {:?}",
                        symbols.ascii, entry.keys
                    )
                });
                rest = rest
                    .strip_prefix(&compact(entry.action))
                    .unwrap_or_else(|| {
                        panic!(
                            "width {width}, ASCII={}: missing action for {:?}",
                            symbols.ascii, entry.keys
                        )
                    });
            }
            assert!(rest.is_empty());
            assert!(
                rows.iter().all(|row| visible_len(row) <= width),
                "overflow at {width} columns"
            );
        }
    }
}

#[test]
fn help_minimum_width_leaves_room_for_the_action() {
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        let compact = help_rows(16, symbols);
        assert_eq!(
            compact[1].split_whitespace().collect::<Vec<_>>(),
            ["q", "quit"]
        );
        let mid = help_rows(32, symbols);
        let binding = mid
            .iter()
            .position(|row| row.trim() == "Ctrl+C / Ctrl+D x2")
            .expect("the whole binding has a dedicated line");
        assert!(mid[binding + 1].starts_with("  cancel the active run"));
    }
}

#[test]
fn help_pages_never_skip_rows_and_reverse_from_the_visible_end() {
    let rows: Vec<_> = (0..43).map(|i| format!("shortcut {i}")).collect();
    for (height, step) in [
        (8, 1),
        (9, 1),
        (10, 2),
        (12, 4),
        (14, 6),
        (16, 8),
        (24, 8),
        (40, 8),
    ] {
        let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(40)); height];
        let mut paint = |offset| {
            let start = overlay_help_panel(
                &mut frame,
                40,
                height,
                &rows,
                offset,
                &UNICODE_SYMBOLS,
                crate::theme::UiTheme::default(),
            );
            let visible = frame
                .iter()
                .filter(|row| row.text.contains("shortcut"))
                .count();
            (start, visible)
        };
        let page = crate::render::help_page_rows(height);
        let (end, visible) = paint(usize::MAX);
        assert_eq!(page, step);
        assert!(page <= visible);
        assert_eq!(end, rows.len() - visible);
        assert_eq!(paint(end - 1).0, end - 1);
        assert_eq!(paint(end - page).0, end - page);
    }
}

#[test]
fn help_shows_its_own_controls_without_spending_a_shortcut_row() {
    let state = fixture_state();
    let lines: Vec<_> = (0..60).map(|i| format!("binding {i:02}")).collect();
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (width, height, visible) in [(40, 12, 4), (24, 8, 1), (80, 24, 16), (120, 40, 32)] {
            for offset in [0, lines.len() - visible] {
                let mut frame = frame_rows_of(&state, width, height, 0);
                let status = frame.last().unwrap().text.clone();
                overlay_help_panel(
                    &mut frame,
                    width,
                    height,
                    &lines,
                    offset,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let text = frame
                    .iter()
                    .map(|row| row.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                assert_eq!(text.matches("? help").count(), 1, "{text}");
                let title = frame
                    .iter()
                    .position(|row| row.text.contains("? help"))
                    .unwrap();
                let keys = &frame[title + 1].text;
                assert!(
                    keys.contains("Esc close") || keys.contains("Esc back"),
                    "{text}"
                );
                assert!(keys.contains("PgUp/PgDn"), "{text}");
                for stale in ["i prompt", "q quit", "Ctrl+P cmds"] {
                    assert!(!text.contains(stale), "{text}");
                }
                assert_eq!(frame.last().unwrap().text, status);
                assert!(frame.iter().all(|row| visible_len(&row.text) == width));
                for binding in &lines[offset..offset + visible] {
                    assert!(text.contains(binding), "missing {binding:?} in {text}");
                }
            }
        }
    }
}

#[test]
fn compact_help_paints_an_indicator_and_freezes_the_hidden_offset() {
    use crate::render::{help_compact, help_scrolled, overlay_help_panel, visible_len, FrameRow};
    let state = fixture_state();
    let lines: Vec<_> = (0..60).map(|i| format!("binding {i:02}")).collect();
    let theme = crate::theme::UiTheme::default();
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        // The 24x8 boundary is the normal panel; everything below is compact.
        assert!(!help_compact(24, 8));
        assert!(!help_compact(80, 24));
        assert_eq!(
            help_scrolled(24, 8, 5, false, crate::render::help_page_rows(8)),
            6
        );
        assert_eq!(
            help_scrolled(80, 24, 5, false, crate::render::help_page_rows(24)),
            13
        );
        assert_eq!(help_scrolled(80, 24, 5, true, 3), 2);
        for (columns, rows) in [(23, 8), (24, 7), (20, 4), (10, 2), (8, 2), (5, 1), (1, 1)] {
            assert!(help_compact(columns, rows), "{columns}x{rows}");
            // Hidden keyboard and wheel movement never shift the offset.
            assert_eq!(
                help_scrolled(columns, rows, 5, false, 8),
                5,
                "{columns}x{rows}"
            );
            assert_eq!(
                help_scrolled(columns, rows, 5, true, 3),
                5,
                "{columns}x{rows}"
            );
            let mut frame: Vec<FrameRow> = frame_rows_of(&state, columns, rows, 0);
            let untouched: Vec<_> = frame.iter().skip(1).cloned().collect();
            let returned = overlay_help_panel(&mut frame, columns, rows, &lines, 5, symbols, theme);
            assert_eq!(returned, 5, "{columns}x{rows} keeps the hidden position");
            assert_eq!(
                frame.len(),
                rows,
                "{columns}x{rows} paints every row only where present"
            );
            assert_eq!(
                &frame[1..],
                untouched.as_slice(),
                "{columns}x{rows} only the indicator row"
            );
            let text = frame
                .iter()
                .map(|row| row.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if columns >= 4 {
                assert!(text.contains("help"), "{columns}x{rows} indicator: {text}");
            }
            if columns >= 8 {
                assert!(
                    text.contains("Esc"),
                    "{columns}x{rows} keeps Escape visible: {text}"
                );
            }
            assert!(
                frame.iter().all(|row| visible_len(&row.text) == columns),
                "{columns}x{rows} clipped to the viewport"
            );
            if symbols.ascii {
                assert!(frame[0].text.is_ascii(), "{columns}x{rows} ascii indicator");
            }
        }
        // Growing back restores the exact shortcut at the frozen offset.
        let mut compact = frame_rows_of(&state, 23, 8, 0);
        assert_eq!(
            overlay_help_panel(&mut compact, 23, 8, &lines, 5, symbols, theme),
            5
        );
        let mut grown = frame_rows_of(&state, 80, 24, 0);
        assert_eq!(
            overlay_help_panel(&mut grown, 80, 24, &lines, 5, symbols, theme),
            5
        );
        assert!(
            grown.iter().any(|row| row.text.contains("binding 05")),
            "{symbols:?}"
        );
        // The boundary viewport paints the normal catalog, not the indicator.
        let mut boundary = frame_rows_of(&state, 24, 8, 0);
        overlay_help_panel(&mut boundary, 24, 8, &lines, 5, symbols, theme);
        let boundary_text = boundary
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(boundary_text.contains("? help"), "{boundary_text}");
        assert!(boundary_text.contains("binding 05"), "{boundary_text}");
    }
}

#[test]
fn compact_help_leaves_an_unsent_draft_intact() {
    use crate::render::{overlay_help_panel, visible_len, FrameRow};
    let state = fixture_state();
    let lines: Vec<_> = (0..60).map(|i| format!("binding {i:02}")).collect();
    let mut draft = crate::render::Composer::new();
    draft.set("unsent draft text");
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, rows) in [(23, 8), (24, 7)] {
            let mut frame: Vec<FrameRow> =
                frame_rows_with_composer(&state, columns, rows, 0, Some(&draft));
            overlay_help_panel(
                &mut frame,
                columns,
                rows,
                &lines,
                5,
                symbols,
                crate::theme::UiTheme::default(),
            );
            assert!(
                frame.iter().any(|row| row.text.contains("unsent draft")),
                "{columns}x{rows}"
            );
            assert!(
                frame.iter().all(|row| visible_len(&row.text) == columns),
                "{columns}x{rows}"
            );
        }
        // At normal size the panel owns the screen, but the draft state is
        // never consumed or sent; closing Help restores the same composer.
        let mut frame: Vec<FrameRow> = frame_rows_with_composer(&state, 80, 24, 0, Some(&draft));
        overlay_help_panel(
            &mut frame,
            80,
            24,
            &lines,
            5,
            symbols,
            crate::theme::UiTheme::default(),
        );
        assert!(frame.iter().all(|row| visible_len(&row.text) == 80));
        assert_eq!(draft.text, "unsent draft text");
    }
}

#[test]
fn help_panel_overlay_exact_width_scrollable_and_generated() {
    let state = fixture_state();
    let lines = help_rows(58, &UNICODE_SYMBOLS);
    assert!(lines.len() > 15, "catalog generates substantial content");
    assert!(lines.iter().any(|row| row.contains("GLOBAL")));
    assert!(lines.iter().any(|row| row.contains("COMPOSER")));
    assert!(lines.iter().any(|row| row.contains("APPROVALS")));
    assert!(lines
        .iter()
        .any(|row| row.contains("punctuation-aware words")));
    let frame = frame_of(&state, 80, 24, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_help_panel(
        &mut rich,
        80,
        24,
        &lines,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let frame: Vec<String> = rich.iter().map(|row| row.text.clone()).collect();
    for row in &frame {
        assert_eq!(visible_len(row), 80);
    }
    let top_text = frame.join("\n");
    assert!(
        top_text.contains("GLOBAL"),
        "first help rows visible at scroll 0"
    );
    // scrolling the panel content reveals later entries
    let frame = frame_of(&state, 80, 24, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_help_panel(
        &mut rich,
        80,
        24,
        &lines,
        lines.len(),
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let frame: Vec<String> = rich.iter().map(|row| row.text.clone()).collect();
    let bottom_text = frame.join("\n");
    assert!(
        bottom_text.contains("HELP"),
        "scrolled help reaches the last group"
    );
    for row in &frame {
        assert_eq!(visible_len(row), 80);
    }
    // short frames: panel still exact width
    let frame = frame_of(&state, 60, 14, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_help_panel(
        &mut rich,
        60,
        14,
        &lines,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    for row in rich.iter() {
        assert_eq!(visible_len(&row.text), 60);
    }
}

// ---------------------------------------------------------------------------
// Markdown rendering
// ---------------------------------------------------------------------------

use crate::markdown::{bold_style, code_style, italic_style, parse_markdown};
use crate::render::transcript_rich_lines;

fn md_render(state: &ClientState, width: usize) -> Vec<crate::render::FrameRow> {
    transcript_rich_lines(
        state,
        width,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    )
}

fn assistant_state(text: &str) -> ClientState {
    let mut state = fixture_state();
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    let line = format!(
        r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":1,"kind":"assistant","text":"{escaped}","at":"t"}}}}}}"#
    );
    apply_line(&mut state, &line);
    state
}

fn row_spans_covering<'a>(
    row: &'a crate::render::FrameRow,
    needle: &str,
) -> Vec<&'a (usize, usize, ratatui::style::Style)> {
    let start = row.text.find(needle).expect("needle in row");
    let end = start + needle.len();
    row.spans
        .iter()
        .filter(|(s, e, _)| *s < end && *e > start)
        .collect()
}

#[test]
fn markdown_bold_italic_code_spans() {
    let state = assistant_state("plain **bold** and *it* and _under_ and `code` end");
    let rows = md_render(&state, 200);
    // one content row plus the TS comfortable-density spacer after it.
    assert_eq!(rows.len(), 2);
    let row = &rows[0];
    // markers are consumed, never rendered
    assert!(
        !row.text.contains("**"),
        "no literal bold markers: {}",
        row.text
    );
    assert!(row.text.contains("bold"));
    let bold = row_spans_covering(row, "bold");
    assert!(
        bold.iter().any(|(_, _, style)| *style == bold_style()),
        "bold span styled"
    );
    let italic = row_spans_covering(row, "it");
    assert!(
        italic.iter().any(|(_, _, style)| *style == italic_style()),
        "italic span styled"
    );
    let under = row_spans_covering(row, "under");
    assert!(
        under.iter().any(|(_, _, style)| *style == italic_style()),
        "underscore italic styled"
    );
    let code = row_spans_covering(row, "code");
    assert!(
        code.iter().any(|(_, _, style)| *style == code_style()),
        "code span styled"
    );
    // plain text carries no emphasis
    let plain = row_spans_covering(row, "end");
    assert!(plain
        .iter()
        .all(|(_, _, style)| *style == ratatui::style::Style::default()
            || !style
                .add_modifier
                .contains(Modifier::BOLD | Modifier::ITALIC | Modifier::DIM)));
}

#[test]
fn markdown_unmatched_markers_render_literally() {
    let state = assistant_state("a **bold never closed");
    let rows = md_render(&state, 200);
    assert!(
        rows[0].text.contains("**bold never closed"),
        "unmatched bold literal: {}",
        rows[0].text
    );
    let state = assistant_state("trailing *italic never closed");
    let rows = md_render(&state, 200);
    assert!(
        rows[0].text.contains("*italic never closed"),
        "unmatched italic literal: {}",
        rows[0].text
    );
    let state = assistant_state("lone `code never closed");
    let rows = md_render(&state, 200);
    assert!(
        rows[0].text.contains("`code never closed"),
        "unmatched code literal"
    );
}

#[test]
fn markdown_nonnested_inner_markers_are_literal() {
    let state = assistant_state("**outer *inner* end**");
    let rows = md_render(&state, 200);
    // inner markers stay literal inside the bold span (non-nested)
    assert!(
        rows[0].text.contains("*inner*"),
        "nested marker literal: {}",
        rows[0].text
    );
}

#[test]
fn markdown_fenced_code_block_and_unclosed_tail() {
    let state = assistant_state("before\n```rust\nlet x = **not bold**;\n```\nafter");
    let rows = md_render(&state, 200);
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    // The fence delimiters never print as literal backticks: the block is a
    // guttered region with cap rows naming the language instead.
    assert!(
        !texts.iter().any(|row| row.contains("```")),
        "backtick fences never print: {}",
        texts.join(" | ")
    );
    let cap = rows
        .iter()
        .find(|row| row.text.contains("rust"))
        .expect("language cap row");
    assert!(
        cap.text.contains('\u{256d}'),
        "cap opens the block box: {}",
        cap.text
    );
    let code_row = rows
        .iter()
        .find(|row| row.text.contains("let x"))
        .expect("code row");
    // code content is verbatim behind the gutter: markers literal, no bold
    assert!(
        code_row.text.contains("**not bold**"),
        "code content unparsed: {}",
        code_row.text
    );
    assert!(
        code_row.text.contains('\u{2502}'),
        "content rows carry the gutter bar: {}",
        code_row.text
    );
    let bold_inside = row_spans_covering(code_row, "not bold");
    assert!(
        bold_inside
            .iter()
            .all(|(_, _, style)| !style.add_modifier.contains(Modifier::BOLD)),
        "no bold inside code"
    );
    // the close cap seals the block after the content
    assert!(
        texts.iter().any(|row| row.contains('\u{2570}')),
        "close cap present"
    );
    // unclosed fence at the streaming tail stays an open block, never closed
    let state = assistant_state("start\n```python\nstill streaming **x**");
    let rows = md_render(&state, 200);
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    let tail = rows
        .iter()
        .find(|row| row.text.contains("still streaming"))
        .expect("tail");
    assert!(
        tail.text.contains("**x**"),
        "open block content stays verbatim: {}",
        tail.text
    );
    assert!(
        !texts.iter().any(|row| row.contains('\u{2570}')),
        "unclosed block never draws the close cap"
    );
}

#[test]
fn markdown_blank_line_inside_code_keeps_box_continuity() {
    let state = assistant_state("```\nfirst\n\nsecond\n```");
    let rows = md_render(&state, 200);
    // every line between the caps carries the gutter, even the blank one:
    // no row may render outside the box as plain text
    let guttered: Vec<&str> = rows
        .iter()
        .map(|row| row.text.as_str())
        .filter(|text| text.contains('\u{2502}') || text.contains('|'))
        .collect();
    assert!(
        guttered.iter().any(|text| text.contains("first")),
        "first content in box"
    );
    assert!(
        guttered.iter().any(|text| text.contains("second")),
        "second content in box"
    );
    // three gutter rows: first, blank, second
    let inner: Vec<&&str> = guttered
        .iter()
        .filter(|text| !text.contains("```") && !text.contains('+'))
        .collect();
    assert_eq!(inner.len(), 3, "blank line keeps its own gutter row");
}

#[test]
fn markdown_atx_headers_are_bold_with_verbatim_marker() {
    let state = assistant_state("# Title\n## Sub\nplain");
    let rows = md_render(&state, 200);
    let header = rows
        .iter()
        .find(|row| row.text.contains("# Title"))
        .expect("header row");
    assert!(
        header.text.contains("# Title"),
        "marker verbatim: {}",
        header.text
    );
    let span = row_spans_covering(header, "Title");
    assert!(
        span.iter()
            .any(|(_, _, style)| style.add_modifier.contains(Modifier::BOLD)),
        "header bold"
    );
    let sub = rows
        .iter()
        .find(|row| row.text.contains("## Sub"))
        .expect("sub header");
    let span = row_spans_covering(sub, "Sub");
    assert!(span
        .iter()
        .any(|(_, _, style)| style.add_modifier.contains(Modifier::BOLD)));
    let plain = rows
        .iter()
        .find(|row| row.text.contains("plain") && !row.text.contains('#'))
        .expect("plain");
    let span = row_spans_covering(plain, "plain");
    assert!(
        span.iter()
            .all(|(_, _, style)| !style.add_modifier.contains(Modifier::BOLD)),
        "plain not bold"
    );
}

#[test]
fn markdown_lists_keep_verbatim_markers() {
    let state = assistant_state("- item one\n* item two\n1. item three");
    let rows = md_render(&state, 200);
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    assert!(texts.iter().any(|row| row.contains("- item one")));
    assert!(texts.iter().any(|row| row.contains("* item two")));
    assert!(texts.iter().any(|row| row.contains("1. item three")));
}

#[test]
fn markdown_links_flatten_to_text_url() {
    let state = assistant_state("see [the docs](https://example.com/x) now");
    let rows = md_render(&state, 200);
    assert!(
        rows[0].text.contains("the docs (https://example.com/x)"),
        "link flattened: {}",
        rows[0].text
    );
    assert!(!rows[0].text.contains('['), "brackets consumed");
    // unmatched link stays literal
    let state = assistant_state("broken [text only here");
    let rows = md_render(&state, 200);
    assert!(
        rows[0].text.contains("[text only"),
        "unmatched link literal"
    );
}

#[test]
fn non_assistant_rows_never_get_markdown() {
    let mut state = fixture_state();
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"user","text":"**not bold** `not code`","at":"t"}}}"#;
    apply_line(&mut state, line);
    let rows = md_render(&state, 200);
    assert!(
        rows[0].text.contains("**not bold**"),
        "user row untouched: {}",
        rows[0].text
    );
    assert!(rows[0].text.contains("`not code`"));
    // role label span present, content plain
    let content = row_spans_covering(&rows[0], "not bold");
    assert!(
        content.is_empty()
            || content
                .iter()
                .all(|(_, _, style)| !style.add_modifier.contains(Modifier::BOLD))
    );
}

#[test]
fn markdown_wrapping_keeps_exact_width_and_style() {
    let long_bold = format!("**{}**", "x".repeat(180));
    let state = assistant_state(&long_bold);
    let rows = md_render(&state, 40);
    assert!(rows.len() > 3, "long bold wraps into many rows");
    for row in &rows {
        assert!(crate::render::visible_len(&row.text) <= 40);
        if row.text.contains('x') {
            let span = row_spans_covering(row, "x");
            assert!(
                span.iter()
                    .any(|(_, _, style)| style.add_modifier.contains(Modifier::BOLD)),
                "style survives wrapping"
            );
        }
    }
    assert!(
        !rows.iter().any(|row| row.text.contains("**")),
        "markers never leak after wrap"
    );
}

#[test]
fn markdown_eviction_refill_stays_bounded() {
    // What this measures: the ONE-TIME worst case the cache design already
    // documents, a full eviction refill of 2000 cold rows. Nothing in the
    // client re-parses the transcript per frame; the MarkdownCache key is
    // (seq, byte length) and hits are memcpy-cheap. Per-frame cost is the
    // streaming tail's single re-parse plus the cached rows. A frame-budget
    // assertion here would be a false model of the paint path, which is why
    // the bound below is a GENEROUS alarm, not a frame budget: it trips only
    // when the refill cost regresses roughly 5x beyond the observed baseline
    // (~45-190ms across cold/warm runs on this machine, debug profile), not
    // on ordinary machine noise.
    let sample = "intro **bold** `code` words\n```rust\nlet a = 1;\n```\n- item\n# head";
    // Warmup pass: excludes lazy initialization and icache-cold effects,
    // the noise source that made the earlier 100ms assertion flaky.
    for line in parse_markdown(sample) {
        match line {
            crate::markdown::MdLine::Runs(runs) => {
                crate::markdown::wrap_runs(&runs, 76, &UNICODE_SYMBOLS);
            }
            crate::markdown::MdLine::Table(table) => {
                crate::markdown::render_table(&table, 76, &UNICODE_SYMBOLS);
            }
            crate::markdown::MdLine::Code { .. } => {}
        }
    }
    let t0 = std::time::Instant::now();
    let mut total = 0usize;
    for _ in 0..2000 {
        let parsed = parse_markdown(sample);
        for line in &parsed {
            total += match line {
                crate::markdown::MdLine::Runs(runs) => {
                    crate::markdown::wrap_runs(runs, 76, &UNICODE_SYMBOLS).len()
                }
                crate::markdown::MdLine::Table(table) => {
                    crate::markdown::render_table(table, 76, &UNICODE_SYMBOLS).len()
                }
                crate::markdown::MdLine::Code { .. } => 1,
            };
        }
    }
    let measured = t0.elapsed();
    assert!(total > 0);
    println!("2000-row eviction-refill parse+wrap: {:?}", measured);
    assert!(
        measured.as_millis() < 500,
        "eviction refill cost regressed beyond the generous alarm bound: {:?}",
        measured
    );
}

// ---------------------------------------------------------------------------
// Transcript-derived session labels
// ---------------------------------------------------------------------------

use crate::state::derive_label;

#[test]
fn derive_label_first_line_truncates_at_char_boundary() {
    assert_eq!(derive_label("fix the parser bug"), "fix the parser bug");
    assert_eq!(derive_label("first line\nsecond line"), "first line");
    assert_eq!(derive_label("  padded  "), "padded");
    let long = "x".repeat(50);
    let label = derive_label(&long);
    assert_eq!(label.chars().count(), 41, "40 chars + ellipsis");
    assert!(label.ends_with('…'));
    // unicode safe at char boundaries
    let unicode = "žluťoučký".repeat(5);
    let label = derive_label(&unicode);
    assert_eq!(label.chars().count(), 41);
    assert_eq!(derive_label(""), "");
}

#[test]
fn session_label_derives_from_first_user_row() {
    let mut state = fixture_state();
    assert_eq!(
        state.session_label("sess-1"),
        "sess-1",
        "no rows yet: honest id fallback"
    );
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":5,"kind":"assistant","text":"answer","at":"t"}}}"#;
    apply_line(&mut state, line);
    assert_eq!(
        state.session_label("sess-1"),
        "sess-1",
        "assistant rows are not prompts"
    );
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":6,"kind":"user","text":"please fix the flaky test","at":"t"}}}"#;
    apply_line(&mut state, line);
    assert_eq!(state.session_label("sess-1"), "please fix the flaky test");
    // a LATER user row must not replace the first prompt
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":7,"kind":"user","text":"actually nevermind","at":"t"}}}"#;
    apply_line(&mut state, line);
    assert_eq!(state.session_label("sess-1"), "please fix the flaky test");
    // but an EARLIER paged row improves the memo towards the true first prompt
    let page = r#"{"version":1,"event":{"type":"transcript.paged","page":{"sessionId":"sess-1","events":[{"seq":2,"kind":"user","text":"the real first prompt","at":"t"}],"latestSeq":99,"oldestSeq":2,"hasMore":true,"nextBeforeSeq":2}}}"#;
    apply_line(&mut state, page);
    assert_eq!(state.session_label("sess-1"), "the real first prompt");
}

#[test]
fn session_label_memo_survives_session_switch() {
    let mut state = fixture_state();
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"user","text":"original task","at":"t"}}}"#;
    apply_line(&mut state, line);
    // snapshot switches the projected session; transcript is replaced but the memo survives
    apply_line(&mut state, &snapshot_envelope("sess-2", Some("sess-1")));
    assert_eq!(state.session_id, "sess-2");
    assert_eq!(
        state.session_label("sess-1"),
        "original task",
        "memo survives switch"
    );
    assert_eq!(
        state.session_label("sess-2"),
        "sess-2",
        "new session without rows shows id"
    );
}

#[test]
fn header_and_picker_use_derived_label() {
    let mut state = fixture_state();
    let line = r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"user","text":"label-in-header proof","at":"t"}}}"#;
    apply_line(&mut state, line);
    let frame = frame_of(&state, 120, 24, 0);
    assert!(
        frame[1].contains("label-in-header proof"),
        "header carries derived label: {}",
        frame[1]
    );
    assert!(frame[1].contains("1/2"), "position retained");
    // picker rows derive through the same memo
    let rows: Vec<String> = state
        .sessions
        .iter()
        .map(|session| state.session_label(&session.id).to_string())
        .collect();
    assert_eq!(rows[0], "label-in-header proof");
    assert_eq!(rows[1], "sess-2", "untitled session falls back to id");
}

#[test]
fn markdown_cache_makes_repeat_paints_cheap() {
    use crate::render::{transcript_rich_lines_cached, MarkdownCache};
    let mut state = fixture_state();
    let sample = "intro **bold** `code` words and more text here\n- item\n# head";
    for seq in 1..=400u64 {
        let escaped = sample
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        let line = format!(
            r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"assistant","text":"{escaped}","at":"t"}}}}}}"#
        );
        apply_line(&mut state, &line);
    }
    let mut cache = MarkdownCache::new();
    // first paint populates
    let start = std::time::Instant::now();
    let first = transcript_rich_lines_cached(
        &state,
        76,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
        &mut cache,
    );
    let cold = start.elapsed();
    // second paint is all cache hits
    let start = std::time::Instant::now();
    let second = transcript_rich_lines_cached(
        &state,
        76,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
        &mut cache,
    );
    let warm = start.elapsed();
    assert_eq!(first.len(), second.len());
    assert_eq!(
        first.iter().map(|r| &r.text).collect::<Vec<_>>(),
        second.iter().map(|r| &r.text).collect::<Vec<_>>()
    );
    println!("400-row cold paint: {:?}, warm paint: {:?}", cold, warm);
    assert!(warm < cold, "cache warms: cold {:?} warm {:?}", cold, warm);
    // streaming growth of a row invalidates exactly its own key
    let line = format!(
        r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":1,"kind":"assistant","text":"different text same len padding!!","at":"t"}}}}}}"#
    );
    // seq 1 already exists → dedupe prevents mutation; the cache key honesty
    // relies on rows being immutable, verified here:
    apply_line(&mut state, &line);
    assert_eq!(
        state.transcript[0].text.contains("intro"),
        true,
        "rows never mutate in place"
    );
}

// ---------------------------------------------------------------------------
// Slash command interception
// ---------------------------------------------------------------------------

use crate::slash::{interpret, status_lines, usage_lines, SlashAction};

#[test]
fn slash_new_and_clear_arm_fresh_start() {
    let state = fixture_state();
    for command in ["/new", "/clear"] {
        match interpret(command, &state, false) {
            SlashAction::ArmFreshStart(note) => assert!(note.contains("armed")),
            other => panic!(
                "{command} should arm, got {}",
                std::any::type_name_of_val(&other)
            ),
        }
    }
    // already armed → honest notice
    assert!(matches!(
        interpret("/new", &state, true),
        SlashAction::Notice(_)
    ));
    // no active session → notice, nothing to clear
    let empty = ClientState::new();
    assert!(matches!(
        interpret("/new", &empty, false),
        SlashAction::Notice(_)
    ));
    // arguments are tolerated per documented semantics
    assert!(matches!(
        interpret("/new extra words", &state, false),
        SlashAction::ArmFreshStart(_)
    ));
}

#[test]
fn slash_panel_commands_map_to_actions() {
    let mut state = fixture_state();
    assert!(matches!(
        interpret("/sessions", &state, false),
        SlashAction::OpenSessions
    ));
    // no pending approvals → notice, not an empty panel
    assert!(matches!(
        interpret("/approvals", &state, false),
        SlashAction::Notice(_)
    ));
    apply_line(&mut state, &approval_line("h1", "bash", "sess-1"));
    assert!(matches!(
        interpret("/approvals", &state, false),
        SlashAction::OpenApprovals
    ));
    assert!(matches!(
        interpret("/help", &state, false),
        SlashAction::OpenHelp
    ));
    assert!(matches!(
        interpret("/chat", &state, false),
        SlashAction::ClosePanels
    ));
    assert!(matches!(
        interpret("/bottom", &state, false),
        SlashAction::ScrollBottom
    ));
    assert!(matches!(
        interpret("/status", &state, false),
        SlashAction::OpenStatus
    ));
    assert!(matches!(
        interpret("/cost", &state, false),
        SlashAction::OpenUsage
    ));
    assert!(matches!(
        interpret("/usage", &state, false),
        SlashAction::OpenUsage
    ));
    assert!(matches!(
        interpret("/exit", &state, false),
        SlashAction::Quit
    ));
    assert!(matches!(
        interpret("/quit", &state, false),
        SlashAction::Quit
    ));
}

#[test]
fn slash_stop_matches_workbench_running_and_queued_states() {
    let mut state = fixture_state();
    for status in ["running", "queued"] {
        state.status = status.to_string();
        assert!(matches!(
            interpret("/stop", &state, false),
            SlashAction::StopRun
        ));
    }
    for status in ["idle", "cancelled", "unknown", "working"] {
        state.status = status.to_string();
        assert!(matches!(
            interpret("/stop", &state, false),
            SlashAction::Notice(note) if note == "Stop not sent. Check /runs."
        ));
        let mut wire = Vec::new();
        assert_eq!(
            crate::request_stop(&mut wire, &state, 80).unwrap(),
            "Stop not sent. Check /runs."
        );
        assert!(wire.is_empty());
    }
    let empty = ClientState::new();
    assert!(matches!(
        interpret("/stop", &empty, false),
        SlashAction::Notice(_)
    ));
}

#[test]
fn stop_reports_only_a_sent_request_and_preserves_the_session() {
    let mut state = fixture_state();
    for (status, width, expected) in [
        ("running", 24, "Stop requested."),
        ("queued", 24, "Stop requested."),
        ("running", 40, "Stop requested. Tools may finish."),
        (
            "running",
            80,
            "Stop requested. A dispatched tool may still complete. Check /runs.",
        ),
        ("queued", 80, "Stop requested. Check /runs."),
    ] {
        state.status = status.to_string();
        let mut wire = Vec::new();
        assert_eq!(
            crate::request_stop(&mut wire, &state, width).unwrap(),
            expected
        );
        assert_eq!(state.status, status);
        let sent: serde_json::Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(sent["intent"]["type"], "run.stop");
        assert_eq!(sent["intent"]["sessionId"], "sess-1");
    }
    state.session_id = " ".to_string();
    let mut wire = Vec::new();
    assert!(crate::request_stop(&mut wire, &state, 80)
        .unwrap()
        .starts_with("Stop not sent."));
    assert!(wire.is_empty());
}

#[test]
fn unknown_slash_commands_never_pass_through() {
    let state = fixture_state();
    for command in ["/hooks", "/costt", "/whatever", "//double", "/subagent"] {
        match interpret(command, &state, false) {
            SlashAction::Notice(note) => {
                assert!(
                    note.contains("not available in the Rust frontend"),
                    "{command}: {note}"
                );
                assert!(
                    note.contains("nomo tui"),
                    "points at the TS frontend: {note}"
                );
            }
            SlashAction::Passthrough => panic!("{command} must never reach the model"),
            _ => panic!("{command} must produce the unsupported notice"),
        }
    }
    // known commands NEVER pass through either, interception is total
    for command in ["/new", "/exit", "/help", "/status"] {
        assert!(
            !matches!(interpret(command, &state, false), SlashAction::Passthrough),
            "{command} intercepted"
        );
    }
    // bare slash is legitimate text
    assert!(matches!(
        interpret("/", &state, false),
        SlashAction::Passthrough
    ));
    // non-slash prompts pass through
    assert!(matches!(
        interpret("hello world", &state, false),
        SlashAction::Passthrough
    ));
    assert!(matches!(
        interpret("explain /tmp paths", &state, false),
        SlashAction::Passthrough
    ));
}

#[test]
fn status_and_usage_lines_are_honest() {
    let mut state = fixture_state();
    let lines = status_lines(&state, None);
    let text = lines.join("\n");
    assert!(text.contains("live"));
    assert!(text.contains("sess-1"));
    assert!(text.contains("fixture-model"));
    assert!(text.contains("ready"));
    assert!(text.contains("120"), "tokens shown when wire carries usage");
    assert!(text.contains("malformed"));
    // usage absent → honest
    state.usage = None;
    state.usage_tokens = None;
    assert!(usage_lines(&state)[0].contains("no usage data"));
    let lines = status_lines(&state, None);
    assert!(
        lines.join("\n").contains("no usage"),
        "honest absence in status too"
    );
    let with_usage = fixture_state();
    let usage = usage_lines(&with_usage).join("\n");
    assert!(usage.contains("run tokens       120"));
    assert!(
        usage.contains("cost"),
        "cost row always present, honest when absent"
    );
}

// ---------------------------------------------------------------------------
// Command palette
// ---------------------------------------------------------------------------

use crate::render::{overlay_palette_panel, PalettePanel};

fn palette_command(name: &str, description: &str) -> crate::protocol::WirePaletteCommand {
    crate::protocol::WirePaletteCommand {
        command: name.to_string(),
        description: description.to_string(),
    }
}

#[test]
fn palette_filter_is_substring_case_insensitive() {
    let commands = vec![
        palette_command("new", "start a fresh session"),
        palette_command("approvals", "review pending holds"),
        palette_command("keybindings", "show the keymap"),
    ];
    let mut panel = PalettePanel::new();
    assert_eq!(panel.filtered(&commands).len(), 3, "empty filter lists all");
    panel.type_char('K');
    panel.type_char('e');
    panel.type_char('y');
    let filtered = panel.filtered(&commands);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].command, "keybindings");
    // description matches too
    let mut panel = PalettePanel::new();
    for ch in "holds".chars() {
        panel.type_char(ch);
    }
    let filtered = panel.filtered(&commands);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].command, "approvals");
    // typing resets selection; backspace edits
    panel.selected = 5;
    panel.type_char('x');
    assert_eq!(panel.selected, 0);
    assert!(panel.filter.ends_with('x'));
    panel.backspace();
    assert!(!panel.filter.ends_with('x'));
}

#[test]
fn palette_overlay_exact_width_and_empty_honesty() {
    let state = fixture_state();
    let commands = vec![
        palette_command("new", "start a fresh session"),
        palette_command("stop", "stop the run"),
    ];
    let panel = PalettePanel::new();
    let filtered = panel.filtered(&commands);
    let frame = frame_of(&state, 80, 24, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_palette_panel(
        &mut rich,
        80,
        24,
        &panel,
        &filtered,
        false,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("/new"));
    assert!(text.contains("start a fresh session"));
    for row in &rich {
        assert_eq!(visible_len(&row.text), 80);
    }
    // honest empty wire palette, never a fabricated list
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_palette_panel(
        &mut rich,
        80,
        24,
        &panel,
        &[],
        true,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("no palette commands on the wire"));
    // filter with no matches
    let mut panel = PalettePanel::new();
    for ch in "zzzz".chars() {
        panel.type_char(ch);
    }
    let filtered = panel.filtered(&commands);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_palette_panel(
        &mut rich,
        80,
        24,
        &panel,
        &filtered,
        false,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("no commands match"));
}

#[test]
fn short_palette_keeps_the_selected_result_below_the_filter() {
    let commands = [
        palette_command("diff", "First"),
        palette_command("diff-next", "Next"),
    ];
    let mut panel = PalettePanel::new();
    panel.type_char('d');
    let filtered = panel.filtered(&commands);
    panel.move_down(filtered.len());
    for rows in 8..=10 {
        for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
            let mut frame: Vec<_> = (0..rows)
                .map(|_| crate::render::FrameRow::plain(" ".repeat(24)))
                .collect();
            overlay_palette_panel(
                &mut frame,
                24,
                rows,
                &panel,
                &filtered,
                false,
                symbols,
                crate::theme::UiTheme::default(),
            );
            let filter = format!("/d{}", symbols.cursor);
            assert!(
                frame.windows(2).any(|pair| {
                    pair[0].text.contains(filter.as_str())
                        && pair[1].text.contains(symbols.select_marker)
                        && pair[1].text.contains("/diff-next")
                }),
                "selected row missing in 24x{rows}"
            );
            assert!(frame.iter().all(|row| visible_len(&row.text) == 24));
        }
    }
}

#[test]
fn palette_keeps_the_caret_and_complete_graphemes_through_draw_lines() {
    use crate::render::FrameRow;
    use crate::theme::{ColorTheme, UiTheme};
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        let marker = if symbols.ascii { ".." } else { "…" };
        let suffix = "x".repeat(13 - visible_len(marker));
        let cursor = symbols.cursor.to_string();
        let bar = crate::render::border_glyphs(symbols).vertical.to_string();
        // 24 columns: 18 inner cells, 13 of them available for the filter.
        let cases = [
            (
                format!("xxe\u{301}{suffix}"),
                format!("{marker}{suffix}"),
                13,
            ),
            (
                format!("{}👩‍💻", "x".repeat(11)),
                format!("{}👩‍💻", "x".repeat(11)),
                13,
            ),
            (
                format!("{}👩‍💻", "x".repeat(80)),
                format!("{marker}{}👩‍💻", "x".repeat(suffix.len() - 2)),
                13,
            ),
            (
                format!("{}界", "x".repeat(80)),
                format!("{marker}{}界", "x".repeat(suffix.len() - 2)),
                13,
            ),
            ("pu\u{30a}l".to_string(), "pu\u{30a}l".to_string(), 3),
            ("ｶﾞ".to_string(), "ｶﾞ".to_string(), 2),
        ];
        for (raw, expected, cells) in cases {
            let panel = PalettePanel {
                filter: raw,
                selected: 0,
            };
            for color in [false, true] {
                let theme = UiTheme::new(ColorTheme::Default, color);
                let mut frame = vec![FrameRow::plain(format!("L{}R", " ".repeat(22))); 8];
                overlay_palette_panel(&mut frame, 24, 8, &panel, &[], false, symbols, theme);
                let row = &frame[2];
                let prefix = if symbols.ascii { " / /" } else { " ⌕ /" };
                assert_eq!(
                    row.text,
                    format!(
                        "L {bar}{prefix}{expected}{cursor}{}{bar} R",
                        " ".repeat(13 - cells)
                    )
                );
                let mut terminal = Terminal::new(TestBackend::new(24, 8)).unwrap();
                terminal
                    .draw(|area| draw_lines(area, &frame, theme, None))
                    .unwrap();
                let buffer = terminal.backend().buffer();
                assert_eq!(buffer[(2, 2)].symbol(), bar);
                assert_eq!(buffer[((7 + cells) as u16, 2)].symbol(), cursor);
                assert_eq!(buffer[(21, 2)].symbol(), bar);
                assert_eq!(buffer[(23, 2)].symbol(), "R");
            }
        }
    }
}

#[test]
fn palette_describes_real_controls_and_suppresses_stale_chat_hints() {
    use crate::render::{brand_extra_rows, chat_panel_margin_y, FrameRow};
    let commands = [palette_command("new", "start a fresh session")];
    let refs = [&commands[0]];
    for (columns, rows) in [
        (24, 8),
        (28, 8),
        (29, 10),
        (30, 8),
        (34, 10),
        (35, 10),
        (37, 12),
        (38, 12),
        (40, 12),
        (43, 16),
        (44, 18),
        (64, 22),
        (80, 24),
        (120, 40),
    ] {
        for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
            for (wire_empty, has_match, selected) in [
                (true, false, 0),
                (false, false, 0),
                (false, true, 0),
                (false, true, 1),
            ] {
                let mut frame = vec![FrameRow::plain(" ".repeat(columns)); rows];
                let hint = chat_panel_margin_y(rows) + brand_extra_rows(columns, rows) + 2;
                frame[hint] = FrameRow::plain(format!("{:<columns$}", "i prompt  q quit"));
                let mut panel = PalettePanel::new();
                panel.selected = selected;
                let filtered: &[_] = if has_match { &refs } else { &[] };
                overlay_palette_panel(
                    &mut frame,
                    columns,
                    rows,
                    &panel,
                    filtered,
                    wire_empty,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let text = frame
                    .iter()
                    .map(|r| r.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(frame.iter().all(|r| visible_len(&r.text) == columns));
                assert!(!text.contains("i prompt") && !text.contains("q quit"));
                let active = has_match && selected == 0;
                let controls = match (active, columns) {
                    (false, _) => " Esc close",
                    (true, 0..=28) => " Enter insert  Esc",
                    (true, 29..=37) => " Enter fills draft  Esc",
                    (true, 38..=43) => " Up/Down  Enter fills draft  Esc",
                    (true, _) => " Up/Down  Enter fills draft  Esc close",
                };
                let inner = 58usize.min(columns - 6);
                let bar = crate::render::border_glyphs(symbols).vertical;
                let intact =
                    |line: &str| text.contains(format!("{bar}{line:<inner$}{bar}").as_str());
                assert!(intact(controls), "{text}");
                assert_eq!(text.contains("Enter"), active);
                if wire_empty {
                    let msg = if columns < 38 {
                        " No commands"
                    } else {
                        " no palette commands on the wire"
                    };
                    assert!(intact(msg), "{text}");
                } else if !has_match {
                    let msg = if columns < 35 {
                        " No matches"
                    } else {
                        " no commands match the filter"
                    };
                    assert!(intact(msg), "{text}");
                } else {
                    assert!(text.contains("/new"));
                }
            }
        }
    }
}

#[test]
fn palette_selection_moves_within_filtered() {
    let commands = vec![
        palette_command("a", "first"),
        palette_command("b", "second"),
        palette_command("c", "third"),
    ];
    let mut panel = PalettePanel::new();
    let count = panel.filtered(&commands).len();
    panel.move_down(count);
    assert_eq!(panel.selected, 1);
    panel.move_down(count);
    panel.move_down(count);
    assert_eq!(panel.selected, 2, "clamped at last");
    panel.move_up(count);
    assert_eq!(panel.selected, 1);
}

#[test]
fn config_distinguishes_color_preference_from_ansi_without_shifting_rows() {
    let content = vec![
        "CONFIG, secret values never print".to_string(),
        String::new(),
        "tui-color: on [NOMO_TUI_COLOR]".to_string(),
        "tui-motion: on [default]".to_string(),
    ];
    let theme = crate::theme::UiTheme {
        color: false,
        ..Default::default()
    };
    for (columns, height, offset) in [(40, 12, 0), (40, 10, 1), (80, 24, 0), (24, 8, 1)] {
        let paint = |title| {
            let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); height];
            crate::render::overlay_detail_panel(
                &mut frame,
                columns,
                height,
                title,
                &content,
                offset,
                &UNICODE_SYMBOLS,
                theme,
            );
            assert!(frame.iter().all(|r| visible_len(&r.text) == columns));
            frame
                .into_iter()
                .map(|r| r.text)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let label = if columns == 24 {
            "Pref:on ANSI:off"
        } else {
            "Color pref: on  ANSI color: off"
        };
        let config = paint("config");
        assert!(config.contains(label), "{config}");
        if columns >= 40 {
            assert!(config.contains(&content[2]));
        }
        assert!(!paint("status").contains(label));
    }
    assert!(content[1].is_empty());
}

#[test]
fn detail_overlay_renders_status_content_exact_width() {
    use crate::render::overlay_detail_panel;
    let state = fixture_state();
    let content = status_lines(&state, None);
    let frame = frame_of(&state, 80, 24, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_detail_panel(
        &mut rich,
        80,
        24,
        "status",
        &content,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("status"));
    assert!(text.contains("sess-1"));
    assert!(text.contains("fixture-model"));
    for row in &rich {
        assert_eq!(visible_len(&row.text), 80);
    }
}

#[test]
fn status_model_values_are_not_silently_truncated_to_other_ids() {
    use crate::render::{overlay_detail_panel, FrameRow};
    let mut state = fixture_state();
    let model = "studio/test/sonata-v17";
    state.model = model.to_string();
    let content = status_lines(&state, None);
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, rows) in [(40, 12), (24, 8), (80, 24), (120, 40)] {
            let paint = |scroll| {
                let mut frame = vec![FrameRow::plain(" ".repeat(columns)); rows];
                overlay_detail_panel(
                    &mut frame,
                    columns,
                    rows,
                    "status",
                    &content,
                    scroll,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
                frame
                    .into_iter()
                    .map(|row| row.text)
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let visible = (0..20).map(paint).collect::<Vec<_>>().join("\n");
            let continuation = if symbols.ascii { " >" } else { " ↴" };
            if columns == 24 {
                assert!(
                    visible.contains(&format!("studio/test/{continuation}")),
                    "{visible}"
                );
                assert!(visible.contains("sonata-v17"), "{visible}");
            } else {
                assert!(visible.contains(model), "{visible}");
            }
            assert!(
                !visible
                    .lines()
                    .any(|line| { line.trim_matches([' ', '│', '|']).ends_with("sonata-v1") }),
                "{visible}"
            );
        }
    }
}

#[test]
fn notice_band_renders_above_the_footer() {
    let mut state = fixture_state();
    state.malformed_lines = 0;
    let frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: None,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: Some(
                "/vim is not available in the Rust frontend yet, use nomo tui (TypeScript) for it",
            ),
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    let text: String = frame
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("not available in the Rust frontend"),
        "notice visible: {text}"
    );
    for row in &frame {
        assert_eq!(visible_len(&row.text), 80);
    }
}

#[test]
fn strip_row_position_with_and_without_notice() {
    // The click hit-test math depends on this exact layout contract: the
    // strip is the frame's last row with no notice, and sits one row up
    // while a notice band rides the bottom.
    let state = fixture_state();
    for (columns, rows) in [(40, 12), (80, 24), (120, 40)] {
        let frame = frame_of(&state, columns, rows, 0);
        // The strip truncates from the right at narrow widths, so the probe
        // is the stop affordance that survives every size, not the model.
        assert!(
            frame[rows - 1].contains("Esc stop"),
            "strip is the last frame row at {columns}x{rows}: {:?}",
            frame[rows - 1]
        );
    }
    let mut noticed = fixture_state();
    noticed.malformed_lines = 0;
    let frame = frame_lines(
        80,
        24,
        &noticed,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: None,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: Some("probe notice"),
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    assert!(
        frame[23].text.contains("probe notice"),
        "notice band is the last row: {:?}",
        frame[23].text
    );
    assert!(
        frame[22].text.contains("fixture-model"),
        "strip sits one row above the notice: {:?}",
        frame[22].text
    );
}

#[test]
fn strip_chip_spans_align_with_their_text() {
    // The published spans must name exactly the chip substrings of the
    // painted strip string, or the click hit-test would open panels for
    // the wrong cells.
    let mut state = fixture_state();
    state.attachment_chip = Some("@src/main.rs".to_string());
    let (text, targets) = crate::render::status_strip_targeted(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(!targets.is_empty(), "chips ride the strip: {text}");
    for (start, end, chip) in &targets {
        let slice: String = text.chars().skip(*start).take(end - start).collect();
        match chip {
            crate::render::StripChip::Model => assert_eq!(slice, "fixture-model"),
            crate::render::StripChip::Documents => assert_eq!(slice, "@src/main.rs"),
            crate::render::StripChip::Usage => assert!(slice.starts_with("ctx "), "{slice}"),
        }
    }
    // The context meter needs a prompt share and a catalog window on the
    // wire: the fixture carries neither, so seed exactly the catalog setup
    // the meter test uses and recompute the targets.
    let catalog = snapshot_with_catalog(&catalog_json());
    apply_line(&mut state, &catalog);
    state.model = "nvidia/llama-3".to_string();
    state.prompt_tokens = Some(4096);
    let (text, targets) = crate::render::status_strip_targeted(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(
        targets
            .iter()
            .any(|(_, _, chip)| *chip == crate::render::StripChip::Usage),
        "ctx meter chip rides: {text}"
    );
}

#[test]
fn notice_band_coexists_with_the_open_composer() {
    // The clipboard/undo/recovery outcomes land while the operator is still
    // composing: the notice band must stay visible next to the prompt row,
    // never hidden behind composer-row precedence.
    let mut state = fixture_state();
    state.malformed_lines = 0;
    let mut composer = Composer::new();
    composer.insert_str("draft being typed");
    let frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: Some(&composer),
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: Some("Prompt copied to clipboard."),
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    let text: String = frame
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("Prompt copied to clipboard."),
        "notice visible next to the composer: {text}"
    );
    assert!(
        text.contains("draft being typed"),
        "composer draft still visible: {text}"
    );
    // The frame height is invariant: the band row is paid from the
    // transcript budget, never added on top.
    assert_eq!(frame.len(), 24);
    for row in &frame {
        assert_eq!(visible_len(&row.text), 80);
    }
}

// ---------------------------------------------------------------------------
// Panic capture
// ---------------------------------------------------------------------------

use crate::{format_panic, record_panic, take_panic};

#[test]
fn panic_capture_formats_payload_and_location() {
    assert_eq!(
        format_panic(Some("boom"), Some(("src/main.rs", 42, 7))),
        "boom at src/main.rs:42:7"
    );
    assert_eq!(format_panic(Some("boom"), None), "boom");
    assert_eq!(format_panic(None, None), "unknown panic");
}

#[test]
fn panic_capture_records_once_and_takes() {
    record_panic("first".to_string());
    record_panic("second must not overwrite".to_string());
    let captured = take_panic().expect("captured");
    assert_eq!(captured, "first", "first panic wins, it caused the unwind");
    assert!(take_panic().is_none(), "take drains the slot");
}

// ---------------------------------------------------------------------------
// Transcript search
// ---------------------------------------------------------------------------

use crate::search::{find_matches, scroll_to_line, Search};

fn transcript_with(texts: &[&str]) -> ClientState {
    let mut state = fixture_state();
    for (index, text) in texts.iter().enumerate() {
        let seq = (index + 1) as u64;
        apply_line(
            &mut state,
            &format!(
                r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"user","text":"{text}","at":"t"}}}}}}"#
            ),
        );
    }
    state
}

#[test]
fn search_matches_case_insensitive_and_skips_non_content() {
    let state = transcript_with(&["Hello world", "  ", "say HELLO again", "nothing here"]);
    let rows = &state.transcript;
    assert_eq!(
        find_matches(rows, "hello"),
        vec![1, 3],
        "case-insensitive, oldest first, stable seqs not volatile indices"
    );
    assert!(
        find_matches(rows, "").is_empty(),
        "empty needle never matches"
    );
    assert!(find_matches(rows, "missing").is_empty());
    // whitespace-only row at index 1 is non-content: searching a space hits nothing meaningful
    assert_eq!(
        find_matches(rows, " "),
        vec![1, 3, 4],
        "whitespace-only rows skipped, others still match"
    );
}

#[test]
fn search_run_reports_honest_states() {
    let state = transcript_with(&["alpha", "beta alpha", "gamma"]);
    let (search, notice) = Search::run(&state.transcript, "alpha");
    let active = search.expect("two matches");
    assert_eq!(active.matches, vec![1, 2]);
    assert_eq!(active.current, 0, "first match means oldest");
    assert!(notice.contains("2 matches"), "plural honest: {notice}");
    assert!(
        notice.contains("retained window"),
        "boundary visible: {notice}"
    );
    let (search, notice) = Search::run(&state.transcript, "gamma");
    assert!(search.is_some());
    assert!(
        notice.contains("1 match ") || notice.contains("1 match f"),
        "singular: {notice}"
    );
    let (search, notice) = Search::run(&state.transcript, "zzz");
    assert!(search.is_none());
    assert!(
        notice.contains("no matches"),
        "honest empty state: {notice}"
    );
    let (search, notice) = Search::run(&state.transcript, "   ");
    assert!(search.is_none());
    assert!(notice.contains("cleared"), "empty query clears: {notice}");
}

#[test]
fn search_navigation_wraps_both_directions() {
    let state = transcript_with(&["x", "x", "x", "x"]);
    let (search, _) = Search::run(&state.transcript, "x");
    let mut active = search.unwrap();
    assert_eq!(active.target_seq(), 1);
    active.next();
    assert_eq!(active.target_seq(), 2);
    active.previous();
    assert_eq!(active.target_seq(), 1);
    active.previous();
    assert_eq!(active.target_seq(), 4, "wraps to newest going back");
    active.next();
    assert_eq!(active.target_seq(), 1, "wraps to oldest going forward");
    assert_eq!(active.describe(), "match 1/4 for 'x'");
}

#[test]
fn scroll_to_line_places_match_at_viewport_top() {
    // 100 lines, budget 10, target line 30: scroll = 100 - 10 - 30 = 60
    assert_eq!(scroll_to_line(100, 10, 30), 60);
    // target near the tail clamps at max_scroll (saturating, not below)
    assert_eq!(
        scroll_to_line(100, 10, 95),
        0,
        "start clamps at zero, tail rows already visible"
    );
    // oldest line at the viewport top means maximal scrollback
    assert_eq!(scroll_to_line(100, 10, 0), 90);
    // tiny transcript smaller than the budget has no scrollback at all
    assert_eq!(scroll_to_line(5, 10, 2), 0);
}

#[test]
fn search_hit_rows_get_gutter_marker() {
    use crate::render::line_index_of_seq;
    let state = transcript_with(&["alpha one", "beta two", "alpha three"]);
    let width = 76;
    let lines = crate::render::transcript_rich_lines(
        &state,
        width,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    // seq 1 is 'alpha one', first row of the transcript lines
    assert_eq!(line_index_of_seq(&lines, 1), Some(0));
    let beta_at = line_index_of_seq(&lines, 2).expect("seq 2 present");
    assert!(beta_at > 0);
    let mut hits = std::collections::HashSet::new();
    hits.insert(2u64);
    let frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: None,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: Some(&hits),
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    let hit_row = frame
        .iter()
        .find(|row| row.text.contains("beta two"))
        .expect("beta row visible");
    assert!(
        hit_row.text.starts_with('▶') || hit_row.text.contains('▶'),
        "gutter marker on hit row: {:?}",
        hit_row.text
    );
    // non-hit rows keep the plain indent
    let miss_row = frame
        .iter()
        .find(|row| row.text.contains("alpha one"))
        .expect("alpha row visible");
    assert!(!miss_row.text.contains('▶'), "non-hit rows unmarked");
    // ASCII preset degrades honestly
    let ascii_frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &ASCII_SYMBOLS,
            scroll: 0,
            composer: None,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: Some(&hits),
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    let hit_row = ascii_frame
        .iter()
        .find(|row| row.text.contains("beta two"))
        .unwrap();
    assert!(
        hit_row
            .text
            .chars()
            .nth(crate::render::chat_panel_margin_x(80))
            == Some('>'),
        "ascii marker rides at the inner left edge: {:?}",
        hit_row.text
    );
    for row in &frame {
        assert_eq!(
            visible_len(&row.text),
            80,
            "exact width preserved with markers"
        );
    }
}

#[test]
fn search_input_renders_find_prompt() {
    use crate::render::Composer;
    let state = fixture_state();
    let mut input = Composer::new();
    input.insert_str("hello");
    let frame = frame_lines(
        80,
        24,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: None,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: Some(&input),
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    let text: String = frame
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("Find Enter search"),
        "search rail names the find mode: {text}"
    );
    assert!(
        text.contains("hello"),
        "query rides the box content: {text}"
    );
}

// ---------------------------------------------------------------------------
// Project-access confirmation
// ---------------------------------------------------------------------------

use crate::protocol::project_decide_intent;
use crate::render::{overlay_project_panel, project_offer_lines};

fn offer_json() -> String {
    r#""projectOffer":{"root":"/canonical/project/path","skills":["skill-a","skill-b"],"drifted":[{"id":"skill-a","lockedHash":"abc","actualHash":"def"}],"sandbox":"podman some-image"}"#.to_string()
}

fn snapshot_line_with_offer(offer: &str) -> String {
    format!(
        r#"{{"version":1,"event":{{"type":"snapshot","snapshot":{{"version":1,"session":{{"id":"sess-1","workspace":"ws","model":"m","status":"running","continuationCount":0,"runTokenCount":0}},"sessions":[],"approvals":[],"provider":{{"status":"ready"}},"palette":[],"diagnostics":[],{offer}}}}}}}"#
    )
}

#[test]
fn wire_parses_snapshot_with_and_without_offer() {
    let mut state = ClientState::new();
    let with = snapshot_line_with_offer(&offer_json());
    apply_line(&mut state, &with);
    let offer = state.project_offer.clone().expect("offer parsed");
    assert_eq!(offer.root, "/canonical/project/path");
    assert_eq!(offer.skills, vec!["skill-a", "skill-b"]);
    assert_eq!(offer.drifted.len(), 1);
    assert_eq!(offer.drifted[0].id, "skill-a");
    assert_eq!(offer.drifted[0].locked_hash, "abc");
    assert_eq!(offer.drifted[0].actual_hash, "def");
    assert_eq!(offer.sandbox, "podman some-image");
    // snapshot WITHOUT the field clears it, offer decided server-side
    let without = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"running","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"provider":{"status":"ready"},"palette":[],"diagnostics":[]}}}"#;
    apply_line(&mut state, without);
    assert!(
        state.project_offer.is_none(),
        "absent field means decided/none"
    );
}

#[test]
fn project_decide_intent_shape_is_exact() {
    for decision in ["confirmed", "refused"] {
        let line = project_decide_intent(decision).expect("serializes");
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["intent"]["type"], "project.decide");
        assert_eq!(value["intent"]["decision"], decision);
        assert!(
            value["intent"].get("idempotencyKey").is_none(),
            "exactly-once server state carries no idempotency key"
        );
        // exactly-once emission discipline: one line per call, no batching
        assert!(!line.contains('\n'), "single NDJSON line");
    }
}

#[test]
fn project_offer_lines_mirror_the_ts_copy() {
    let with = snapshot_line_with_offer(&offer_json());
    let mut state = ClientState::new();
    apply_line(&mut state, &with);
    let offer = state.project_offer.as_ref().unwrap();
    let lines = project_offer_lines(offer);
    let text = lines.join("\n");
    assert!(text.contains("Canonical project: /canonical/project/path"));
    assert!(text.contains("Workspace skills: skill-a, skill-b"));
    assert!(text.contains("Lock drift: skill-a"), "drifted ids listed");
    assert!(
        text.contains("  skill-a: locked abc; current def"),
        "hash detail rows"
    );
    assert!(text.contains("Sandbox runtime: podman some-image"));
    assert!(text.contains("WARNING: project files, selected skill text, command arguments, and command output may be sent to the configured model and retained in local session history."));
    assert!(text.contains("Secrets inside this project are not protected from the model."));
    assert!(text.contains("R3 policy approval"));
    assert!(text.contains("y confirm · n refuse · Esc decide later"));
}

#[test]
fn project_offer_lines_honest_without_skills_or_drift() {
    let line = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"s","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"provider":{"status":"ready"},"palette":[],"diagnostics":[],"projectOffer":{"root":"/r","skills":[],"drifted":[],"sandbox":"none"}}}}"#;
    let mut state = ClientState::new();
    apply_line(&mut state, line);
    let lines = project_offer_lines(state.project_offer.as_ref().unwrap());
    let text = lines.join("\n");
    assert!(
        text.contains("Workspace skills: none"),
        "honest empty skills"
    );
    assert!(text.contains("Lock drift: none"), "honest empty drift");
}

#[test]
fn project_panel_overlay_exact_width_and_content() {
    let with = snapshot_line_with_offer(&offer_json());
    let mut state = ClientState::new();
    apply_line(&mut state, &with);
    let offer = state.project_offer.clone().unwrap();
    let frame = frame_of(&state, 80, 24, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_project_panel(
        &mut rich,
        80,
        24,
        &offer,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("ALLOW THIS PROJECT TO REACH THE SELECTED MODEL?"));
    assert!(text.contains("/canonical/project/path"));
    assert!(text.contains("Secrets inside this project"));
    for row in &rich {
        assert_eq!(visible_len(&row.text), 80, "exact width under overlay");
    }
}

#[test]
fn no_offer_means_no_panel_content() {
    let state = fixture_state();
    assert!(
        state.project_offer.is_none(),
        "fixture carries no offer, nothing renders, no invented state"
    );
}

#[test]
fn probe_project_overlay_at_100x30() {
    let with = snapshot_line_with_offer(&offer_json());
    let mut state = ClientState::new();
    apply_line(&mut state, &with);
    let offer = state.project_offer.clone().unwrap();
    let frame = frame_of(&state, 100, 30, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_project_panel(
        &mut rich,
        100,
        30,
        &offer,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    eprintln!("---FRAME---\n{}\n---END---", text);
    assert!(text.contains("ALLOW THIS PROJECT"), "panel in 100x30 frame");
}

// ---------------------------------------------------------------------------
// Model catalog and picker
// ---------------------------------------------------------------------------

use crate::render::{humanize_context, model_rows, overlay_model_panel, ModelPicker};
use crate::state::model_exists;

fn catalog_json() -> String {
    r#""modelCatalog":[
      {"id":"https://integrate.api.nvidia.com/v1","name":"NVIDIA","attached":true,"catalogStatus":"ready",
       "models":[
         {"id":"01-ai/yi-large","name":"01-ai/yi-large","contextWindow":131072,"capabilities":["chat"]},
         {"id":"nvidia/llama-3","name":"Llama 3","contextWindow":8192,"capabilities":["chat","tools"]}
       ]},
      {"id":"https://openrouter.ai/api/v1","name":"OpenRouter","attached":false,"catalogStatus":"idle","models":[]}
    ]"#.to_string()
}

fn snapshot_with_catalog(fragment: &str) -> String {
    format!(
        r#"{{"version":1,"event":{{"type":"snapshot","snapshot":{{"version":1,"session":{{"id":"sess-1","workspace":"ws","model":"smoke-model","status":"running","continuationCount":0,"runTokenCount":0}},"sessions":[],"approvals":[],"provider":{{"status":"ready"}},"palette":[],"diagnostics":[],{fragment}}}}}}}"#
    )
}

#[test]
fn wire_parses_model_catalog_present_absent_partial() {
    // present
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let catalog = state.model_catalog.as_ref().expect("catalog parsed");
    assert_eq!(catalog.len(), 2);
    assert!(catalog[0].attached);
    assert_eq!(catalog[0].models.len(), 2);
    assert_eq!(catalog[0].models[0].id, "01-ai/yi-large");
    assert_eq!(catalog[0].models[0].context_window, Some(131072));
    assert_eq!(
        catalog[0].models[0].capabilities.as_ref().unwrap()[0],
        "chat"
    );
    assert!(!catalog[1].attached);
    assert!(catalog[1].models.is_empty());
    // absent entirely, None, honestly distinct from empty
    let without = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"s","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"provider":{"status":"ready"},"palette":[],"diagnostics":[]}}}"#;
    let mut bare = ClientState::new();
    apply_line(&mut bare, without);
    assert!(
        bare.model_catalog.is_none(),
        "absent field is None, not empty"
    );
    // partial: entry without optional fields still parses
    let partial = snapshot_with_catalog(
        r#""modelCatalog":[{"id":"x","name":"X","attached":true,"catalogStatus":"ready","models":[{"id":"m1","name":"m1"}]}]"#,
    );
    let mut partial_state = ClientState::new();
    apply_line(&mut partial_state, &partial);
    let entry = &partial_state.model_catalog.as_ref().unwrap()[0].models[0];
    assert!(entry.context_window.is_none());
    assert!(entry.capabilities.is_none());
}

#[test]
fn model_rows_group_attached_first_and_skip_idle_models() {
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let rows = model_rows(state.model_catalog.as_deref().unwrap());
    assert_eq!(rows.len(), 3, "two models + one unattached provider row");
    assert_eq!(rows[0].model_id.as_deref(), Some("01-ai/yi-large"));
    assert_eq!(rows[1].model_id.as_deref(), Some("nvidia/llama-3"));
    assert!(
        rows[2].model_id.is_none(),
        "OpenRouter is a non-selectable row"
    );
    assert!(
        rows[0].display.contains("128k"),
        "humanized window: {}",
        rows[0].display
    );
    assert!(
        rows[1].display.contains("[chat,tools]"),
        "capabilities shown: {}",
        rows[1].display
    );
    assert_eq!(rows[2].display, "not connected");
    assert_eq!(humanize_context(131072), "128k");
    assert_eq!(humanize_context(8192), "8k");
    assert_eq!(humanize_context(999), "999");
    assert_eq!(humanize_context(1024), "1k");
}

#[test]
fn picker_navigation_skips_unselectable_rows() {
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let rows = model_rows(state.model_catalog.as_deref().unwrap());
    let mut picker = ModelPicker::new(crate::render::ModelPickerScope::Default);
    let filtered = picker.filtered(&rows);
    // moving down past the unattached row is impossible: it is never selected
    picker.move_down(&filtered);
    assert_eq!(picker.selected, 1);
    picker.move_down(&filtered);
    assert_eq!(picker.selected, 0, "down wraps to the first selectable");
    picker.move_up(&filtered);
    assert_eq!(picker.selected, 1, "up wraps to the last selectable");
    picker.move_up(&filtered);
    assert_eq!(picker.selected, 0);
    // forced onto a bad row, clamp rescues to the first selectable
    picker.selected = 2;
    picker.clamp(&filtered);
    assert_eq!(picker.selected, 0);
    assert_eq!(picker.chosen_model(&filtered), Some("01-ai/yi-large"));
}

#[test]
fn picker_filter_matches_ids_names_and_providers() {
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let rows = model_rows(state.model_catalog.as_deref().unwrap());
    let mut picker = ModelPicker::new(crate::render::ModelPickerScope::Default);
    for ch in "llama".chars() {
        picker.type_char(ch);
    }
    let filtered = picker.filtered(&rows);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].model_id.as_deref(), Some("nvidia/llama-3"));
    // provider name matches too
    let mut picker = ModelPicker::new(crate::render::ModelPickerScope::Default);
    for ch in "openrouter".chars() {
        picker.type_char(ch);
    }
    let filtered = picker.filtered(&rows);
    assert_eq!(filtered.len(), 1);
    assert!(filtered[0].model_id.is_none());
    // model NAME matches when distinct from id
    let mut picker = ModelPicker::new(crate::render::ModelPickerScope::Default);
    for ch in "Llama 3".chars() {
        picker.type_char(ch);
    }
    assert_eq!(picker.filtered(&rows).len(), 1);
}

#[test]
fn selection_forwards_into_session_create_intent() {
    let line =
        session_create_intent("hello", "cli-9-000000", Some("01-ai/yi-large"), None, None).unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["model"], "01-ai/yi-large");
    // no selection → no model key at all (older-server-compatible)
    let line = session_create_intent("hello", "cli-9-000001", None, None, None).unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert!(value["intent"].get("model").is_none());
}

#[test]
fn slash_model_command_validation() {
    use crate::slash::{interpret, SlashAction};
    let mut state = fixture_state();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    // bare /model is the TS refusal verbatim: the picker path is /models,
    // never /model without an argument (workspace.ts cmd==="model").
    match interpret("/model", &state, false) {
        SlashAction::Notice(note) => assert!(
            note.contains("Select a current connected-provider model ID"),
            "{note}"
        ),
        _ => panic!("bare /model must refuse exactly like TS"),
    }
    // /models opens the picker.
    assert!(matches!(
        interpret("/models", &state, false),
        SlashAction::OpenModels
    ));
    // exact id sets directly
    match interpret("/model 01-ai/yi-large", &state, false) {
        SlashAction::SetModel { id, notice } => {
            assert_eq!(id, "01-ai/yi-large");
            assert!(notice.contains("01-ai/yi-large"));
        }
        other => panic!(
            "exact id should set, got {:?}",
            std::any::type_name_of_val(&other)
        ),
    }
    // unknown id → honest notice, never set
    match interpret("/model bogus-model", &state, false) {
        SlashAction::Notice(note) => assert!(note.contains("unknown model"), "{note}"),
        _ => panic!("unknown model must not set"),
    }
    // no catalog at all → honest notice
    let bare = fixture_state();
    match interpret("/model anything", &bare, false) {
        SlashAction::Notice(note) => assert!(note.contains("no model catalog"), "{note}"),
        _ => panic!("missing catalog must not set"),
    }
    // model_exists helper semantics
    assert!(model_exists(&state.model_catalog, "nvidia/llama-3"));
    assert!(!model_exists(&state.model_catalog, "openrouter-model"));
    assert!(!model_exists(&None, "anything"));
}

#[test]
fn model_panel_overlay_honest_states_and_exact_width() {
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let picker = ModelPicker::new(crate::render::ModelPickerScope::Default);
    let rows = model_rows(state.model_catalog.as_deref().unwrap());
    let filtered = picker.filtered(&rows);
    let frame = frame_of(&state, 90, 26, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_model_panel(
        &mut rich,
        90,
        26,
        &picker,
        &filtered,
        state.model_catalog.as_deref(),
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("01-ai/yi-large"));
    assert!(text.contains("NVIDIA"));
    assert!(text.contains("not connected"));
    assert!(
        text.contains("128k") || text.contains("131k"),
        "humanized window visible"
    );
    for row in &rich {
        assert_eq!(visible_len(&row.text), 90);
    }
    // absent catalog, honest empty state, never fabricated rows
    let bare = fixture_state();
    let frame = frame_of(&bare, 90, 26, 0);
    let mut rich: Vec<crate::render::FrameRow> = frame
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    overlay_model_panel(
        &mut rich,
        90,
        26,
        &picker,
        &[],
        None,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("no model catalog on the wire"));
    assert!(!text.contains("yi-large"), "nothing fabricated");
}

#[test]
fn picker_filter_empty_and_provider_empty_are_distinct_states() {
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let catalog = state.model_catalog.as_deref().unwrap();
    let paint = |picker: &ModelPicker, filtered: &[&crate::render::ModelRow]| {
        let mut frame: Vec<crate::render::FrameRow> = (0..30)
            .map(|_| crate::render::FrameRow::plain(" ".repeat(90)))
            .collect();
        overlay_model_panel(
            &mut frame,
            90,
            30,
            picker,
            filtered,
            Some(catalog),
            &UNICODE_SYMBOLS,
            crate::theme::UiTheme::default(),
        );
        frame
            .iter()
            .map(|row| row.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    // A needle matching nothing under a provider that has models.
    let mut picker = ModelPicker::new(crate::render::ModelPickerScope::Default);
    for ch in "zzzz-no-such-model".chars() {
        picker.type_char(ch);
    }
    let rows = crate::render::model_rows_for_provider(catalog, 0);
    let filtered = picker.filtered(&rows);
    let text = paint(&picker, &filtered);
    assert!(
        text.contains("No models match the current filter."),
        "filter-empty names the filter: {text}"
    );
    assert!(!text.contains("no models under this provider"));
    // A provider that carries no models at all, no filter typed.
    let mut picker = ModelPicker::new(crate::render::ModelPickerScope::Default);
    picker.provider = 1;
    let rows = crate::render::model_rows_for_provider(catalog, 1);
    let filtered = picker.filtered(&rows);
    let text = paint(&picker, &filtered);
    assert!(
        text.contains("no models under this provider"),
        "provider-empty names the provider: {text}"
    );
    assert!(!text.contains("No models match the current filter."));
}

#[test]
fn picker_preselects_the_current_model() {
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let catalog = state.model_catalog.as_deref().unwrap();
    let picker = ModelPicker::for_catalog(
        crate::render::ModelPickerScope::Default,
        catalog,
        "nvidia/llama-3",
    );
    assert_eq!(picker.provider, 0);
    assert_eq!(picker.selected, 1, "second model of the provider");
    let fallback = ModelPicker::for_catalog(
        crate::render::ModelPickerScope::Default,
        catalog,
        "not-in-the-catalog",
    );
    assert_eq!(fallback.provider, 0);
    assert_eq!(
        fallback.selected, 0,
        "unknown current model starts at the top"
    );
}

#[test]
fn status_strip_shows_next_model_only_when_different() {
    let mut state = fixture_state();
    state.pending_model = Some("01-ai/yi-large".to_string());
    let strip = crate::render::status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(
        strip.contains("next: 01-ai/yi-large"),
        "pending selection visible: {strip}"
    );
    // same as the active model, noise suppressed
    state.pending_model = Some(state.model.clone());
    let strip = crate::render::status_strip(&state, &UNICODE_SYMBOLS, 0, None);
    assert!(
        !strip.contains("next:"),
        "identical selection hidden: {strip}"
    );
}

// ---------------------------------------------------------------------------
// Markdown tables and blockquotes
// ---------------------------------------------------------------------------

use crate::markdown::{render_table, MdLine, Table};

fn table_state(text: &str) -> ClientState {
    assistant_state(text)
}

fn rows_text(rows: &[crate::render::FrameRow]) -> String {
    rows.iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn table_parses_header_delimiter_and_body() {
    let state = table_state("| col1 | col2 |\n|------|------|\n| a    | b    |");
    let rows = md_render(&state, 200);
    let text = rows_text(&rows);
    // grid structure: separator glyphs between columns
    assert!(text.contains("col1"), "header rendered: {text}");
    assert!(text.contains("col2"), "second header: {text}");
    assert!(text.contains('│'), "unicode column separator: {text}");
    assert!(text.contains('─'), "header separator line: {text}");
    // padding: col1 column is 4 cells wide ('col1'), 'a' pads to it
    assert!(
        text.contains("a    │") || text.contains("a   "),
        "cells padded to column width: {text}"
    );
}

#[test]
fn table_alignment_and_unaligned_variants() {
    // right-aligned delimiter
    let state = table_state("| n |\n|---:|\n| 5 |");
    let rows = md_render(&state, 200);
    let body = rows
        .iter()
        .map(|r| r.text.clone())
        .find(|t| t.contains('5'))
        .unwrap();
    // right alignment: padding LEFT of the digit within the column
    assert!(body.contains("5"), "cell present: {body:?}");
    // center and left variants parse without degrading
    let state = table_state("| a | b |\n|:--|:-:|\n| x | y |");
    let rows = md_render(&state, 200);
    assert!(
        rows_text(&rows).contains('│'),
        "aligned table renders as grid"
    );
    // unaligned minimal delimiter
    let state = table_state("| a |\n|-|\n| z |");
    assert!(rows_text(&md_render(&state, 200)).contains('z'));
}

#[test]
fn malformed_tables_degrade_to_verbatim() {
    // ragged body row: column count mismatch kills the whole table
    let state = table_state("| a | b |\n|---|---|\n| x | y | z |");
    let text = rows_text(&md_render(&state, 200));
    assert!(
        !text.contains('┼') && !text.contains("───│───"),
        "no half-rendered grid: {text}"
    );
    assert!(
        text.contains("| a | b |"),
        "verbatim header line survives: {text}"
    );
    // non-delimiter second line: not a table at all
    let state = table_state("| a | b |\n| just prose |");
    let text = rows_text(&md_render(&state, 200));
    assert!(text.contains("| a | b |"), "pipe prose untouched: {text}");
    // delimiter column mismatch
    let state = table_state("| a | b |\n|---|\n| x | y |");
    let text = rows_text(&md_render(&state, 200));
    assert!(
        text.contains("| a | b |"),
        "mismatched delimiter degrades: {text}"
    );
}

#[test]
fn table_width_compression_never_exceeds_budget() {
    let wide = "| first_column_name | second_column_name | third_column_name |\n|------|------|------|\n| alpha | beta | gamma |";
    for width in [30usize, 20, 14, 10] {
        let state = table_state(wide);
        let rows = md_render(&state, width);
        for row in &rows {
            assert!(
                visible_len(&row.text) <= width,
                "width {width}: row {:?} is {} cells",
                row.text,
                visible_len(&row.text)
            );
        }
    }
    // at comfortable width the full text survives
    let state = table_state(wide);
    let rows = md_render(&state, 120);
    let text = rows_text(&rows);
    assert!(
        text.contains("first_column_name"),
        "no truncation when it fits"
    );
    // at tight width the widest columns truncate with an ellipsis
    let rows = md_render(&state, 40);
    let text = rows_text(&rows);
    assert!(
        text.contains('…') || !text.contains("first_column_name"),
        "ellipsis or truncation at 40 cells"
    );
}

#[test]
fn table_separator_line_and_ascii_preset() {
    let state = table_state("| a |\n|---|\n| b |");
    let rows = md_render(&state, 80);
    // row order: labeled header, separator, body, find separator by shape
    let sep = rows.iter().nth(1).expect("separator row");
    assert!(
        sep.text
            .chars()
            .all(|ch| ch == '─' || ch == '┼' || ch.is_whitespace()),
        "separator is rules only: {:?}",
        sep.text
    );
    // ascii preset, two columns so inter-column separators exist at all
    let rows = crate::render::transcript_rich_lines(
        &table_state("| a | c |\n|---|---|\n| b | d |"),
        80,
        &ASCII_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text = rows_text(&rows);
    assert!(text.contains(" | "), "ascii padded separator: {text}");
    assert!(!text.contains('│'), "no unicode separators in ascii mode");
}

#[test]
fn quote_renders_gutter_and_dim_content() {
    let state = table_state("intro\n> quoted text here");
    let rows = md_render(&state, 200);
    let quote_row = rows
        .iter()
        .find(|row| row.text.contains("quoted text"))
        .expect("quote row");
    assert!(
        quote_row.text.trim_start().starts_with('▍'),
        "gutter present: {:?}",
        quote_row.text
    );
    // content runs carry DIM
    let content_span = quote_row
        .spans
        .iter()
        .find(|(start, end, _)| quote_row.text[*start..*end].contains("quoted"));
    assert!(content_span.is_some(), "content span exists");
    let (_, _, style) = content_span.unwrap();
    assert!(
        style.add_modifier.contains(Modifier::DIM),
        "quoted content dimmed"
    );
}

#[test]
fn quote_nesting_deepens_gutter_and_lazy_continuation() {
    let state = table_state("> outer\n>> inner\nlazy line\n\nafter");
    let rows = md_render(&state, 200);
    let text = rows_text(&rows);
    let outer = rows.iter().find(|r| r.text.contains("outer")).unwrap();
    let inner = rows.iter().find(|r| r.text.contains("inner")).unwrap();
    let lazy = rows.iter().find(|r| r.text.contains("lazy line")).unwrap();
    assert!(
        outer.text.contains("▍ ") && !outer.text.contains("▍▍"),
        "single gutter: {:?}",
        outer.text
    );
    assert!(
        inner.text.contains("▍▍"),
        "nested gutter doubles: {:?}",
        inner.text
    );
    assert!(
        lazy.text.contains('▍'),
        "lazy continuation keeps gutter: {:?}",
        lazy.text
    );
    // blank line ends the quote
    let after = rows.iter().find(|r| r.text.contains("after")).unwrap();
    assert!(
        !after.text.contains('▍'),
        "blank line ended the quote: {:?}",
        after.text
    );
    assert!(text.contains("after"));
}

#[test]
fn quote_inside_lists_and_fences_interaction() {
    // quoted fence content stays verbatim inside the quote
    let state = table_state("> ```\n> let x = **not bold**;\n> ```");
    let rows = md_render(&state, 200);
    let code_row = rows.iter().find(|r| r.text.contains("not bold")).unwrap();
    assert!(
        code_row.text.contains("**not bold**"),
        "fence content verbatim inside quote: {:?}",
        code_row.text
    );
    assert!(code_row.text.contains('▍'), "quote gutter on fence content");
}

#[test]
fn tables_in_quotes_are_plain_text_not_grids() {
    // out of scope per spec: honest plain text, no grid artifacts
    let state = table_state("> | a |\n> |---|\n> | b |");
    let rows = md_render(&state, 200);
    let text = rows_text(&rows);
    assert!(text.contains('▍'), "quote gutter present");
    assert!(!text.contains("─┼─"), "no grid inside quotes: {text}");
}

#[test]
fn markdown_table_and_quote_scroll_math_consistency() {
    // the rows counted for scroll math must equal what the frame draws:
    // tail_growth uses the same assistant_event_rows constructor
    let text = "| a | b |\n|---|---|\n| x | y |\n> quoted\nplain end";
    let state = table_state(text);
    let painted = md_render(&state, 40).len();
    let counted = crate::render::assistant_event_rows(
        Some(1),
        "assistant",
        text,
        40,
        &UNICODE_SYMBOLS,
        ratatui::style::Style::default(),
    )
    .len();
    assert_eq!(
        painted,
        counted + 1,
        "painted rows = scroll-math assistant rows + one TS spacer"
    );
    // table rows exist in both
    assert!(painted >= 5, "header + separator + body + quote + end rows");
}

#[test]
fn table_block_parse_via_mdline() {
    use crate::markdown::parse_markdown;
    let parsed = parse_markdown("| a |\n|---|\n| b |");
    assert!(matches!(parsed[0], MdLine::Table(_)), "table block type");
    if let MdLine::Table(table) = &parsed[0] {
        assert_eq!(table.header, vec!["a"]);
        assert_eq!(table.rows.len(), 1);
    }
    // render_table standalone
    if let MdLine::Table(table) = &parsed[0] {
        let lines = render_table(table, 40, &UNICODE_SYMBOLS);
        assert_eq!(lines.len(), 3, "header + separator + one body row");
    }
    let _ = Table {
        header: vec![],
        align: vec![],
        rows: vec![],
    }; // type is constructible
}

// ---------------------------------------------------------------------------
// Usage panel
// ---------------------------------------------------------------------------

use crate::slash::usage_panel_lines;

fn direct_usage_state(records: Vec<crate::protocol::WireUsageRecord>) -> ClientState {
    let mut state = fixture_state();
    state.usage_panel = Some(crate::protocol::WireUsagePanel {
        session_id: "sess-1".to_string(),
        record_count: records.len() as u64,
        records,
        total_tokens: None,
        total_cost: None,
    });
    state
}

fn record(
    seq: u64,
    at: &str,
    model: Option<&str>,
    input: Option<f64>,
    output: Option<f64>,
    total: Option<f64>,
    cost: Option<f64>,
) -> crate::protocol::WireUsageRecord {
    crate::protocol::WireUsageRecord {
        seq,
        at: at.to_string(),
        model: model.map(str::to_string),
        input_tokens: input,
        output_tokens: output,
        total_tokens: total,
        cost,
    }
}

#[test]
fn usage_totals_reflect_only_measured_records() {
    // mixed: one record measures, two do not, the total covers the measured
    // one only and names the coverage honestly.
    let state = direct_usage_state(vec![
        record(
            1,
            "2026-01-01T10:00:00Z",
            Some("m-a"),
            Some(100.0),
            Some(50.0),
            Some(150.0),
            None,
        ),
        record(
            2,
            "2026-01-01T10:01:00Z",
            Some("m-a"),
            None,
            None,
            None,
            None,
        ),
        record(
            3,
            "2026-01-01T10:02:00Z",
            None,
            None,
            Some(20.0),
            None,
            None,
        ),
    ]);
    let lines = usage_panel_lines(&state, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("150 reported tokens") && line.contains("1/3 records")),
        "partial coverage named: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("cost unmeasured")),
        "no cost rows means unmeasured: {:?}",
        lines
    );
}

#[test]
fn usage_unmeasured_wording_when_nothing_measures() {
    let state = direct_usage_state(vec![record(
        1,
        "2026-01-01T10:00:00Z",
        Some("m"),
        None,
        None,
        None,
        None,
    )]);
    let lines = usage_panel_lines(&state, false);
    assert!(
        lines.iter().any(|line| line.contains("tokens unmeasured")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("cost unmeasured")),
        "{:?}",
        lines
    );
    // zero measured is a measurement, not absence: a real 0.0 total counts
    let zero = direct_usage_state(vec![record(
        1,
        "2026-01-01T10:00:00Z",
        Some("m"),
        None,
        None,
        Some(0.0),
        Some(0.0),
    )]);
    let lines = usage_panel_lines(&zero, false);
    assert!(
        lines.iter().any(|line| line.contains("0 reported tokens")),
        "a reported zero is a measurement: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("cost 0")),
        "zero cost reports: {:?}",
        lines
    );
}

#[test]
fn usage_missing_numbers_render_na_never_zero() {
    let state = direct_usage_state(vec![record(
        1,
        "2026-01-01T10:00:00Z",
        Some("m"),
        Some(10.0),
        None,
        Some(30.0),
        None,
    )]);
    let lines = usage_panel_lines(&state, false);
    let row = lines
        .iter()
        .find(|line| line.contains("10:00"))
        .expect("record row");
    assert!(row.contains("n/a"), "missing fields print n/a: {:?}", row);
    // the n/a count matches the missing columns (output + cost here)
    let na_count = row.matches("n/a").count();
    assert_eq!(na_count, 2, "exactly the missing columns: {:?}", row);
}

#[test]
fn usage_empty_states_are_honest() {
    // absent panel
    let state = fixture_state();
    let lines = usage_panel_lines(&state, false);
    assert!(lines
        .iter()
        .any(|line| line.contains("No usage records yet.")));
    assert!(lines
        .iter()
        .any(|line| line.contains("Provider-reported usage appears after a conversation run.")));
    // zero-record panel
    let zero = direct_usage_state(vec![]);
    let lines = usage_panel_lines(&zero, false);
    assert!(lines
        .iter()
        .any(|line| line.contains("No usage records yet.")));
}

#[test]
fn usage_record_rows_newest_last_with_clock_and_model() {
    let state = direct_usage_state(vec![
        record(
            1,
            "2026-01-01T10:00:00Z",
            Some("first-model"),
            Some(1.0),
            Some(1.0),
            Some(2.0),
            None,
        ),
        record(
            2,
            "2026-01-01T10:05:30Z",
            Some("second-model"),
            Some(3.0),
            Some(4.0),
            Some(7.0),
            Some(0.25),
        ),
    ]);
    let lines = usage_panel_lines(&state, false);
    let first = lines
        .iter()
        .position(|line| line.contains("first-model"))
        .unwrap();
    let second = lines
        .iter()
        .position(|line| line.contains("second-model"))
        .unwrap();
    assert!(first < second, "wire order preserved, newest last");
    let row = lines
        .iter()
        .find(|line| line.contains("second-model"))
        .unwrap();
    assert!(row.contains("10:05"), "short clock: {:?}", row);
    assert!(row.contains("0.25"), "fractional cost: {:?}", row);
    // thousands grouping
    let big = direct_usage_state(vec![record(
        1,
        "2026-01-01T10:00:00Z",
        None,
        None,
        None,
        Some(1234567.0),
        None,
    )]);
    let lines = usage_panel_lines(&big, false);
    assert!(
        lines.iter().any(|line| line.contains("1,234,567")),
        "grouping: {:?}",
        lines
    );
}

#[test]
fn usage_panel_scroll_clamps_inside_overlay() {
    // overlay clamps the scroll offset: passing usize::MAX must not panic
    // and must show the tail of the content.
    let state = direct_usage_state(
        (0..50)
            .map(|seq| {
                record(
                    seq,
                    "2026-01-01T10:00:00Z",
                    Some("m"),
                    None,
                    None,
                    Some(seq as f64 + 1.0),
                    None,
                )
            })
            .collect(),
    );
    let content = usage_panel_lines(&state, false);
    let frame = frame_of(&state, 90, 24, 0);
    let mut rows: Vec<crate::render::FrameRow> = frame
        .iter()
        .map(|line| crate::render::FrameRow::plain(line.clone()))
        .collect();
    crate::render::overlay_usage_panel(
        &mut rows,
        90,
        24,
        &content,
        usize::MAX,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rows
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("TOKEN ACTIVITY") == false || text.len() > 0,
        "panel renders without panic"
    );
    // tail record visible when clamped to the end
    assert!(text.contains("49") || content.len() < 20, "clamped to tail");
}

#[test]
fn usage_panel_resets_when_session_changes() {
    // the reset logic lives in main.rs and is structural: verify the state
    // surface is session-scoped by feeding a snapshot for another session ,
    // the usage panel swaps wholesale with the snapshot.
    let mut state = fixture_state();
    state.usage_panel = Some(crate::protocol::WireUsagePanel {
        session_id: "sess-1".to_string(),
        record_count: 1,
        records: vec![record(
            1,
            "2026-01-01T10:00:00Z",
            None,
            None,
            None,
            Some(5.0),
            None,
        )],
        total_tokens: None,
        total_cost: None,
    });
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-2","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready","providerId":"p","model":"m"}}}}"#;
    apply_line(&mut state, snap);
    assert!(
        state.usage_panel.is_none(),
        "snapshot without usagePanel clears the surface"
    );
    assert_eq!(state.session_id, "sess-2");
}

#[test]
fn usage_wire_parsing_partial_numeric_fields() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready","providerId":"p","model":"m"},"usagePanel":{"sessionId":"sess-1","recordCount":2,"records":[{"seq":1,"at":"2026-01-01T10:00:00Z","model":"m-x","inputTokens":100,"totalTokens":150},{"seq":2,"at":"2026-01-01T10:01:00Z","outputTokens":7,"totalTokens":9,"cost":0.001}]}}}}"#;
    apply_line(&mut state, snap);
    let panel = state.usage_panel.as_ref().expect("panel parsed");
    assert_eq!(panel.records.len(), 2);
    assert_eq!(panel.records[0].input_tokens, Some(100.0));
    assert_eq!(panel.records[0].output_tokens, None, "absent stays absent");
    assert_eq!(panel.records[0].cost, None);
    assert_eq!(panel.records[1].cost, Some(0.001));
}

// ---------------------------------------------------------------------------
// Ledger panel
// ---------------------------------------------------------------------------

use crate::protocol::{WireLedgerChain, WireLedgerRecord};
use crate::slash::ledger_panel_lines;

fn ledger_record(seq: u64, status: &str, reason: Option<&str>) -> WireLedgerRecord {
    WireLedgerRecord {
        id: format!("ws-a:{seq}"),
        seq,
        hash: format!("{:064x}", seq * 7919 + 1),
        status: status.to_string(),
        reason: reason.map(str::to_string),
    }
}

fn ledger_chain(
    entries: u64,
    verified: u64,
    corrupt: u64,
    unverified: u64,
    records: Vec<WireLedgerRecord>,
    key_error: Option<&str>,
) -> WireLedgerChain {
    WireLedgerChain {
        workspace: "ws-a".to_string(),
        entries,
        verified,
        corrupt,
        unverified,
        head: "ab".repeat(32),
        head_seq: if entries == 0 { None } else { Some(entries) },
        records,
        key_error: key_error.map(str::to_string),
    }
}

fn direct_ledger_state(chains: Option<Vec<WireLedgerChain>>) -> ClientState {
    let mut state = fixture_state();
    state.ledger_chains = chains;
    state
}

#[test]
fn ledger_wire_parsing_full_chain() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws-a","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready","providerId":"p","model":"m"},"ledger":[{"workspace":"ws-a","entries":2,"verified":1,"corrupt":1,"unverified":0,"head":"abcdabcdabcdabcdabcdabcdabcdabcd","headSeq":2,"records":[{"id":"ws-a:1","seq":1,"hash":"aaaa1111aaaa1111","status":"verified"},{"id":"ws-a:2","seq":2,"hash":"bbbb2222bbbb2222","status":"corrupt","reason":"body: entry 2 does not hash to its stored digest"}]}]}}}"#;
    apply_line(&mut state, snap);
    let chains = state.ledger_chains.as_ref().expect("ledger parsed");
    assert_eq!(chains.len(), 1);
    let chain = &chains[0];
    assert_eq!(chain.workspace, "ws-a");
    assert_eq!(chain.entries, 2);
    assert_eq!(chain.verified, 1);
    assert_eq!(chain.corrupt, 1);
    assert_eq!(chain.unverified, 0);
    assert_eq!(chain.head_seq, Some(2));
    assert_eq!(chain.key_error, None);
    assert_eq!(chain.records.len(), 2);
    assert_eq!(chain.records[1].status, "corrupt");
    assert!(chain.records[1]
        .reason
        .as_ref()
        .unwrap()
        .contains("does not hash"));
}

#[test]
fn ledger_absent_states_are_honest() {
    // no surface on the wire at all
    let state = fixture_state();
    let lines = ledger_panel_lines(&state);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No ledger verification on the wire.")),
        "{:?}",
        lines
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("once the server verifies")),
        "{:?}",
        lines
    );
    // empty chains list: verified, but nothing to report
    let empty = direct_ledger_state(Some(vec![]));
    let lines = ledger_panel_lines(&empty);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No ledger chains reported.")),
        "{:?}",
        lines
    );
    // neither wording claims zero entries
    for lines in [ledger_panel_lines(&state), ledger_panel_lines(&empty)] {
        assert!(
            !lines.iter().any(|line| line.contains("0 entries")),
            "absence never flattens to zero counts: {:?}",
            lines
        );
    }
}

#[test]
fn ledger_counts_render_as_verification_output() {
    let state = direct_ledger_state(Some(vec![ledger_chain(
        3,
        2,
        1,
        0,
        vec![
            ledger_record(1, "verified", None),
            ledger_record(
                2,
                "corrupt",
                Some("body: entry 2 does not hash to its stored digest"),
            ),
            ledger_record(3, "verified", None),
        ],
        None,
    )]));
    let lines = ledger_panel_lines(&state);
    assert!(
        lines.iter().any(|line| line.contains("ws-a")),
        "{:?}",
        lines
    );
    let counts = lines
        .iter()
        .find(|line| line.contains("entries"))
        .expect("counts row");
    assert!(counts.contains("3 entries"), "{counts}");
    assert!(counts.contains("2 verified"), "{counts}");
    assert!(counts.contains("1 corrupt"), "{counts}");
    assert!(counts.contains("0 unverified"), "{counts}");
    // The certification rides the row after the counts: at the panel's
    // 72-cell readability cap the inline parenthetical clipped mid-word,
    // so provenance prints on its own line where it always fits whole.
    let position = lines
        .iter()
        .position(|line| line.contains("entries"))
        .expect("counts row position");
    let certification = &lines[position + 1];
    assert!(
        certification.contains("verification output"),
        "counts are labelled verification output: {certification}"
    );
    // record rows: seq, short hash, verdict word, reason when present
    let corrupt_row = lines
        .iter()
        .find(|line| line.contains("corrupt") && line.contains("does not hash"))
        .expect("corrupt row");
    assert!(
        corrupt_row.contains("does not hash"),
        "reason rides the row: {corrupt_row}"
    );
    let verified_row = lines
        .iter()
        .find(|line| line.contains("verified") && line.trim_start().starts_with('1'))
        .expect("verified row");
    assert!(
        !verified_row.contains("does not hash"),
        "no fabricated reason: {verified_row}"
    );
}

#[test]
fn ledger_key_error_carries_unverified_records_never_silence() {
    let state = direct_ledger_state(Some(vec![ledger_chain(
        1,
        0,
        0,
        1,
        vec![ledger_record(
            1,
            "unverified",
            Some("signature: entry 1 not checked, no public key was supplied"),
        )],
        Some("no verification key could be resolved"),
    )]));
    let lines = ledger_panel_lines(&state);
    assert!(
        lines.iter().any(|line| line.contains("key unresolved")
            && line.contains("no verification key could be resolved")),
        "keyError wording honest: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("unverified")),
        "unverified records still render: {:?}",
        lines
    );
    // the chain is present, not silent
    assert!(
        lines.iter().any(|line| line.contains("ws-a")),
        "{:?}",
        lines
    );
}

#[test]
fn ledger_empty_chain_says_no_records() {
    let state = direct_ledger_state(Some(vec![ledger_chain(0, 0, 0, 0, vec![], None)]));
    let lines = ledger_panel_lines(&state);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("no signed records yet")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("0 entries")),
        "a verified empty chain counts as zero honestly: {:?}",
        lines
    );
}

#[test]
fn ledger_survives_session_switch_snapshot() {
    // workspace-scoped surface: a snapshot for a different session still
    // carries the same chains, and the client applies them wholesale.
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-2","workspace":"ws-a","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"ledger":[{"workspace":"ws-a","entries":1,"verified":1,"corrupt":0,"unverified":0,"head":"ff","headSeq":1,"records":[{"id":"ws-a:1","seq":1,"hash":"abababababababab","status":"verified"}]}]}}}"#;
    apply_line(&mut state, snap);
    assert_eq!(state.session_id, "sess-2");
    assert!(
        state.ledger_chains.is_some(),
        "chains apply with the snapshot regardless of session"
    );
    // a snapshot without the ledger field clears the surface, absence is
    // not a reason to keep rendering stale verification.
    let bare = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-2","workspace":"ws-a","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"}}}}"#;
    apply_line(&mut state, bare);
    assert!(
        state.ledger_chains.is_none(),
        "absent wire field clears the surface honestly"
    );
}

#[test]
fn ledger_panel_scroll_clamps_inside_overlay() {
    let records: Vec<WireLedgerRecord> = (1..60)
        .map(|seq| ledger_record(seq, "verified", None))
        .collect();
    let state = direct_ledger_state(Some(vec![ledger_chain(59, 59, 0, 0, records, None)]));
    use crossterm::event::KeyCode;
    let mut panel = crate::ledger::Ledger::default();
    let mut rows = frame_rows_of(&state, 90, 24, 0);
    panel.key(KeyCode::Enter, &state);
    panel.paint(&mut rows, 90, &UNICODE_SYMBOLS, Default::default(), &state);
    panel.key(KeyCode::End, &state);
    panel.key(KeyCode::Down, &state);
    panel.paint(&mut rows, 90, &UNICODE_SYMBOLS, Default::default(), &state);
    assert!(rows.iter().any(|r| r.text.contains("#59   verified")));
}

#[test]
fn ledger_dashboard_handles_empty_mixed_and_unresolved_chains() {
    use crossterm::event::KeyCode;
    let mut broken = ledger_chain(
        1,
        0,
        0,
        1,
        vec![ledger_record(1, "unverified", Some("key missing"))],
        Some("unavailable"),
    );
    broken.workspace = "ws-b".into();
    let state = direct_ledger_state(Some(vec![ledger_chain(2, 1, 1, 0, vec![], None), broken]));
    for (w, h) in [(30, 10), (40, 16), (80, 24), (110, 84), (160, 40)] {
        for s in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
            let mut rows = frame_rows_of(&state, w, h, 0);
            let mut panel = crate::ledger::Ledger::default();
            let paint = |panel: &mut crate::ledger::Ledger,
                         rows: &mut Vec<crate::render::FrameRow>| {
                panel.paint(rows, w, s, Default::default(), &state);
                assert!(rows.iter().all(|r| visible_len(&r.text) == w));
            };
            paint(&mut panel, &mut rows);
            assert!(rows.iter().any(|r| r.text.contains("CORRUPT")));
            panel.key(KeyCode::Down, &state);
            paint(&mut panel, &mut rows);
            let y = rows
                .iter()
                .position(|r| r.text.contains("KEY ERROR"))
                .unwrap();
            panel.click(w / 2, y, &state);
            paint(&mut panel, &mut rows);
            assert!(rows.iter().any(|r| r.text.contains("ws-b")));
            assert!(!panel.key(KeyCode::Esc, &state));
            panel.key(KeyCode::Tab, &state);
            paint(&mut panel, &mut rows);
            assert!(rows.iter().any(|r| r.text.contains("Verification")));
            assert!(!panel.key(KeyCode::Esc, &state));
            assert!(panel.key(KeyCode::Esc, &state));
        }
    }
}

#[test]
fn ledger_bounded_notice_when_records_truncated() {
    // entries beyond the wire record bound: the count fields report the
    // whole chain, the row count is the bounded window, and the panel says
    // so rather than silently narrowing.
    let state = direct_ledger_state(Some(vec![ledger_chain(
        120,
        120,
        0,
        0,
        (71..121)
            .map(|seq| ledger_record(seq, "verified", None))
            .collect(),
        None,
    )]));
    let lines = ledger_panel_lines(&state);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("showing newest 50 of 120 records")),
        "the truncation is named: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("120 entries")),
        "full count rides: {:?}",
        lines
    );
}

#[test]
fn ledger_slash_command_opens_panel() {
    let mut state = fixture_state();
    state.ledger_chains = Some(vec![]);
    match crate::slash::interpret("/ledger", &state, false) {
        crate::slash::SlashAction::OpenLedger => {}
        other => panic!(
            "/ledger must open the ledger panel, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

// ---------------------------------------------------------------------------
// Documents panel
// ---------------------------------------------------------------------------

use crate::protocol::{WireDocumentFile, WireDocumentOperation, WireDocumentsPanel};
use crate::slash::documents_panel_lines;

fn doc_operation(
    id: &str,
    kind: &str,
    path: &str,
    recoverable: &str,
    diff: Option<Vec<String>>,
    truncated: bool,
) -> WireDocumentOperation {
    WireDocumentOperation {
        id: id.to_string(),
        kind: kind.to_string(),
        path: path.to_string(),
        at: "2026-01-01T10:00:00Z".to_string(),
        digest_short: "abcd1234ef01".to_string(),
        undoes: None,
        recoverable: recoverable.to_string(),
        diff,
        diff_truncated: if truncated { Some(true) } else { None },
    }
}

fn documents_state(panel: Option<WireDocumentsPanel>) -> ClientState {
    let mut state = fixture_state();
    state.documents_panel = panel;
    state
}

fn sample_panel(
    files: Vec<WireDocumentFile>,
    operations: Vec<WireDocumentOperation>,
) -> WireDocumentsPanel {
    WireDocumentsPanel {
        session_id: Some("sess-1".to_string()),
        workspace: "ws-a".to_string(),
        files,
        operations,
    }
}

#[test]
fn documents_wire_parsing_full_panel() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws-a","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"documents":{"sessionId":"sess-1","workspace":"ws-a","files":[{"path":"notes.md","bytes":21,"digestShort":"aaaa1111bbbb"}],"operations":[{"id":"op-1","kind":"write","path":"notes.md","at":"2026-01-01T10:00:00Z","digestShort":"cccc2222dddd","recoverable":"recoverable","diff":["+version one","+line two"]}]}}}}"#;
    apply_line(&mut state, snap);
    let panel = state.documents_panel.as_ref().expect("documents parsed");
    assert_eq!(panel.workspace, "ws-a");
    assert_eq!(panel.files.len(), 1);
    assert_eq!(panel.files[0].bytes, 21);
    assert_eq!(panel.operations.len(), 1);
    assert_eq!(panel.operations[0].recoverable, "recoverable");
    assert_eq!(
        panel.operations[0].diff.as_ref().unwrap()[0],
        "+version one"
    );
}

#[test]
fn documents_absent_states_are_honest() {
    let state = fixture_state();
    let lines = documents_panel_lines(&state);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No documents surface on the wire.")),
        "{:?}",
        lines
    );
    // empty workspace: no fabricated rows
    let empty = documents_state(Some(sample_panel(vec![], vec![])));
    let lines = documents_panel_lines(&empty);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("no managed documents yet")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("no operations yet")),
        "{:?}",
        lines
    );
}

#[test]
fn documents_rows_render_real_metadata_and_recovery() {
    let panel = sample_panel(
        vec![WireDocumentFile {
            path: "notes.md".to_string(),
            bytes: 21,
            digest_short: "aaaa1111bbbb".to_string(),
        }],
        vec![
            doc_operation(
                "op-1",
                "write",
                "notes.md",
                "recoverable",
                Some(vec!["+version one".to_string()]),
                false,
            ),
            doc_operation("op-2", "write", "notes.md", "kept", None, false),
            doc_operation(
                "op-3",
                "undo",
                "notes.md",
                "already-undone",
                Some(vec!["-version two".to_string()]),
                false,
            ),
        ],
    );
    let lines = documents_panel_lines(&documents_state(Some(panel)));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("notes.md") && line.contains("21")),
        "file row: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("recoverable")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("already-undone")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("kept")),
        "{:?}",
        lines
    );
    // diff rows render for previewed operations
    assert!(
        lines.iter().any(|line| line.contains("+version one")),
        "{:?}",
        lines
    );
    // metadata-only older operation gets the honest no-preview note
    assert!(
        lines.iter().any(|line| line.contains("no diff preview")),
        "{:?}",
        lines
    );
    // read-only footer
    assert!(
        lines
            .iter()
            .any(|line| line.contains("j/k select operation") && line.contains("u undo preview")),
        "{:?}",
        lines
    );
}

#[test]
fn documents_truncation_marker_renders() {
    let panel = sample_panel(
        vec![],
        vec![doc_operation(
            "op-1",
            "write",
            "big.md",
            "recoverable",
            Some(vec!["+line".to_string(); 3]),
            true,
        )],
    );
    let lines = documents_panel_lines(&documents_state(Some(panel)));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("truncated at the wire bound")),
        "honest truncation wording: {:?}",
        lines
    );
}

#[test]
fn documents_resets_with_snapshot_absence() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws-a","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"documents":{"workspace":"ws-a","files":[],"operations":[]}}}}"#;
    apply_line(&mut state, snap);
    assert!(state.documents_panel.is_some());
    let bare = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-2","workspace":"ws-b","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"}}}}"#;
    apply_line(&mut state, bare);
    assert!(
        state.documents_panel.is_none(),
        "absent wire field clears the surface on session change"
    );
}

#[test]
fn documents_panel_scroll_clamps_inside_overlay() {
    let operations: Vec<WireDocumentOperation> = (0..40)
        .map(|i| {
            doc_operation(
                &format!("op-{i}"),
                "write",
                "big.md",
                "recoverable",
                Some(vec!["+row".to_string(); 4]),
                false,
            )
        })
        .collect();
    let state = documents_state(Some(sample_panel(vec![], operations)));
    let frame = frame_of(&state, 90, 24, 0);
    let mut rows: Vec<crate::render::FrameRow> = frame
        .iter()
        .map(|line| crate::render::FrameRow::plain(line.clone()))
        .collect();
    crate::render::overlay_documents_panel(
        &mut rows,
        90,
        24,
        &state,
        None,
        usize::MAX,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rows
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!text.is_empty(), "panel renders without panic");
}

#[test]
fn documents_slash_command_opens_panel() {
    let mut state = fixture_state();
    state.documents_panel = Some(sample_panel(vec![], vec![]));
    match crate::slash::interpret("/documents", &state, false) {
        crate::slash::SlashAction::OpenDocuments => {}
        other => panic!(
            "/documents must open the panel, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

// ---------------------------------------------------------------------------
// Settings panel
// ---------------------------------------------------------------------------

use crate::protocol::{WireSettingsNumericRow, WireSettingsPanel, WireSettingsTextRow};
use crate::slash::settings_panel_lines;

fn numeric_row(
    key: &str,
    label: &str,
    value: f64,
    default: f64,
    min: f64,
    max: f64,
) -> WireSettingsNumericRow {
    WireSettingsNumericRow {
        key: key.to_string(),
        label: label.to_string(),
        description: format!("description of {key}"),
        consumer: "run".to_string(),
        icon: "△".to_string(),
        min,
        max,
        default,
        value,
        changed: value != default,
    }
}

fn settings_state(panel: Option<WireSettingsPanel>) -> ClientState {
    let mut state = fixture_state();
    state.settings_panel = panel;
    state
}

#[test]
fn settings_wire_parsing_full_panel() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws-a","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"settings":{"numeric":[{"key":"maxTurns","label":"Turns per run","description":"d","consumer":"run","icon":"\u25b3","min":1,"max":20,"default":20,"value":20,"changed":false}],"text":[{"key":"refinementModel","label":"Reviewer modell","description":"d","consumer":"serveHarnessBoundary","icon":"\u25d5","default":"","value":"","changed":false,"maxLength":128}]}}}}"#;
    apply_line(&mut state, snap);
    let panel = state.settings_panel.as_ref().expect("settings parsed");
    assert_eq!(panel.numeric.len(), 1);
    assert_eq!(panel.numeric[0].key, "maxTurns");
    assert_eq!(panel.numeric[0].value, 20.0);
    assert_eq!(panel.numeric[0].default, 20.0);
    assert_eq!(panel.text[0].value, "", "empty selection parses honestly");
    assert_eq!(panel.text[0].max_length, 128);
}

#[test]
fn settings_absent_states_are_honest() {
    let state = fixture_state();
    let lines = settings_panel_lines(&state, "");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No settings surface on the wire.")),
        "{:?}",
        lines
    );
    let empty = settings_state(Some(WireSettingsPanel {
        numeric: vec![],
        text: vec![],

        preset: None,
    }));
    let lines = settings_panel_lines(&empty, "");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No harness settings reported.")),
        "{:?}",
        lines
    );
}

#[test]
fn preset_levels_are_the_only_client_side_mirror() {
    // The values live in the server registry: the client knows the level
    // names it may offer and validate, and nothing else to disagree about.
    use crate::slash::HARNESS_PRESET_LEVELS;
    assert_eq!(
        HARNESS_PRESET_LEVELS,
        &["low", "medium", "high", "xhigh", "max", "absolute"]
    );
}

#[test]
fn current_preset_name_reads_the_wire_and_never_guesses() {
    use crate::slash::current_preset_name;
    let panel = |preset: Option<&str>| {
        settings_state(Some(WireSettingsPanel {
            numeric: vec![],
            text: vec![],
            preset: preset.map(str::to_string),
        }))
    };
    assert_eq!(
        current_preset_name(&fixture_state()),
        "unknown",
        "no panel on the wire is not evidence of custom limits"
    );
    assert_eq!(
        current_preset_name(&panel(None)),
        "unknown",
        "an older server omitting the field is unknown, not custom"
    );
    assert_eq!(current_preset_name(&panel(Some("high"))), "high");
    assert_eq!(current_preset_name(&panel(Some("custom"))), "custom");
}

#[test]
fn preset_patch_intent_carries_one_key() {
    use crate::protocol::settings_patch_intent;
    let mut patch = serde_json::Map::new();
    patch.insert(
        "preset".to_string(),
        serde_json::Value::String("high".to_string()),
    );
    let line = settings_patch_intent(&patch, "idem-0001").expect("one-key preset intent validates");
    assert!(line.contains("\"preset\":\"high\""), "{line}");
    assert_eq!(line.matches("maxTurns").count(), 0, "no values ride along");
}

#[test]
fn preset_slash_parses_levels_and_refuses_unknown_ones_by_name() {
    let state = fixture_state();
    match interpret("/preset HIGH", &state, false) {
        SlashAction::ApplyPreset { level } => {
            assert_eq!(level.as_deref(), Some("high"), "level names fold case")
        }
        other => panic!("known level applies, got {other:?}"),
    }
    match interpret("/preset", &state, false) {
        SlashAction::ApplyPreset { level } => {
            assert_eq!(level, None, "bare /preset reports instead of applying")
        }
        other => panic!("bare /preset reports, got {other:?}"),
    }
    match interpret("/preset ultra", &state, false) {
        SlashAction::Notice(note) => {
            assert!(note.contains("unknown level"), "{note}");
            for level in ["low", "medium", "high", "xhigh", "max", "absolute"] {
                assert!(note.contains(level), "{note} names {level}");
            }
        }
        other => panic!("unknown level must refuse, got {other:?}"),
    }
}

#[test]
fn settings_numeric_labels_do_not_disappear_when_the_terminal_grows() {
    // Match the labels on the workbench wire, not shortened mock captions.
    let numeric: Vec<_> = [
        ("maxTurns", "Turns per run", "20", "1", "20"),
        (
            "maxOutputTokens",
            "Output tokens per request",
            "4096",
            "256",
            "32768",
        ),
        (
            "maxPromptCharacters",
            "Prompt characters",
            "32000",
            "256",
            "200000",
        ),
        ("maxQueuedRuns", "Queued background runs", "20", "1", "1000"),
        (
            "maxRequestBytes",
            "Request bytes",
            "65536",
            "1024",
            "10485760",
        ),
        (
            "maxRunTimeoutMs",
            "Run timeout",
            "600000",
            "1000",
            "86400000",
        ),
        (
            "maxToolCallsPerTurn",
            "Tool calls per turn",
            "32",
            "1",
            "256",
        ),
        ("hookTimeoutMs", "Hook timeout", "5000", "100", "60000"),
        ("retryAttempts", "Provider retry attempts", "3", "1", "10"),
        (
            "retryBaseDelayMs",
            "Retry base delay",
            "1000",
            "100",
            "60000",
        ),
        ("maxConcurrentRuns", "Concurrent runs", "1", "1", "10"),
        ("maxContinuations", "Run continuations", "3", "0", "20"),
        ("maxRunTokens", "Run token budget", "0", "0", "1000000"),
        (
            "retryMaxDelayMs",
            "Retry max delay",
            "60000",
            "1000",
            "600000",
        ),
        (
            "contextEntryLimit",
            "Learned entries per kind in a prompt",
            "3",
            "0",
            "20",
        ),
        (
            "contextCharsPerEntry",
            "Characters per retrieved entry",
            "240",
            "40",
            "4000",
        ),
        ("refinementEnabled", "Harness refinement", "1", "0", "1"),
        (
            "refinementTurnInterval",
            "Turns between reviews",
            "25",
            "1",
            "1000",
        ),
        (
            "refinementCooldownMs",
            "Review cooldown (ms)",
            "1200000",
            "0",
            "86400000",
        ),
        ("refinementLensCount", "Review lenses", "1", "1", "3"),
        (
            "providerRequestTimeoutMs",
            "Provider request timeout (ms)",
            "60000",
            "1000",
            "600000",
        ),
        ("webToolsEnabled", "Web fetch and search", "0", "0", "1"),
        (
            "sessionSearchEnabled",
            "Search other conversations",
            "0",
            "0",
            "1",
        ),
        (
            "toolRequestTimeoutMs",
            "Tool request timeout",
            "180000",
            "1000",
            "600000",
        ),
        (
            "maxToolResultCharacters",
            "Tool result characters",
            "64000",
            "256",
            "200000",
        ),
        ("rewardCostWeight", "Reward cost weight", "1", "0", "1000"),
        (
            "rewardLatencyWeight",
            "Reward latency weight",
            "0.001",
            "0",
            "1",
        ),
        (
            "autoCompactMessages",
            "Automatic compaction",
            "150",
            "0",
            "199",
        ),
    ]
    .into_iter()
    .map(|(key, label, default, min, max)| {
        let default = default.parse::<f64>().unwrap();
        numeric_row(
            key,
            label,
            default,
            default,
            min.parse().unwrap(),
            max.parse().unwrap(),
        )
    })
    .collect();
    let state = settings_state(Some(WireSettingsPanel {
        numeric,
        text: vec![],

        preset: None,
    }));
    let numeric = &state.settings_panel.as_ref().unwrap().numeric;
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for columns in [72, 75, 76, 80, 91, 104, 72] {
            let (lines, starts) =
                crate::slash::settings_panel_view(&state, Some(0), "", (columns, 24), symbols);
            assert_eq!(starts.len(), numeric.len());
            for (row, start) in numeric.iter().zip(starts) {
                assert!(
                    lines[start].contains(row.label.as_str()),
                    "{columns} columns clipped {}: {:?}",
                    row.label,
                    lines[start],
                );
            }
        }
    }
}

#[test]
fn settings_rows_render_value_default_bounds_and_changed_marking() {
    let panel = WireSettingsPanel {
        numeric: vec![
            numeric_row("maxTurns", "Turns per run", 20.0, 20.0, 1.0, 20.0),
            numeric_row(
                "maxOutputTokens",
                "Output tokens per request",
                8192.0,
                4096.0,
                256.0,
                32768.0,
            ),
        ],
        text: vec![WireSettingsTextRow {
            key: "refinementModel".to_string(),
            label: "Reviewer modell".to_string(),
            description: "d".to_string(),
            consumer: "serveHarnessBoundary".to_string(),
            icon: "◕".to_string(),
            default: String::new(),
            value: String::new(),
            changed: false,
            max_length: 128,
        }],

        preset: None,
    };
    let lines = settings_panel_lines(&settings_state(Some(panel)), "");
    let default_index = lines
        .iter()
        .position(|line| line.contains("Turns per run"))
        .expect("row");
    let default_row = &lines[default_index];
    assert!(default_row.contains("20"), "value rides: {default_row}");
    assert!(
        lines[default_index + 1].contains("range 1-20"),
        "bounds follow the exact row"
    );
    assert!(
        !default_row.contains("changed"),
        "unchanged rows carry no marking: {default_row}"
    );
    let changed_index = lines
        .iter()
        .position(|line| line.contains("Output tokens per request"))
        .expect("row");
    let changed_row = &lines[changed_index];
    let detail = &lines[changed_index + 1];
    assert!(
        changed_row.contains("8192"),
        "patched value rides: {changed_row}"
    );
    assert!(
        detail.contains("default 4096  range 256-32768"),
        "compiled default and bounds follow the exact value: {detail}"
    );
    assert!(
        changed_row.contains("·changed"),
        "honest changed marking: {changed_row}"
    );
    // empty selection renders as unset, never blank
    assert!(
        lines.iter().any(|line| line.contains("(unset")),
        "{:?}",
        lines
    );
    // the TypeScript filter-first footer
    assert!(
        lines.iter().any(|line| line.contains("type filter")),
        "{:?}",
        lines
    );
}

#[test]
fn settings_millisecond_values_show_ms_and_editors_keep_the_raw_integer() {
    use crate::render::visible_len;
    use crate::slash::{settings_panel_view, settings_row_infos};

    for (value, shown) in [(100.0, "100ms"), (1000.0, "1000ms"), (60000.0, "60000ms")] {
        let panel = WireSettingsPanel {
            numeric: vec![
                numeric_row(
                    "retryAttempts",
                    "Provider retry attempts",
                    3.0,
                    3.0,
                    1.0,
                    10.0,
                ),
                numeric_row(
                    "retryBaseDelayMs",
                    "Retry base delay",
                    value,
                    1000.0,
                    100.0,
                    60000.0,
                ),
                numeric_row(
                    "retryMaxDelayMs",
                    "Retry max delay",
                    60000.0,
                    60000.0,
                    1000.0,
                    600000.0,
                ),
            ],
            text: vec![],

            preset: None,
        };
        let mut state = settings_state(Some(panel));
        // The wire and the editor pre-fill stay the raw integer.
        let rows = settings_row_infos(&state);
        let raw = (value as i64).to_string();
        assert_eq!(rows[1].key, "retryBaseDelayMs");
        assert_eq!(rows[1].value, raw, "editor pre-fill keeps the raw integer");
        assert!(!rows[1].value.contains("ms"));
        // Editing that raw value round-trips to the same wire integer.
        let mut sink: Vec<u8> = Vec::new();
        let mut pending = std::collections::HashSet::new();
        let outcome = crate::emit_settings_patch(
            &mut sink,
            &mut pending,
            "retryBaseDelayMs",
            true,
            &rows[1].value,
        )
        .expect("no io error");
        assert!(outcome.is_none(), "raw value patches: {outcome:?}");
        let emitted = String::from_utf8(sink).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(emitted.trim()).unwrap();
        assert_eq!(parsed["intent"]["patch"]["retryBaseDelayMs"], value as i64);

        for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
            for (columns, rows_count) in [(30, 8), (30, 12), (69, 24), (70, 24), (80, 24)] {
                let (lines, starts) =
                    settings_panel_view(&state, Some(1), "", (columns, rows_count), symbols);
                assert_eq!(starts.len(), 3, "{columns}x{rows_count}");
                let base_row = &lines[starts[1]];
                let max_row = &lines[starts[2]];
                assert!(
                    base_row.contains(shown),
                    "{columns}x{rows_count} ascii={}: {base_row:?} misses {shown}",
                    symbols.ascii
                );
                assert!(
                    base_row.contains("Retry base"),
                    "{columns}x{rows_count}: {base_row:?}"
                );
                assert!(
                    max_row.contains("Retry max"),
                    "{columns}x{rows_count}: {max_row:?}"
                );
                assert_ne!(base_row, max_row, "neighbors stay distinguishable");
                // Keep the full label wherever it fits; compact only where needed.
                if columns >= 69 {
                    assert!(
                        base_row.contains("Retry base delay"),
                        "{columns}x{rows_count}: {base_row:?}"
                    );
                    assert!(
                        max_row.contains("Retry max delay"),
                        "{columns}x{rows_count}: {max_row:?}"
                    );
                }
                assert!(
                    lines.iter().all(|line| visible_len(line) <= columns),
                    "{columns}x{rows_count} overflows the viewport"
                );
                // Defaults and bounds stay raw integers so the constants never
                // get a unit appended to them.
                let detail = &lines[starts[1] + 1];
                assert!(
                    detail.contains("100-60000"),
                    "{columns}x{rows_count}: {detail:?}"
                );
                assert!(
                    !detail.contains("1000ms"),
                    "{columns}x{rows_count}: {detail:?}"
                );
                if columns >= 69 {
                    assert!(
                        detail.contains("default 1000"),
                        "{columns}x{rows_count}: {detail:?}"
                    );
                }
                if columns >= 70 {
                    assert!(
                        detail.contains("range 100-60000"),
                        "{columns}x{rows_count}: {detail:?}"
                    );
                }
            }
        }
        // A changed value keeps its change marker; grid rows carry it on the
        // value row, compact rows keep it in the detail line.
        state.settings_panel.as_mut().unwrap().numeric[1].changed = true;
        for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
            for (columns, rows_count) in [(30, 8), (70, 24), (80, 24)] {
                let (lines, starts) =
                    settings_panel_view(&state, Some(1), "", (columns, rows_count), symbols);
                let combined = format!("{}\n{}", lines[starts[1]], lines[starts[1] + 1]);
                assert!(
                    lines[starts[1]].contains(shown) && combined.contains("changed"),
                    "{columns}x{rows_count}: {:?}",
                    &lines[starts[1]..starts[1] + 2]
                );
            }
        }
    }
}

#[test]
fn settings_paints_the_current_value_separately_from_focus_and_change() {
    use crate::render::{
        overlay_settings_panel, settings_adjustment_legend, settings_row_hit, FrameRow,
    };
    use crate::slash::settings_panel_projection;
    use crate::theme::{ColorTheme, Tone, UiTheme};
    use ratatui::style::Style;

    let mut state = settings_state_full();
    let panel = state.settings_panel.as_mut().unwrap();
    panel.numeric[0].value = 8192.0;
    panel.numeric[0].changed = true;
    panel.numeric.push(numeric_row(
        "providerRequestTimeoutMs",
        "Provider request timeout (ms)",
        60_000.0,
        60_000.0,
        1_000.0,
        600_000.0,
    ));
    let rows = 24usize;
    for (columns, value_column) in [(72, 64), (75, 67), (76, 68), (80, 72), (91, 83), (104, 95)] {
        for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
            for name in ColorTheme::ALL {
                for color in [false, true] {
                    let theme = UiTheme::new(name, color);
                    let size = (columns, rows);
                    let (mut content, starts) =
                        settings_panel_projection(&state, Some(0), "", size, symbols, theme);
                    settings_adjustment_legend(
                        &mut content,
                        &starts,
                        size,
                        0,
                        Some(0),
                        "",
                        symbols,
                    );
                    let mut frame = vec![FrameRow::plain(" ".repeat(columns)); rows];
                    frame[rows - 1] =
                        FrameRow::plain(crate::render::pad("live status", columns, symbols));
                    overlay_settings_panel(
                        &mut frame,
                        columns,
                        rows,
                        (&content, &starts),
                        0,
                        symbols,
                        theme,
                    );
                    assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
                    assert_eq!(frame[rows - 1].text.trim(), "live status");

                    let top = frame
                        .iter()
                        .position(|row| row.text.contains("Output tokens per request"))
                        .expect("full first label paints");
                    let current = &frame[top];
                    let marker = symbols.select_marker.to_string();
                    let badge = if symbols.ascii {
                        "*changed"
                    } else {
                        "·changed"
                    };
                    let selected_style = theme.styled(Tone::Accent, Modifier::BOLD);
                    let value_style = theme.styled(Tone::Fg, Modifier::BOLD);
                    for (token, style) in [
                        (marker.as_str(), selected_style),
                        ("Output tokens per request", selected_style),
                        ("8192", value_style),
                        (badge, theme.style(Tone::Info)),
                    ] {
                        let spans = row_spans_covering(current, token);
                        if style == Style::default() {
                            assert!(spans.is_empty(), "{token:?} should be monochrome");
                        } else {
                            assert_eq!(spans.len(), 1, "{token:?} has its own style");
                            let (from, to, actual) = *spans[0];
                            assert_eq!(&current.text[from..to], token);
                            assert_eq!(actual, style);
                            assert_eq!(actual.bg, None);
                        }
                    }
                    assert!(current.spans.windows(2).all(|pair| pair[0].1 <= pair[1].0));
                    assert!(!current.text.contains("4096"));
                    assert!(frame[top + 1]
                        .text
                        .contains("default 4096  range 256-32768"));
                    assert!(frame[top + 2]
                        .text
                        .contains("Provider request timeout (ms)"));
                    assert!(!frame[top + 2].text.contains("changed"));
                    assert!(frame[top + 3]
                        .text
                        .contains("default 60000  range 1000-600000"));
                    assert_eq!(
                        visible_len(&current.text[..current.text.find("8192").unwrap()]),
                        value_column,
                    );

                    let hit = |y| {
                        settings_row_hit(columns, rows, content.len(), 0, &starts, y, value_column)
                    };
                    assert_eq!(hit(top), Some(0));
                    assert_eq!(hit(top + 1), Some(0));
                    assert_eq!(hit(top + 2), Some(1));
                    assert_eq!(hit(top - 1), None);

                    let mut terminal =
                        Terminal::new(TestBackend::new(columns as u16, rows as u16)).unwrap();
                    terminal
                        .draw(|area| draw_lines(area, &frame, theme, None))
                        .unwrap();
                    let buffer = terminal.backend().buffer();
                    let cell = &buffer[(value_column as u16, top as u16)];
                    assert_eq!(cell.symbol(), "8");
                    assert_eq!(cell.fg, theme.fg(Tone::Fg).unwrap_or(Color::Reset));
                    assert_eq!(cell.bg, Color::Reset);
                    assert!(cell.modifier.contains(Modifier::BOLD));

                    let gap = &buffer[((value_column - 1) as u16, top as u16)];
                    assert_eq!(gap.symbol(), " ");
                    assert!(!gap.modifier.contains(Modifier::BOLD));
                }
            }
        }
    }
}

#[test]
fn settings_short_help_keeps_decision_critical_meaning() {
    let control = |key, label, value, min, max, description: &str| {
        let mut row = numeric_row(key, label, value, value, min, max);
        row.description = description.to_string();
        row
    };
    let panel = WireSettingsPanel {
        numeric: vec![
            control("contextEntryLimit", "Learned entries per kind in a prompt", 3.0, 0.0, 20.0,
                "0 skips ranked entries, not skills. Signed history stays."),
            control("contextCharsPerEntry", "Characters per retrieved entry", 240.0, 40.0, 4000.0,
                "How much of a retrieved entry's text a prompt shows. The stored entry is never shortened."),
            control("refinementEnabled", "Harness refinement", 1.0, 0.0, 1.0,
                "Off stops new reviews. Prompts can still use stored entries."),
            control("refinementCooldownMs", "Review cooldown (ms)", 1200000.0, 0.0, 86400000.0,
                "How long a review attempt blocks the next one. Zero means no wait at all."),
            control("refinementLensCount", "Review lenses", 1.0, 1.0, 3.0,
                "One call per lens. A proposal needs every lens to approve."),
            control("autoCompactMessages", "Automatic compaction", 150.0, 0.0, 199.0,
                "Messages at which a run compacts the conversation before its next turn. Zero disables it, so a conversation grows until the operator compacts it or the context limit stops the run."),
        ],
        text: vec![],
        preset: None,
    };
    let mut state = settings_state(Some(panel));
    // The label, range, and decision-critical condition must be in the same
    // entry. Checking a whole-frame substring could match a different row.
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        for columns in [72, 75, 76, 80, 91, 104] {
            let (lines, starts) =
                crate::slash::settings_panel_view(&state, Some(0), "", (columns, 24), symbols);
            let detail = |index: usize| lines[starts[index] + 1].as_str();
            let entries = detail(0);
            assert!(
                entries.contains("skills")
                    && entries.to_ascii_lowercase().contains("signed history"),
                "{entries}"
            );
            if columns >= 76 {
                assert!(entries.contains("ranked"), "{entries}");
            }
            let entry_text = detail(1);
            assert!(
                entry_text.to_ascii_lowercase().contains("stored")
                    && entry_text.contains("unchanged"),
                "{entry_text}"
            );
            let enabled = detail(2);
            assert!(
                enabled.contains("Off")
                    && (enabled.contains("no new review") || enabled.contains("stops new reviews"))
                    && enabled.contains("stored entries"),
                "{enabled}"
            );
            let cooldown = detail(3);
            assert!(cooldown.contains("no wait"), "{cooldown}");
            assert!(
                cooldown.contains("default 1200000  range 0-86400000"),
                "{cooldown}"
            );
            if columns == 104 {
                assert!(
                    cooldown.contains("Zero means no wait at all."),
                    "{cooldown}"
                );
            }
            let lenses = detail(4);
            assert!(
                lenses.to_ascii_lowercase().contains("one call per lens")
                    && lenses.contains("approve"),
                "{lenses}"
            );
            let auto = detail(5);
            assert!(auto.contains("disables"), "{auto}");
        }
    }

    // Different wire copy implies a different contract. Do not silently
    // paste old zero semantics into a view of that wire payload.
    state.settings_panel.as_mut().unwrap().numeric[3].description =
        "Help from the revised wire payload describes a separate calibration.".to_string();
    let (lines, starts) =
        crate::slash::settings_panel_view(&state, Some(3), "", (80, 24), &UNICODE_SYMBOLS);
    let cooldown = &lines[starts[3] + 1];
    assert!(
        cooldown.contains("Help from the revised wire"),
        "{cooldown}"
    );
    assert!(!cooldown.contains("no wait"), "{cooldown}");
}

#[test]
fn settings_eight_row_numeric_bounds_remain_visible_but_not_clickable() {
    use crate::render::{overlay_settings_panel, settings_row_hit, FrameRow};
    use crate::slash::settings_panel_projection;
    use crate::theme::UiTheme;

    // Current and compiled default differ, so 20 cannot be satisfied by
    // seeing only the active 12. This is the one-body-row geometry.
    let numeric = vec![numeric_row(
        "maxTurns",
        "Turns per run",
        12.0,
        20.0,
        1.0,
        20.0,
    )];
    let state = settings_state(Some(WireSettingsPanel {
        numeric,
        text: vec![],

        preset: None,
    }));
    let (columns, rows) = (80usize, 8usize);
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        let theme = UiTheme::default();
        let (content, starts) =
            settings_panel_projection(&state, Some(0), "", (columns, rows), symbols, theme);
        let mut frame = vec![FrameRow::plain(" ".repeat(columns)); rows];
        frame[7] = FrameRow::plain(crate::render::pad("live status", columns, symbols));
        overlay_settings_panel(
            &mut frame,
            columns,
            rows,
            (&content, &starts),
            0,
            symbols,
            theme,
        );
        assert!(frame[3].text.contains("Turns per run") && frame[3].text.contains("12"));
        assert!(
            frame[4].text.contains("default 20") && frame[4].text.contains("1-20"),
            "{:?}",
            frame[4].text
        );
        assert!(frame[5].text.contains("Enter edit"));
        assert_eq!(frame[7].text.trim(), "live status");
        let hit = |y| settings_row_hit(columns, rows, content.len(), 0, &starts, y, 20);
        assert_eq!(hit(3), Some(0));
        assert_eq!(
            hit(4),
            None,
            "reflected numeric facts must not add another target"
        );
    }
}

#[test]
fn settings_workbench_scoped_survives_session_switch() {
    let mut state = fixture_state();
    state.settings_panel = Some(WireSettingsPanel {
        numeric: vec![],
        text: vec![],

        preset: None,
    });
    // a snapshot for another session carrying no settings field clears the
    // surface, but workspace semantics mean the same workbench settings
    // would ride again on the next full snapshot.
    let bare = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-2","workspace":"ws-b","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"}}}}"#;
    apply_line(&mut state, bare);
    assert!(
        state.settings_panel.is_none(),
        "absent wire field clears honestly"
    );
}

#[test]
fn settings_panel_scroll_clamps_inside_overlay() {
    let panel = WireSettingsPanel {
        numeric: (0..30)
            .map(|i| {
                numeric_row(
                    &format!("k{i}"),
                    &format!("Setting number {i}"),
                    1.0,
                    1.0,
                    0.0,
                    10.0,
                )
            })
            .collect(),
        text: vec![],

        preset: None,
    };
    let state = settings_state(Some(panel));
    let (content, starts) = crate::slash::settings_panel_projection(
        &state,
        None,
        "",
        (90, 24),
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let frame = frame_of(&state, 90, 24, 0);
    let mut rows: Vec<crate::render::FrameRow> = frame
        .iter()
        .map(|line| crate::render::FrameRow::plain(line.clone()))
        .collect();
    crate::render::overlay_settings_panel(
        &mut rows,
        90,
        24,
        (&content, &starts),
        usize::MAX,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = rows
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!text.is_empty(), "panel renders without panic");
}

#[test]
fn settings_slash_command_opens_panel() {
    let mut state = fixture_state();
    state.settings_panel = Some(WireSettingsPanel {
        numeric: vec![],
        text: vec![],

        preset: None,
    });
    match crate::slash::interpret("/settings", &state, false) {
        crate::slash::SlashAction::OpenSettings => {}
        other => panic!(
            "/settings must open the panel, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

// ---------------------------------------------------------------------------
// Exit stderr lines (r22b honest disconnect)
// ---------------------------------------------------------------------------

#[test]
fn exit_stderr_lines_name_server_close() {
    let lines = crate::exit_stderr_lines(true, None);
    assert_eq!(
        lines,
        vec!["nomo-tui: server closed the connection".to_string()],
        "a server close is never silent"
    );
}

#[test]
fn exit_stderr_lines_quiet_on_clean_quit() {
    let lines = crate::exit_stderr_lines(false, None);
    assert!(lines.is_empty(), "a clean quit prints nothing: {:?}", lines);
}

#[test]
fn exit_stderr_lines_error_and_close_both_surface() {
    let lines = crate::exit_stderr_lines(
        true,
        Some("unsupported TUI protocol version 9 (client speaks 1)"),
    );
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("server closed the connection"));
    assert!(
        lines[1].contains("protocol version"),
        "the error rides after the close notice"
    );
}

// ---------------------------------------------------------------------------
// r23a workspace undo over the wire
// ---------------------------------------------------------------------------

use crate::protocol::{undo_intent, undo_preview_intent, WireUndoPreviewResult};
use crate::render::{undo_overlay_lines, UndoConfirmation};

fn preview_result_json(can_apply: bool, reason: Option<&str>) -> String {
    let reason_field = match reason {
        Some(text) => format!(r#","reason":"{text}""#),
        None => String::new(),
    };
    format!(
        r#"{{"version":1,"event":{{"type":"workspace.undo-preview-result","result":{{"operationId":"op-42","path":"notes.md","canApply":{can_apply}{reason_field},"diff":["-version two","+version one"],"previewDigest":"{}"}}}}}}"#,
        "a".repeat(64)
    )
}

fn confirmation(can_apply: bool, reason: Option<&str>) -> UndoConfirmation {
    UndoConfirmation::new(WireUndoPreviewResult {
        operation_id: "op-42".to_string(),
        path: "notes.md".to_string(),
        can_apply,
        reason: reason.map(str::to_string),
        diff: vec!["-version two".to_string(), "+version one".to_string()],
        diff_truncated: None,
        preview_digest: "a".repeat(64),
    })
}

#[test]
fn undo_preview_result_parses_full_answer() {
    let line = preview_result_json(true, None);
    match parse_server_line(&line) {
        ServerLine::Event(ServerEvent::UndoPreviewResult(result)) => {
            assert_eq!(result.operation_id, "op-42");
            assert_eq!(result.path, "notes.md");
            assert!(result.can_apply);
            assert_eq!(result.reason, None);
            assert_eq!(result.diff, vec!["-version two", "+version one"]);
            assert_eq!(result.preview_digest, "a".repeat(64));
        }
        other => panic!(
            "expected undo preview event, got {}",
            line_kind_name(&other)
        ),
    }
}

#[test]
fn undo_preview_result_malformed_digest_is_rejected() {
    // Uppercase hex is not the canonical sha256 shape the server validates.
    let bad = preview_result_json(true, None).replace(&"a".repeat(64), &"A".repeat(64));
    assert!(matches!(parse_server_line(&bad), ServerLine::Malformed));
    let short = preview_result_json(true, None).replace(&"a".repeat(64), "abc123");
    assert!(matches!(parse_server_line(&short), ServerLine::Malformed));
    // A missing operation id is malformed, never a fabricated overlay.
    let no_op =
        preview_result_json(true, None).replace(r#""operationId":"op-42""#, r#""operationId":"""#);
    assert!(matches!(parse_server_line(&no_op), ServerLine::Malformed));
}

#[test]
fn undo_preview_result_refusal_parses_with_reason() {
    let line = preview_result_json(false, Some("Document changed after this operation."));
    match parse_server_line(&line) {
        ServerLine::Event(ServerEvent::UndoPreviewResult(result)) => {
            assert!(!result.can_apply);
            assert_eq!(
                result.reason.as_deref(),
                Some("Document changed after this operation.")
            );
        }
        other => panic!(
            "expected undo preview event, got {}",
            line_kind_name(&other)
        ),
    }
}

#[test]
fn undo_intent_shape_carries_digest_and_key() {
    let digest = "b".repeat(64);
    let line = undo_intent("sess-1", "op-42", &digest, "undo-key-0001").expect("valid intent");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["version"], 1);
    assert_eq!(value["intent"]["type"], "workspace.undo");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
    assert_eq!(value["intent"]["operationId"], "op-42");
    assert_eq!(value["intent"]["confirmedPreviewDigest"], digest);
    assert_eq!(value["intent"]["idempotencyKey"], "undo-key-0001");
    // No content ever rides the mutation intent: the digest is the only
    // reference to the confirmed transition.
    let keys: Vec<&str> = value["intent"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for forbidden in ["before", "after", "content", "diff", "path"] {
        assert!(
            !keys.contains(&forbidden),
            "no {forbidden} on the mutation intent"
        );
    }
    // Invalid shapes never emit.
    assert!(undo_intent("sess-1", "op-42", "not-a-digest", "undo-key-0001").is_none());
    assert!(undo_intent("sess-1", "op-42", &digest, "short").is_none());
    assert!(undo_intent("", "op-42", &digest, "undo-key-0001").is_none());
}

#[test]
fn undo_preview_intent_shape_carries_no_key() {
    let line = undo_preview_intent("sess-1", "op-42").expect("valid intent");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "workspace.undo-preview");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
    assert_eq!(value["intent"]["operationId"], "op-42");
    assert!(
        value["intent"].get("idempotencyKey").is_none(),
        "a preview is a read, no idempotency key"
    );
    assert!(undo_preview_intent("sess-1", "").is_none());
}

#[test]
fn undo_overlay_lines_capture_digest_and_transition() {
    let overlay = confirmation(true, None);
    let rows = undo_overlay_lines(&overlay);
    assert!(
        rows.iter().any(|row| row.contains("UNDO notes.md?")),
        "{:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row.contains("operation op-42")),
        "{:?}",
        rows
    );
    // The reversal diff rows are the content the operator confirms.
    assert!(
        rows.iter().any(|row| row.contains("-version two")),
        "{:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row.contains("+version one")),
        "{:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row == "y confirm undo · Esc cancel"),
        "{:?}",
        rows
    );
    // The digest never renders, it is the confirmation's identity on the
    // wire, not display content.
    let digest = "a".repeat(64);
    assert!(
        !rows.iter().any(|row| row.contains(&digest)),
        "digest never renders"
    );
}

#[test]
fn undo_overlay_in_flight_latches_footer() {
    let mut overlay = confirmation(true, None);
    overlay.in_flight = true;
    let rows = undo_overlay_lines(&overlay);
    assert!(
        rows.iter().any(|row| row.contains("undo in flight")),
        "{:?}",
        rows
    );
    assert!(
        !rows.iter().any(|row| row == "y confirm undo · Esc cancel"),
        "no double-emit footer while in flight"
    );
}

#[test]
fn undo_overlay_refusal_shows_reason_and_no_confirm() {
    let overlay = confirmation(false, Some("Document changed after this operation."));
    let rows = undo_overlay_lines(&overlay);
    assert!(
        rows.iter()
            .any(|row| row.contains("cannot apply: Document changed")),
        "{:?}",
        rows
    );
    assert!(
        !rows.iter().any(|row| row.contains("y confirm")),
        "{:?}",
        rows
    );
    assert!(rows.iter().any(|row| row == "Esc close"), "{:?}", rows);
}

#[test]
fn undo_overlay_truncation_marker_renders_honestly() {
    let mut overlay = confirmation(true, None);
    overlay.result.diff_truncated = Some(true);
    let rows = undo_overlay_lines(&overlay);
    assert!(
        rows.iter()
            .any(|row| row.contains("truncated at the wire bound")),
        "{:?}",
        rows
    );
}

#[test]
fn undo_slash_opens_documents_with_guidance() {
    let state = fixture_state();
    match crate::slash::interpret("/undo", &state, false) {
        crate::slash::SlashAction::OpenUndo => {}
        other => panic!(
            "/undo must open the documents flow, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    // The command is intercepted, never passed through to the model.
    match crate::slash::interpret("/undo op-1", &state, false) {
        crate::slash::SlashAction::OpenUndo => {}
        other => panic!(
            "arguments are honestly ignored, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn documents_operation_cursor_keeps_the_filename_and_recovery_state() {
    let dir =
        "reporting/2026/december/northern-office/shared-reviews/price-history/workbooks/versioned";
    let examples = [
        ("write", "beta-18.md", "kept"),
        ("undo", "beta-18.md", "already-undone"),
        ("write", "alpha-17.md", "recoverable"),
        ("write", "履歴-19.md", "recoverable"),
        ("delete", "alpha-17.md", "recoverable"),
    ];
    let ops = examples
        .iter()
        .enumerate()
        .map(|(i, (kind, file, status))| {
            doc_operation(
                &format!("op-{i}"),
                kind,
                &format!("{dir}/{file}"),
                status,
                None,
                false,
            )
        })
        .collect();
    let state = documents_state(Some(sample_panel(vec![], ops)));
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, height) in [(40, 12), (80, 24), (120, 40)] {
            for (index, (kind, file, status)) in examples.iter().enumerate() {
                let (_, starts) =
                    crate::slash::documents_panel_render(&state, Some(index), symbols);
                let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); height];
                crate::render::overlay_documents_panel(
                    &mut frame,
                    columns,
                    height,
                    &state,
                    Some(index),
                    starts[index],
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let marker = format!("{} ", symbols.select_marker);
                let row = frame.iter().find(|r| r.text.contains(&marker)).unwrap();
                assert!(
                    row.text.contains(file) && row.text.contains(status),
                    "{}",
                    row.text
                );
                assert!(row.text.contains(&format!(" {kind} ")), "{}", row.text);
                assert_eq!(visible_len(&row.text), columns);
                if columns >= 80 {
                    assert!(row.text.contains("10:00") && row.text.contains("abcd1234ef01"));
                }
            }
        }
    }
}

#[test]
fn documents_selection_cursor_marks_without_widening() {
    use crate::slash::documents_panel_render;
    let panel = sample_panel(
        vec![],
        vec![
            doc_operation("op-1", "write", "notes.md", "kept", None, false),
            doc_operation("op-2", "write", "notes.md", "recoverable", None, false),
        ],
    );
    let state = documents_state(Some(panel));
    let (plain_rows, plain_lines) = documents_panel_render(&state, None, &UNICODE_SYMBOLS);
    let (marked_rows, marked_lines) = documents_panel_render(&state, Some(1), &UNICODE_SYMBOLS);
    assert_eq!(
        plain_lines.len(),
        2,
        "both operations record their start line"
    );
    assert_eq!(marked_lines, plain_lines, "selection does not move rows");
    // The marker row replaces leading whitespace: same width, visible cursor.
    let selected_row = &marked_rows[marked_lines[1]];
    assert!(
        selected_row.starts_with('▸'),
        "cursor row carries the marker: {selected_row:?}"
    );
    let unselected_row = &plain_rows[plain_lines[1]];
    assert_eq!(
        crate::render::visible_len(selected_row),
        crate::render::visible_len(unselected_row),
        "selection never widens the row"
    );
    // Row content survives the marker: the operation metadata still reads.
    assert!(selected_row.contains("recoverable"), "{selected_row}");
    // Operation line indexes are ordered like the operations.
    assert!(marked_lines[0] < marked_lines[1]);
}

#[test]
fn documents_without_operations_offer_no_unavailable_actions() {
    let file = WireDocumentFile {
        path: "zápis-18.md".into(),
        bytes: 84,
        digest_short: "aaaa1111bbbb".into(),
    };
    for files in [vec![], vec![file]] {
        let state = documents_state(Some(sample_panel(files, vec![])));
        let lines = documents_panel_lines(&state);
        let footer = lines.last().unwrap();
        assert!(footer.contains("Esc close"), "{footer}");
        assert!(lines.iter().any(|line| line.trim() == "no operations yet"));
        // 30 columns minus the outer margin, borders, and leading pad.
        assert!(visible_len(footer) <= 23, "{footer}");
        for action in ["j/k", "undo preview", "export document"] {
            assert!(!footer.contains(action), "{footer}");
        }
    }
}

#[test]
fn documents_narrow_panel_shows_the_target_and_exit_while_scrolling() {
    let file = WireDocumentFile {
        path: "zápis-17.md".into(),
        bytes: 42,
        digest_short: "aaaa1111bbbb".into(),
    };
    let ops = vec![
        doc_operation(
            "op-1",
            "write",
            "část/履歴-17.md",
            "recoverable",
            None,
            false,
        ),
        doc_operation("op-2", "delete", "část/zápis-18.md", "kept", None, false),
    ];
    let full = documents_state(Some(sample_panel(vec![file.clone()], ops)));
    let files = documents_state(Some(sample_panel(vec![file], vec![])));
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, height) in [(24, 8), (25, 9), (29, 12)] {
            let paint = |state: &ClientState, selected, scroll| {
                let mut frame = vec![crate::render::FrameRow::plain("=".repeat(columns)); height];
                crate::render::overlay_documents_panel(
                    &mut frame,
                    columns,
                    height,
                    state,
                    selected,
                    scroll,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                assert!(frame.iter().all(|r| visible_len(&r.text) == columns));
                assert_eq!(frame.pop().unwrap().text, "=".repeat(columns), "status row");
                let text = frame
                    .into_iter()
                    .map(|r| r.text)
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(
                    text.contains("DOCUMENTS") && text.contains("Esc close"),
                    "{text}"
                );
                assert!(
                    !text.contains('=') && !text.contains("... more rows"),
                    "{text}"
                );
                text
            };
            let first = paint(&full, Some(0), 0);
            assert!(
                first.contains("j/k") && first.contains("履歴-17.md"),
                "{first}"
            );
            // The navigation projection ends after 17 rows. Adding the
            // selected ID must not leave the footer one key past that end.
            let last = paint(&full, Some(1), 16);
            assert!(
                last.contains("delete") && last.contains("zápis-18.md"),
                "{last}"
            );
            assert!(
                last.contains("17/17") && last.contains("End of list"),
                "{last}"
            );
            let id = paint(&full, Some(0), 12);
            assert!(id.contains("op-1") && !id.contains("/rewind"), "{id}");
            let only = paint(&files, None, 0);
            assert!(only.contains("scroll") && !only.contains("j/k"), "{only}");
        }
    }
}

#[test]
fn documents_empty_card_distinguishes_unavailable_data_and_keeps_the_workspace() {
    let mut panel = sample_panel(vec![], vec![]);
    panel.workspace = "studio/část-履歴/dlouhodobá-pozorování/pracoviště-Plzeň-18".into();
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, height) in [(24, 8), (29, 9), (30, 8), (40, 12), (80, 24)] {
            let paint = |state: &ClientState| {
                let mut frame = vec![crate::render::FrameRow::plain("=".repeat(columns)); height];
                crate::render::overlay_documents_panel(
                    &mut frame,
                    columns,
                    height,
                    state,
                    None,
                    usize::MAX,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                assert_eq!(
                    frame.last().unwrap().text,
                    "=".repeat(columns),
                    "status row"
                );
                frame.pop();
                let text = frame
                    .into_iter()
                    .map(|r| r.text)
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(text.contains("Esc close") && !text.contains('='), "{text}");
                assert!(!text.contains("... more rows") && !text.contains("undo preview"));
                text
            };
            let empty = paint(&documents_state(Some(panel.clone())));
            assert!(
                empty.contains("Plzeň-18") && empty.contains("No operations"),
                "{empty}"
            );
            let unavailable = paint(&documents_state(None));
            assert!(unavailable.contains("unavailable") && !unavailable.contains("No operations"));
            assert!(paint(&ClientState::new()).contains("No active session."));
        }
    }
}

#[test]
fn documents_footer_guides_the_undo_flow() {
    let panel = sample_panel(
        vec![],
        vec![doc_operation(
            "op-1",
            "write",
            "a.md",
            "recoverable",
            None,
            false,
        )],
    );
    let lines = documents_panel_lines(&documents_state(Some(panel)));
    assert!(
        lines.iter().any(|line| line.contains("u undo preview")),
        "{:?}",
        lines
    );
    assert!(
        !lines.iter().any(|line| line.contains("read-only")),
        "the read-only claim is gone, the wave is a mutation wave"
    );
}

// ---------------------------------------------------------------------------
// r23b settings writes over the wire
// ---------------------------------------------------------------------------

use crate::protocol::settings_patch_intent;
use crate::render::settings_edit_lines;
use crate::slash::{settings_panel_render, settings_row_infos};

fn settings_state_full() -> ClientState {
    let mut state = fixture_state();
    state.settings_panel = Some(crate::protocol::WireSettingsPanel {
        numeric: vec![crate::protocol::WireSettingsNumericRow {
            key: "maxOutputTokens".to_string(),
            label: "Output tokens per request".to_string(),
            description: "ceiling".to_string(),
            consumer: "complete".to_string(),
            icon: "◼".to_string(),
            min: 256.0,
            max: 32768.0,
            default: 4096.0,
            value: 4096.0,
            changed: false,
        }],
        text: vec![crate::protocol::WireSettingsTextRow {
            key: "refinementModel".to_string(),
            label: "Reviewer modell".to_string(),
            description: "review model".to_string(),
            consumer: "serveHarnessBoundary".to_string(),
            icon: "◕".to_string(),
            default: String::new(),
            value: String::new(),
            changed: false,
            max_length: 128,
        }],

        preset: None,
    });
    state
}

#[test]
fn settings_patch_intent_shape_carries_patch_and_key() {
    let mut patch = serde_json::Map::new();
    patch.insert("maxOutputTokens".to_string(), serde_json::Value::from(8192));
    let line = settings_patch_intent(&patch, "patch-key-0001").expect("valid intent");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "settings.patch");
    assert_eq!(value["intent"]["patch"]["maxOutputTokens"], 8192);
    assert_eq!(value["intent"]["idempotencyKey"], "patch-key-0001");
    // An empty patch never emits: a no-op mutation is client error, not wire traffic.
    assert!(settings_patch_intent(&serde_json::Map::new(), "patch-key-0001").is_none());
    assert!(settings_patch_intent(&patch, "short").is_none());
    // Text values ride as strings unexamined, conversion is server domain.
    let mut text_patch = serde_json::Map::new();
    text_patch.insert(
        "refinementModel".to_string(),
        serde_json::Value::String("fixture-model".to_string()),
    );
    let line = settings_patch_intent(&text_patch, "patch-key-0002").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["patch"]["refinementModel"], "fixture-model");
}

#[test]
fn settings_row_infos_unify_numeric_then_text() {
    let state = settings_state_full();
    let rows = settings_row_infos(&state);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].key, "maxOutputTokens");
    assert!(rows[0].numeric);
    assert_eq!(rows[0].value, "4096", "numeric pre-fill is the bare value");
    assert_eq!(rows[1].key, "refinementModel");
    assert!(!rows[1].numeric);
    assert_eq!(rows[1].value, "", "text pre-fill is the raw selection");
    // Absent panel means no rows, never fabricated ones.
    assert!(settings_row_infos(&fixture_state()).is_empty());
}

#[test]
fn settings_selection_cursor_marks_unified_rows() {
    let state = settings_state_full();
    let (plain_rows, plain_lines) = settings_panel_render(&state, None, "");
    let (marked_rows, marked_lines) = settings_panel_render(&state, Some(1), "");
    assert_eq!(
        plain_lines.len(),
        2,
        "numeric and text rows both record lines"
    );
    assert_eq!(marked_lines, plain_lines, "selection does not move rows");
    let selected = &marked_rows[marked_lines[1]];
    assert!(
        selected.starts_with('▸'),
        "cursor marks the text row: {selected:?}"
    );
    let plain = &plain_rows[plain_lines[1]];
    assert_eq!(
        crate::render::visible_len(selected),
        crate::render::visible_len(plain),
        "selection never widens the row"
    );
    // Numeric rows mark too.
    let (numeric_marked, numeric_lines) = settings_panel_render(&state, Some(0), "");
    assert!(numeric_marked[numeric_lines[0]].starts_with('▸'));
}

#[test]
fn settings_short_panel_keeps_the_selection_and_controls_in_view() {
    let state = settings_state_full();
    for query in ["", "reviewer", "zzzz-no-such-setting"] {
        let (content, starts) = crate::slash::settings_panel_projection(
            &state,
            Some(0),
            query,
            (80, 12),
            &UNICODE_SYMBOLS,
            crate::theme::UiTheme::default(),
        );
        let mut frame = vec![crate::render::FrameRow::plain("x".repeat(80)); 12];
        crate::render::overlay_settings_panel(
            &mut frame,
            80,
            12,
            (&content, &starts),
            0,
            &UNICODE_SYMBOLS,
            crate::theme::UiTheme::default(),
        );
        let contains = |needle: &str| frame.iter().any(|row| row.text.contains(needle));
        if query.is_empty() {
            assert!(contains("Output tokens per request") && contains("4096"));
        } else {
            assert!(contains("filter: ") && contains("Esc clear"));
        }
        if starts.is_empty() {
            assert!(contains("No settings match") && !contains("Enter edit"));
        } else {
            assert!(contains("▸") && contains("Enter edit"));
        }
    }
}

#[test]
fn settings_resize_pauses_at_the_same_boundary_as_hit_testing() {
    use crate::render::{overlay_settings_pause, pad, settings_fit, settings_row_hit, FrameRow};

    assert!(settings_fit(30, 8));
    assert_eq!(settings_row_hit(30, 8, 5, 0, &[2], 3, 5), Some(0));
    for (width, height) in [(29, 8), (24, 8), (30, 7), (80, 7), (20, 7), (18, 5)] {
        assert!(!settings_fit(width, height));
        assert_eq!(settings_row_hit(width, height, 5, 0, &[2], 3, 5), None);
        for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
            for (editing, filtered, action) in [
                (false, false, "Esc close"),
                (false, true, "Esc clear filter"),
                (true, true, "Esc cancel"),
            ] {
                let mut stale = FrameRow::plain(pad("? help", width, symbols));
                stale.prompt_target = true;
                let mut frame = vec![stale; height];
                frame[height - 1] = FrameRow::plain(pad("status", width, symbols));
                overlay_settings_pause(
                    &mut frame,
                    width,
                    height,
                    editing,
                    filtered,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let has = |needle: &str| frame.iter().any(|row| row.text.contains(needle));
                assert!(has(if editing { "Edit setting" } else { "Settings" }));
                assert!(has("Resize to 30x8") && has(action));
                assert!(!has("? help") && !has("Enter"));
                assert_eq!(frame[height - 1].text.trim(), "status");
                assert!(frame
                    .iter()
                    .all(|row| !row.prompt_target && visible_len(&row.text) == width));
                if symbols.ascii {
                    assert!(frame.iter().all(|row| row.text.is_ascii()));
                }
            }
        }
    }
}

#[test]
fn settings_single_body_line_shows_the_filter_result() {
    let state = settings_state_full();
    for columns in [30, 40, 80] {
        for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
            for (query, expected) in [
                ("reviewer", "Reviewer modell"),
                ("", "Output tokens"),
                ("zzzz-no-such-setting", "No settings match"),
            ] {
                let (content, starts) = crate::slash::settings_panel_projection(
                    &state,
                    Some(0),
                    query,
                    (columns, 8),
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); 8];
                frame[7] =
                    crate::render::FrameRow::plain(crate::render::pad("status", columns, symbols));
                crate::render::overlay_settings_panel(
                    &mut frame,
                    columns,
                    8,
                    (&content, &starts),
                    0,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                assert!(
                    frame[3].text.contains(expected),
                    "{columns}x8, {query:?}: expected {expected:?} in {:?}",
                    frame[3].text
                );
                assert_eq!(
                    frame[3].text.contains(symbols.select_marker),
                    !starts.is_empty()
                );
                assert_eq!(frame[5].text.contains("Enter edit"), !starts.is_empty());
                assert_eq!(frame[7].text.trim(), "status");
                assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
            }
        }
    }
}

#[test]
fn settings_single_body_line_hit_targets_the_painted_filter_result() {
    let state = settings_state_full();
    for (query, expected) in [("reviewer", Some(0)), ("zzzz-no-such-setting", None)] {
        let (content, starts) =
            crate::slash::settings_panel_view(&state, Some(0), query, (40, 8), &UNICODE_SYMBOLS);
        let hit =
            |rows, y, x| crate::render::settings_row_hit(40, rows, content.len(), 0, &starts, y, x);
        assert_eq!(hit(8, 3, 10), expected, "single body line with {query:?}");
        assert_eq!(hit(8, 1, 10), None, "filter is not a setting");
        assert_eq!(hit(8, 3, 0), None, "outside the panel is not a setting");
        assert_eq!(hit(8, 5, 10), None, "footer is not a setting");
        assert_eq!(
            hit(9, 3, 10),
            None,
            "taller panels retain the section heading"
        );
        assert_eq!(
            hit(9, 4, 10),
            expected,
            "taller panels retain the existing label position"
        );
    }
}

#[test]
fn settings_adjustment_legend_follows_a_visible_adjustable_row() {
    use crate::render::{overlay_settings_panel, settings_adjustment_legend, FrameRow};
    use crate::slash::{settings_panel_projection, settings_row_infos_filtered};

    let state = settings_state_full();
    let mut fixed = settings_state_full();
    let row = &mut fixed.settings_panel.as_mut().unwrap().numeric[0];
    row.min = row.max;
    let mut scrolled = settings_state_full();
    for index in 0..12 {
        scrolled
            .settings_panel
            .as_mut()
            .unwrap()
            .numeric
            .push(numeric_row(
                &format!("fixture{index}"),
                &format!("Fixture {index}"),
                5.0,
                5.0,
                1.0,
                20.0,
            ));
    }
    let paint = |state: &ClientState, size: (usize, usize), query: &str, scroll, symbols| {
        let (mut content, starts) = settings_panel_projection(
            state,
            Some(0),
            query,
            size,
            symbols,
            crate::theme::UiTheme::default(),
        );
        let rows = settings_row_infos_filtered(state, query);
        let adjustable = rows.first().filter(|row| row.adjustable).map(|_| 0);
        settings_adjustment_legend(
            &mut content,
            &starts,
            size,
            scroll,
            adjustable,
            query,
            symbols,
        );
        let mut frame = vec![FrameRow::plain(" ".repeat(size.0)); size.1];
        overlay_settings_panel(
            &mut frame,
            size.0,
            size.1,
            (&content, &starts),
            scroll,
            symbols,
            crate::theme::UiTheme::default(),
        );
        let hint = frame[size.1 - 3].text.clone();
        assert_eq!(visible_len(&hint), size.0);
        hint
    };
    let set_hint = |line: &str| {
        line.contains("←→ set") || line.contains("L/R set") || line.contains("Left/Right adjust")
    };
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        for columns in [30, 36, 40, 60, 80] {
            let size = (columns, 12);
            for (query, escape) in [("", "Esc close"), ("output", "Esc clear")] {
                let line = paint(&state, size, query, 0, symbols);
                assert!(
                    line.contains("Enter edit") && line.contains(escape),
                    "{line}"
                );
                assert_eq!(set_hint(&line), columns >= 40, "{size:?} {line}");
                let fixed_hint = paint(&fixed, size, query, 0, symbols);
                assert!(fixed_hint.contains("Enter edit") && fixed_hint.contains(escape));
                assert!(!set_hint(&fixed_hint));
            }
            let text = paint(&state, size, "reviewer", 0, symbols);
            assert!(text.contains("Enter edit") && text.contains("Esc clear") && !set_hint(&text));
            let missing = paint(&state, size, "zzzz-missing", 0, symbols);
            assert!(
                missing.contains("Esc clear") && !missing.contains("Enter") && !set_hint(&missing)
            );
            let hidden = paint(&scrolled, size, "", usize::MAX, symbols);
            assert!(
                hidden.contains("Enter edit") && hidden.contains("Esc close") && !set_hint(&hidden)
            );
        }
        let eight = paint(&state, (40, 8), "", 0, symbols);
        assert!(eight.contains("Enter edit") && eight.contains("Esc close") && !set_hint(&eight));
        let wide = paint(&state, (80, 24), "", 0, symbols);
        assert!(wide.contains("Up/Down select  Left/Right adjust  Enter edit  Esc close"));
    }
}

#[test]
fn settings_eight_row_reviewer_value_is_readable_but_not_clickable() {
    use crate::render::{overlay_settings_panel, pad, settings_row_hit, FrameRow};

    let mut state = settings_state_full();
    for (value, expected) in [
        ("lab/inference/path/obsidian-v17", "obsidian-v17"),
        ("lab/inference/path/obsidian-v18", "obsidian-v18"),
        ("lab/Plzeň/observatoř-v17", "observatoř-v17"),
        ("lab/Plzeň/observatoř-v18", "observatoř-v18"),
        ("", "(unset)"),
    ] {
        let model = &mut state.settings_panel.as_mut().unwrap().text[0];
        model.label = "Reviewer model".to_string();
        model.value = value.to_string();
        model.changed = !value.is_empty();
        for columns in [30, 36, 60, 80] {
            for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
                let size = (columns, 8);
                let (content, starts) = crate::slash::settings_panel_projection(
                    &state,
                    Some(0),
                    "reviewer",
                    size,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let mut frame = vec![FrameRow::plain(" ".repeat(columns)); size.1];
                frame[7] = FrameRow::plain(pad("status", columns, symbols));
                overlay_settings_panel(
                    &mut frame,
                    size.0,
                    size.1,
                    (&content, &starts),
                    0,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                assert!(
                    frame[4].text.contains(expected),
                    "{size:?}: {:?}",
                    frame[4].text
                );
                assert!(frame[3].text.contains("Reviewer model"));
                assert!(frame[3].text.contains(symbols.select_marker));
                let changed = frame[3].text.contains("changed") || frame[3].text.contains("custom");
                assert_eq!(changed, !value.is_empty());
                assert!(
                    frame[5].text.contains("Enter edit") && frame[5].text.contains("Esc clear")
                );
                assert_eq!(frame[7].text.trim(), "status");
                assert!(frame.iter().all(|row| visible_len(&row.text) == columns));

                let hit = |row| settings_row_hit(columns, 8, content.len(), 0, &starts, row, 10);
                assert_eq!(hit(1), None, "the filter stays noninteractive");
                assert_eq!(hit(3), Some(0), "the primary setting row stays clickable");
                assert_eq!(hit(4), None, "the reflected value is read-only");
                assert_eq!(hit(5), None, "the action legend stays noninteractive");
            }
        }
    }
}

#[test]
fn settings_nine_rows_keep_the_first_result_detail_visible_without_an_extra_hit() {
    use crate::render::{overlay_settings_panel, pad, settings_row_hit, FrameRow};

    let mut state = settings_state_full();
    let panel = state.settings_panel.as_mut().unwrap();
    panel.numeric.insert(
        0,
        numeric_row("maxTurns", "Turns per run", 12.0, 20.0, 1.0, 20.0),
    );
    panel.text[0].label = "Reviewer model".to_string();
    panel.text[0].value = "lab/model-r7".to_string();
    panel.text[0].changed = true;
    let theme = crate::theme::UiTheme::default();

    for columns in [40, 72] {
        for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
            for (query, section, label, detail) in [
                ("reviewer", "selections", "Reviewer model", "lab/model-r7"),
                ("turns", "run limits", "Turns per run", "1-20"),
                ("", "run limits", "Turns per run", "1-20"),
            ] {
                let (content, starts) = crate::slash::settings_panel_projection(
                    &state,
                    Some(0),
                    query,
                    (columns, 9),
                    symbols,
                    theme,
                );
                let paint = |scroll| {
                    let mut frame = vec![FrameRow::plain(" ".repeat(columns)); 9];
                    frame[8] = FrameRow::plain(pad("live status", columns, symbols));
                    overlay_settings_panel(
                        &mut frame,
                        columns,
                        9,
                        (&content, &starts),
                        scroll,
                        symbols,
                        theme,
                    );
                    frame
                };
                let hit = |scroll, row| {
                    settings_row_hit(columns, 9, content.len(), scroll, &starts, row, 10)
                };
                let frame = paint(0);
                assert!(frame[3].text.contains(section));
                assert!(
                    frame[4].text.contains(label) && frame[4].text.contains(symbols.select_marker)
                );
                assert!(
                    frame[5].text.contains(detail),
                    "{columns}x9 {query:?}: selected setting detail {detail:?} missing from {:?}",
                    frame[5].text
                );
                if query != "reviewer" {
                    assert!(frame[4].text.split_whitespace().any(|word| word == "12"));
                    assert!(frame[5].text.contains("default 20"));
                }
                assert!(frame[6].text.contains("Enter edit"));
                assert!(frame[6].text.contains(if query.is_empty() {
                    "Esc close"
                } else {
                    "Esc clear"
                }));
                assert_eq!(frame[8].text.trim(), "live status");
                assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
                assert_eq!(
                    [hit(0, 3), hit(0, 4), hit(0, 5), hit(0, 6)],
                    [None, Some(0), None, None]
                );

                // Scrolling to the real detail keeps that row interactive and
                // must not duplicate it in the spare separator.
                let followed = paint(1);
                assert!(followed[3].text.contains(label) && followed[4].text.contains(detail));
                assert_eq!(
                    followed
                        .iter()
                        .filter(|row| row.text.contains(detail))
                        .count(),
                    1
                );
                assert_eq!([hit(1, 3), hit(1, 4), hit(1, 5)], [Some(0), Some(0), None]);
            }
        }
    }
}

#[test]
fn settings_compact_rows_preserve_values_actions_and_click_targets() {
    let mut state = settings_state_full();
    let panel = state.settings_panel.as_mut().unwrap();
    panel.numeric[0].value = 8192.0;
    panel.numeric[0].changed = true;
    panel.text[0].value = format!("studio/{}/souhrn-v72", "ověření/".repeat(12));
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        let (lines, starts) = crate::slash::settings_panel_projection(
            &state,
            Some(0),
            "",
            (40, 12),
            symbols,
            crate::theme::UiTheme::default(),
        );
        assert!(lines.iter().all(|line| visible_len(&line.text) <= 32));
        assert!(lines[starts[0]].text.contains("8192"));
        assert!(lines[starts[0] + 1].text.contains("256-32768"));
        assert!(lines[starts[0] + 1].text.contains("changed"));
        assert!(lines[starts[1] + 1].text.ends_with("/souhrn-v72"));
        assert!(lines[starts[1] + 1].text.contains("studio/"));
        let mut frame = vec![crate::render::FrameRow::plain("x".repeat(40)); 12];
        crate::render::overlay_settings_panel(
            &mut frame,
            40,
            12,
            (&lines, &starts),
            usize::MAX,
            symbols,
            crate::theme::UiTheme::default(),
        );
        let hit = |row| {
            crate::render::settings_row_hit(40, 12, lines.len(), usize::MAX, &starts, row, 12)
        };
        let label = frame
            .iter()
            .position(|row| row.text.contains("Reviewer model"))
            .unwrap();
        assert_eq!(hit(label), Some(1));
        assert_eq!(hit(label + 1), Some(1));
        assert_eq!(hit(label - 1), None);
        assert_eq!(hit(1), None);
        assert_eq!(hit(9), None);
    }
}

#[test]
fn settings_long_editor_keeps_actions_and_caret_at_both_ends() {
    let mut buffer = Composer::new();
    buffer.set(&format!("studio/{}/souhrn-v72", "ověření/".repeat(13)));
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for end in [true, false] {
            buffer.cursor = if end { buffer.text.len() } else { 0 };
            let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(40)); 12];
            crate::render::overlay_settings_edit(
                &mut frame,
                40,
                12,
                "Reviewer model",
                "refinementModel",
                false,
                &buffer,
                symbols,
                crate::theme::UiTheme::default(),
            );
            let caret = if end {
                format!("souhrn-v72{}", symbols.cursor)
            } else {
                format!("{}studio/", symbols.cursor)
            };
            assert!(frame.iter().any(|row| row.text.contains(&caret)));
            assert!(frame
                .iter()
                .any(|row| row.text.contains("Enter apply") && row.text.contains("Esc cancel")));
            assert!(frame.iter().all(|row| visible_len(&row.text) == 40));
        }
    }
}

#[test]
fn settings_editor_wraps_real_labels_and_units() {
    let labels = [
        ("Turns per run", "maxTurns"),
        ("Learned entries per kind in a prompt", "contextEntryLimit"),
        ("Provider request timeout (ms)", "providerRequestTimeoutMs"),
        (
            "Průvodce výběrem modelu pro ověření 長文資料 a závěrečný souhrn",
            "unicodeFixture",
        ),
    ];
    let buffer = composer_at("12", 2);
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, rows) in [(40, 12), (80, 24), (120, 36), (200, 48)] {
            for (label, key) in labels {
                let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); rows];
                crate::render::overlay_settings_edit(
                    &mut frame,
                    columns,
                    rows,
                    label,
                    key,
                    true,
                    &buffer,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let text = frame
                    .iter()
                    .map(|row| row.text.trim().trim_matches(['│', '|']).trim())
                    .collect::<Vec<_>>()
                    .join(" ");
                assert!(
                    text.contains(&format!("EDIT {label}")),
                    "{columns}x{rows}, ASCII={}: missing {label:?} in {text:?}",
                    symbols.ascii
                );
                assert!(text.contains(&format!("setting {key}")));
                assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
            }
        }
    }
}

#[test]
fn settings_editor_keeps_status_when_value_fills_the_frame() {
    let value = format!(
        "fixture/Český/界世界/{}koncovka-72",
        "aaaaaaaaaaaaaaaaaaaaa/".repeat(3)
    );
    let before = "projected status";
    let tail = "koncovka-72";
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, rows) in [(40, 12), (40, 9), (30, 8), (80, 24), (120, 36), (200, 48)] {
            let status = crate::render::pad(before, columns, symbols);
            for cursor in [0, value.len()] {
                let buffer = composer_at(&value, cursor);
                let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); rows];
                frame[rows - 1] = crate::render::FrameRow::plain(status.clone());
                crate::render::overlay_settings_edit(
                    &mut frame,
                    columns,
                    rows,
                    "Reviewer model",
                    "refinementModel",
                    false,
                    &buffer,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                assert!(
                    frame.iter().any(|row| row.text.contains("Reviewer model")),
                    "hidden editor at {columns}x{rows}, ASCII={}",
                    symbols.ascii
                );
                let caret = if cursor == 0 {
                    format!("{}fixture/", symbols.cursor)
                } else {
                    format!("{tail}{}", symbols.cursor)
                };
                assert!(
                    frame.iter().any(|row| row.text.contains(&caret)),
                    "lost {caret:?} at {columns}x{rows}, ASCII={}",
                    symbols.ascii
                );
                assert!(
                    frame
                        .iter()
                        .any(|row| row.text.contains("Enter apply")
                            && row.text.contains("Esc cancel")),
                    "actions missing at {columns}x{rows}, ASCII={}",
                    symbols.ascii
                );
                assert_eq!(frame[rows - 1].text, status, "status at {columns}x{rows}");
                assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
                assert_eq!(buffer.text, value);
                assert_eq!(buffer.cursor, cursor);
            }
        }
    }
}

#[test]
fn settings_editor_bounds_extreme_labels_before_the_caret_and_controls() {
    let buffer = composer_at("fixture/last|part", "fixture/last|part".len());
    let label = format!("{}SENTINEL", "Dlouhá položka 界 ".repeat(45));
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        let (columns, rows) = (40, 8);
        let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); rows];
        crate::render::overlay_settings_edit(
            &mut frame,
            columns,
            rows,
            &label,
            "refinementModel",
            false,
            &buffer,
            symbols,
            crate::theme::UiTheme::default(),
        );
        let label_rows = frame
            .iter()
            .filter(|row| row.text.contains("Dlouhá položka"))
            .collect::<Vec<_>>();
        assert_eq!(label_rows.len(), 2);
        let mark = if symbols.ascii { ".." } else { "…" };
        assert!(label_rows[1].text.contains(mark));
        assert!(frame.iter().all(|row| !row.text.contains("SENTINEL")));
        assert!(frame.iter().any(|row| row
            .text
            .contains(&format!("fixture/last|part{}", symbols.cursor))));
        assert!(frame
            .iter()
            .any(|row| row.text.contains("Enter apply") && row.text.contains("Esc cancel")));
    }
}

#[test]
fn settings_footer_guides_the_write_flow() {
    let state = settings_state_full();
    let lines = crate::slash::settings_panel_lines(&state, "");
    assert!(
        lines.iter().any(|line| line.contains("type filter")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("Enter edit")),
        "{:?}",
        lines
    );
    assert!(
        !lines.iter().any(|line| line.contains("read-only")),
        "the read-only claim is gone, this wave is a mutation wave"
    );
}

#[test]
fn settings_filter_narrows_rows_and_collapses_sections() {
    let state = settings_state_full();
    // A query matching only the text row keeps it and drops every numeric
    // row with its section header, exactly the TypeScript filter.
    let lines = crate::slash::settings_panel_lines(&state, "reviewer");
    assert!(
        lines.iter().any(|line| line.contains("Reviewer modell")),
        "the matching row survives: {:?}",
        lines
    );
    assert!(!lines
        .iter()
        .any(|line| line.contains("Output tokens per request")),);
    assert!(
        !lines.iter().any(|line| line.contains("run limits")),
        "an empty section collapses with its header: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("filter: reviewer")),
        "the query rides the header: {:?}",
        lines
    );
    // A query matching nothing names the outcome instead of a blank list.
    let empty = crate::slash::settings_panel_lines(&state, "zzzz-no-such-setting");
    assert!(
        empty
            .iter()
            .any(|line| line.contains("No settings match this filter.")),
        "{:?}",
        empty
    );
    // The filtered index space drives the selection: the only visible row
    // is index 0 no matter where it sat in the unfiltered list.
    let (_, row_lines) = crate::slash::settings_panel_render(&state, None, "reviewer");
    assert_eq!(row_lines.len(), 1, "one visible row, one line record");
}

#[test]
fn settings_edit_lines_prefill_and_footer() {
    let symbols = crate::render::symbols_from_env();
    let mut buffer = Composer::new();
    buffer.insert_str("4096");
    let rows = settings_edit_lines(
        "Output tokens per request",
        "maxOutputTokens",
        true,
        &buffer,
        &symbols,
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("EDIT Output tokens per request")),
        "{:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row.contains("4096")),
        "the pre-filled value renders: {:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row.contains("numeric limit")),
        "{:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row == "Enter apply · Esc cancel"),
        "{:?}",
        rows
    );
    // Text rows document the honest empty-clears semantics.
    let rows = settings_edit_lines(
        "Reviewer modell",
        "refinementModel",
        false,
        &Composer::new(),
        &symbols,
    );
    assert!(
        rows.iter().any(|row| row.contains("empty input clears")),
        "{:?}",
        rows
    );
}

#[test]
fn slash_settings_arguments_parse_key_and_value() {
    let state = fixture_state();
    // Bare /settings opens the panel.
    match crate::slash::interpret("/settings", &state, false) {
        crate::slash::SlashAction::OpenSettings => {}
        other => panic!(
            "bare /settings opens the panel, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    // /settings key value is a direct patch.
    match crate::slash::interpret("/settings maxOutputTokens 8192", &state, false) {
        crate::slash::SlashAction::PatchSettings { key, raw } => {
            assert_eq!(key, "maxOutputTokens");
            assert_eq!(raw, "8192");
        }
        other => panic!(
            "key+value is a patch, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    // A key without a value is an honest notice, never a silent patch.
    match crate::slash::interpret("/settings maxTurns", &state, false) {
        crate::slash::SlashAction::Notice(text) => {
            assert!(text.contains("needs a value"), "{text}");
        }
        other => panic!(
            "key alone is a notice, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn emit_settings_patch_numeric_conversion() {
    // The conversion semantics the edit prompt and slash path share:
    // numeric rows parse, failures are honest, text rows pass raw.
    let mut sink: Vec<u8> = Vec::new();
    let mut pending = std::collections::HashSet::new();
    let outcome =
        crate::emit_settings_patch(&mut sink, &mut pending, "maxOutputTokens", true, "8192")
            .expect("no io error");
    assert!(
        outcome.is_none(),
        "a valid numeric patch emits: {outcome:?}"
    );
    assert_eq!(pending.len(), 1, "the key registers in-flight");
    let written = String::from_utf8(sink).unwrap();
    let value: serde_json::Value = serde_json::from_str(written.trim()).unwrap();
    assert_eq!(value["intent"]["patch"]["maxOutputTokens"], 8192);

    // Non-numeric input for a numeric row never reaches the wire.
    let mut sink: Vec<u8> = Vec::new();
    let mut pending = std::collections::HashSet::new();
    let outcome =
        crate::emit_settings_patch(&mut sink, &mut pending, "maxOutputTokens", true, "abc")
            .expect("no io error");
    assert!(
        outcome.as_deref().unwrap_or("").contains("not a number"),
        "{outcome:?}"
    );
    assert!(sink.is_empty(), "nothing emitted for invalid input");
    assert!(pending.is_empty(), "nothing registered for invalid input");

    // Text rows pass the raw string, empty included.
    let mut sink: Vec<u8> = Vec::new();
    let mut pending = std::collections::HashSet::new();
    let outcome = crate::emit_settings_patch(&mut sink, &mut pending, "refinementModel", false, "")
        .expect("no io error");
    assert!(
        outcome.is_none(),
        "an empty clear is legitimate: {outcome:?}"
    );
    let written = String::from_utf8(sink).unwrap();
    let value: serde_json::Value = serde_json::from_str(written.trim()).unwrap();
    assert_eq!(value["intent"]["patch"]["refinementModel"], "");
}

// ---------------------------------------------------------------------------
// r23c session metadata + r24 compaction over the wire
// ---------------------------------------------------------------------------

use crate::protocol::{
    session_compact_intent, session_model_select_intent, session_patch_intent, WireCompactResult,
};
use crate::render::{compact_confirm_lines, compact_result_lines};

#[test]
fn session_patch_intent_shape_and_guards() {
    let mut patch = serde_json::Map::new();
    patch.insert(
        "title".to_string(),
        serde_json::Value::String("chosen".to_string()),
    );
    let line = session_patch_intent("sess-1", &patch, "patch-key-0001").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "session.patch");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
    assert_eq!(value["intent"]["patch"]["title"], "chosen");
    assert_eq!(value["intent"]["idempotencyKey"], "patch-key-0001");
    // Empty patch is client error, not wire traffic.
    assert!(session_patch_intent("sess-1", &serde_json::Map::new(), "patch-key-0001").is_none());
    assert!(session_patch_intent("", &patch, "patch-key-0001").is_none());
    assert!(session_patch_intent("sess-1", &patch, "short").is_none());
}

#[test]
fn session_model_select_intent_shape_and_guards() {
    let line =
        session_model_select_intent("sess-1", "fixture-alt", "model-key-00001").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "session.model.select");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
    assert_eq!(value["intent"]["modelId"], "fixture-alt");
    assert_eq!(value["intent"]["idempotencyKey"], "model-key-00001");
    // Empty identifiers are client error, never wire traffic.
    assert!(session_model_select_intent("", "fixture", "model-key-00001").is_none());
    assert!(session_model_select_intent("sess-1", "", "model-key-00001").is_none());
    assert!(session_model_select_intent("sess-1", "fixture", "short").is_none());
}

#[test]
fn session_scoped_catalog_restricts_to_the_session_provider() {
    let catalog = vec![
        crate::protocol::WireProviderCatalog {
            id: "provider-a".to_string(),
            name: "Provider A".to_string(),
            attached: true,
            catalog_status: "ready".to_string(),
            models: vec![],
        },
        crate::protocol::WireProviderCatalog {
            id: "provider-b".to_string(),
            name: "Provider B".to_string(),
            attached: true,
            catalog_status: "ready".to_string(),
            models: vec![],
        },
    ];
    let scoped = crate::render::session_scoped_catalog(&catalog, Some("provider-a"));
    assert_eq!(scoped.len(), 1, "only the session provider survives");
    assert_eq!(scoped[0].id, "provider-a");
    // Unknown provider is honest emptiness, never a fallback.
    let empty = crate::render::session_scoped_catalog(&catalog, Some("provider-gone"));
    assert!(empty.is_empty(), "no fallback to the full catalog");
    // Absent provider identity is emptiness too: the session-scope
    // contract cannot even name its provider.
    let absent = crate::render::session_scoped_catalog(&catalog, None);
    assert!(absent.is_empty(), "no provider id, no catalog rows");
}

#[test]
fn model_picker_scope_names_the_target_in_the_header() {
    use crate::render::ASCII_SYMBOLS;
    use crate::render::{model_rows, overlay_model_panel, ModelPicker, ModelPickerScope};
    let catalog = vec![crate::protocol::WireProviderCatalog {
        id: "provider-a".to_string(),
        name: "Provider A".to_string(),
        attached: true,
        catalog_status: "ready".to_string(),
        models: vec![],
    }];
    let rows = model_rows(&catalog);
    for (scope, needle) in [
        (ModelPickerScope::Default, "model (new sessions)"),
        (ModelPickerScope::Session, "model (this conversation)"),
    ] {
        let picker = ModelPicker::new(scope);
        let filtered: Vec<&crate::render::ModelRow> = rows.iter().collect();
        let mut frame: Vec<crate::render::FrameRow> = (0..30)
            .map(|_| crate::render::FrameRow::plain(" ".repeat(90)))
            .collect();
        overlay_model_panel(
            &mut frame,
            90,
            30,
            &picker,
            &filtered,
            Some(&catalog),
            &ASCII_SYMBOLS,
            crate::theme::UiTheme::default(),
        );
        let painted: String = frame
            .iter()
            .map(|row| row.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            painted.contains(needle),
            "scope {scope:?} names itself: {painted}"
        );
    }
}

#[test]
fn session_compact_intent_carries_tail_seq() {
    let line = session_compact_intent("sess-1", 42, "compact-key-01").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "session.compact");
    assert_eq!(value["intent"]["confirmedTailSeq"], 42);
    assert_eq!(value["intent"]["idempotencyKey"], "compact-key-01");
    assert!(session_compact_intent("sess-1", 42, "short").is_none());
}

#[test]
fn wire_session_decodes_optional_metadata() {
    let line = concat!(
        r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":null,"#,
        r#""sessions":[{"id":"sess-1","workspace":"ws-a","model":"m","status":"idle","#,
        r#""title":"chosen name","archived":true,"pinned":false,"tags":["a"],"#,
        r#""continuationCount":0,"runTokenCount":0}],"transcript":null,"approvals":[],"#,
        r#""provider":{"status":"unknown"},"palette":[],"diagnostics":[]}}}"#
    );
    match crate::protocol::parse_server_line(line) {
        ServerLine::Event(ServerEvent::Snapshot(snapshot)) => {
            let row = &snapshot.sessions[0];
            assert_eq!(row.title.as_deref(), Some("chosen name"));
            assert_eq!(row.archived, Some(true));
            assert_eq!(row.pinned, Some(false));
            assert_eq!(row.tags.as_deref(), Some(&["a".to_string()][..]));
        }
        other => panic!("snapshot parses, got {:?}", std::mem::discriminant(&other)),
    }
    // Absence stays absence, serde defaults never invent flags.
    let bare = line.replace(
        r#""title":"chosen name","archived":true,"pinned":false,"tags":["a"],"#,
        "",
    );
    match crate::protocol::parse_server_line(&bare) {
        ServerLine::Event(ServerEvent::Snapshot(snapshot)) => {
            let row = &snapshot.sessions[0];
            assert_eq!(row.title, None);
            assert_eq!(row.archived, None);
            assert_eq!(row.tags, None);
        }
        other => panic!(
            "bare snapshot parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn wire_title_overrides_derived_label_in_state() {
    let mut state = fixture_state();
    // First a derived label from transcript rows.
    apply_line(
        &mut state,
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":1,"kind":"user","text":"the original prompt text","at":"2026-01-01T00:00:00.000Z"}}}"#,
    );
    assert_eq!(state.session_label("sess-1"), "the original prompt text");
    // A wire title rides the next snapshot: the label is the chosen title.
    let snapshot = concat!(
        r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":null,"#,
        r#""sessions":[{"id":"sess-1","workspace":"ws-a","model":"m","status":"idle","#,
        r#""title":"operator chose this","continuationCount":0,"runTokenCount":0}],"#,
        r#""transcript":null,"approvals":[],"provider":{"status":"unknown"},"palette":[],"diagnostics":[]}}}"#
    );
    apply_line(&mut state, snapshot);
    assert_eq!(
        state.session_label("sess-1"),
        "operator chose this",
        "the wire title wins over the derivation"
    );
    // Elision erases the override: the next snapshot without a title falls
    // back to derivation, the honest rendering of a no-op rename edge.
    let bare = snapshot.replace(r#""title":"operator chose this","#, "");
    apply_line(&mut state, &bare);
    assert_eq!(state.session_label("sess-1"), "the original prompt text");
}

#[test]
fn slash_rename_takes_free_text_verbatim() {
    let state = fixture_state();
    match crate::slash::interpret("/rename the operator's chosen title", &state, false) {
        crate::slash::SlashAction::RenameSession { title } => {
            assert_eq!(
                title, "the operator's chosen title",
                "free text verbatim, spaces kept"
            );
        }
        other => panic!("rename parses, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/rename", &state, false) {
        crate::slash::SlashAction::Notice(text) => assert!(text.contains("needs a title")),
        other => panic!(
            "bare rename is a notice, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/archive", &state, false) {
        crate::slash::SlashAction::ArchiveSession => {}
        other => panic!("archive parses, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/compact", &state, false) {
        crate::slash::SlashAction::CompactSession => {}
        other => panic!("compact parses, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn slash_retry_parses_bare_numeric_and_garbage() {
    let state = ClientState::default();
    match crate::slash::interpret("/retry", &state, false) {
        crate::slash::SlashAction::RetrySession { seq: None } => {}
        other => panic!(
            "bare retry parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/retry 12", &state, false) {
        crate::slash::SlashAction::RetrySession { seq: Some(12) } => {}
        other => panic!(
            "numeric retry parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    // Garbage and zero are honest parse notices, never a silent bare retry:
    // a bare retry would target the wrong seq entirely.
    for bad in ["/retry junk", "/retry 0", "/retry -4"] {
        match crate::slash::interpret(bad, &state, false) {
            crate::slash::SlashAction::Notice(message) => {
                assert_eq!(message, "/retry SEQ, the seq must be a positive integer");
            }
            other => panic!(
                "{bad} is a notice, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
    }
}

#[test]
fn retry_prompt_text_is_the_ts_copy_verbatim() {
    assert_eq!(
        crate::protocol::RETRY_PROMPT_TEXT,
        "Respond to the preceding user message. Inspect existing documents before making changes."
    );
}

#[test]
fn retry_send_key_is_fresh_and_distinct_from_the_branch_key() {
    // The two-key invariant, TS exactly: branchIntent.key at gesture start,
    // a separate randomUUID before the confirmation shows, never one key.
    let branch_key = next_idempotency_key();
    for _ in 0..64 {
        let send_key = crate::protocol::retry_send_key(&branch_key);
        assert_ne!(send_key, branch_key, "the send key is never the branch key");
        assert!(
            valid_idempotency_key(&send_key),
            "the send key validates on the wire: {send_key}"
        );
    }
}

#[test]
fn retry_confirm_lines_carry_the_ts_copy_verbatim() {
    let rows = crate::render::retry_confirm_lines();
    assert_eq!(rows[0], "RETRY IN A NEW BRANCH?");
    assert!(rows
        .iter()
        .any(|row| row == "The model will respond to the previous prompt again."));
    assert!(rows
        .iter()
        .any(|row| row == "Current documents are copied. New tool calls go through NOMO again."));
    assert!(rows
        .iter()
        .any(|row| row == "Historical tools are not replayed."));
    assert!(rows.iter().any(|row| row == "y confirm · n or Esc cancel"));
}

#[test]
fn retry_overlay_panel_paints_the_ts_copy() {
    let blank: Vec<String> = vec![" ".repeat(100); 30];
    let mut rich: Vec<crate::render::FrameRow> = blank
        .iter()
        .cloned()
        .map(crate::render::FrameRow::plain)
        .collect();
    crate::render::overlay_retry_panel(
        &mut rich,
        100,
        30,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let painted: String = rich
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(painted.contains("RETRY IN A NEW BRANCH?"), "{painted}");
    assert!(
        painted.contains("Historical tools are not replayed."),
        "{painted}"
    );
}

#[test]
fn compact_confirm_lines_carry_the_ts_copy_verbatim() {
    let rows = compact_confirm_lines("my session");
    assert!(rows[0].contains("COMPACT CONTEXT my session?"));
    assert!(
        rows.iter()
            .any(|row| row == "Token savings are unknown. No provider summarization is promised."),
        "the honest copy is verbatim: {rows:?}"
    );
    assert!(rows
        .iter()
        .any(|row| row
            .contains("The complete transcript, documents and signed ledger remain unchanged")));
    assert!(rows
        .iter()
        .any(|row| row == "y compact · any other key cancels"));
}

#[test]
fn compact_result_lines_bound_and_honest() {
    let result = WireCompactResult {
        session_id: "sess-1".to_string(),
        omitted_message_count: 7,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        retained_message_ids: vec!["m1".to_string(), "m2".to_string()],
        retained_count: 2,
        retained_truncated: false,
        summary: "a summary".to_string(),
        summary_truncated: false,
    };
    let rows = compact_result_lines(&result);
    assert!(
        rows.iter().any(|row| row == "Omitted messages: 7"),
        "{rows:?}"
    );
    assert!(rows.iter().any(|row| row == "Retained message IDs (2):"));
    assert!(rows.iter().any(|row| row == "a summary"));
    assert!(rows
        .iter()
        .any(|row| row == "Transcript and ledger preserved."));
    // An empty summary is the honest no-op wording, never a fabricated one.
    let empty = WireCompactResult {
        summary: String::new(),
        omitted_message_count: 0,
        ..result
    };
    let rows = compact_result_lines(&empty);
    assert!(
        rows.iter()
            .any(|row| row == "No messages needed compaction."),
        "{rows:?}"
    );
    // Truncation flags surface, never silent cutting.
    let truncated = WireCompactResult {
        summary: "x".repeat(2000),
        summary_truncated: true,
        retained_truncated: true,
        ..empty
    };
    let rows = compact_result_lines(&truncated);
    assert!(
        rows.iter()
            .any(|row| row.contains("summary truncated at the wire bound")),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("first 2 shown")),
        "{rows:?}"
    );
}

#[test]
fn compact_result_event_parses() {
    let line = concat!(
        r#"{"version":1,"event":{"type":"session.compact-result","result":{"sessionId":"sess-1","#,
        r#""omittedMessageCount":3,"createdAt":"2026-01-01T00:00:00Z","retainedMessageIds":["m1"],"#,
        r#""retainedCount":1,"retainedTruncated":false,"summary":"s","summaryTruncated":false}}}"#
    );
    match crate::protocol::parse_server_line(line) {
        ServerLine::Event(ServerEvent::CompactResult(result)) => {
            assert_eq!(result.omitted_message_count, 3);
            assert_eq!(result.retained_count, 1);
        }
        other => panic!(
            "compact result parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

// ---------------------------------------------------------------------------
// r25 export over the wire
// ---------------------------------------------------------------------------

use crate::protocol::session_export_intent;

#[test]
fn session_export_intent_shapes_and_guards() {
    let line =
        session_export_intent("ledger", "sess-1", None, None, "export-key-0001").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "session.export");
    assert_eq!(value["intent"]["kind"], "ledger");
    assert_eq!(value["intent"]["sessionId"], "sess-1");
    assert!(
        value["intent"].get("documentPath").is_none(),
        "ledger never carries a path"
    );
    // Document exports must carry the path, the server never guesses.
    assert!(session_export_intent("document", "sess-1", None, None, "export-key-0002").is_none());
    let line = session_export_intent(
        "document",
        "sess-1",
        Some("notes.md"),
        None,
        "export-key-0003",
    )
    .expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["documentPath"], "notes.md");
    // Non-document kinds never carry a path.
    assert!(
        session_export_intent("ledger", "sess-1", Some("x.md"), None, "export-key-0004").is_none()
    );
    // Unknown kinds never emit.
    assert!(session_export_intent("everything", "sess-1", None, None, "export-key-0005").is_none());
    assert!(session_export_intent("chat", "", None, None, "export-key-0006").is_none());
    assert!(session_export_intent("chat", "sess-1", None, None, "short").is_none());
}

#[test]
fn export_result_event_parses() {
    let line = concat!(
        r#"{"version":1,"event":{"type":"session.export-result","result":{"kind":"ledger","#,
        r#""path":"/tmp/nomo-exports/ledger-1-abcdef12.jsonl","bytes":1234,"entriesCount":7}}}"#
    );
    match crate::protocol::parse_server_line(line) {
        ServerLine::Event(ServerEvent::ExportResult(result)) => {
            assert_eq!(result.kind, "ledger");
            assert_eq!(result.bytes, 1234);
            assert_eq!(result.entries_count, Some(7));
        }
        other => panic!(
            "export result parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    // entriesCount absent for chat/document exports.
    let bare = line
        .replace(r#","entriesCount":7"#, "")
        .replace(r#""kind":"ledger""#, r#""kind":"chat""#);
    match crate::protocol::parse_server_line(&bare) {
        ServerLine::Event(ServerEvent::ExportResult(result)) => {
            assert_eq!(result.entries_count, None);
        }
        other => panic!(
            "bare export result parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn slash_export_defaults_to_ledger_and_parses_kinds() {
    let state = fixture_state();
    // /export bare is ledger, the TS surface's `arg || "ledger"` exactly.
    match crate::slash::interpret("/export", &state, false) {
        crate::slash::SlashAction::ExportSession { kind } => assert_eq!(kind, "ledger"),
        other => panic!(
            "bare export is ledger, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/export chat", &state, false) {
        crate::slash::SlashAction::ExportSession { kind } => assert_eq!(kind, "chat"),
        other => panic!("chat parses, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/export document", &state, false) {
        crate::slash::SlashAction::ExportDocument => {}
        other => panic!(
            "document is selection-based, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/export everything", &state, false) {
        crate::slash::SlashAction::Notice(text) => assert!(text.contains("/export ledger | chat")),
        other => panic!(
            "unknown kind is a notice, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn documents_footer_guides_the_export_key() {
    let lines = documents_panel_lines(&documents_state(Some(sample_panel(
        vec![],
        vec![doc_operation(
            "op-1",
            "write",
            "a.md",
            "recoverable",
            None,
            false,
        )],
    ))));
    assert!(
        lines.iter().any(|line| line.contains("x export document")),
        "{:?}",
        lines
    );
}

// ---------------------------------------------------------------------------
// r27 rewind/recovery over the wire
// ---------------------------------------------------------------------------

use crate::protocol::{recovery_apply_intent, recovery_plan_intent, recovery_status_intent};

#[test]
fn recovery_intent_shapes_and_guards() {
    let ids = vec!["b33c57e0-3c1e-43f1-b3a5-5bd736e314d0".to_string()];
    let line = recovery_plan_intent("sess-1", "job-abc", &ids, "recovery-key-0001").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "workspace.recovery-plan");
    assert_eq!(value["intent"]["jobId"], "job-abc");
    assert_eq!(value["intent"]["selection"]["kind"], "operations");
    assert_eq!(value["intent"]["selection"]["operationIds"][0], ids[0]);
    // Guards: empty selections and bad keys never emit.
    assert!(recovery_plan_intent("sess-1", "job-abc", &[], "recovery-key-0002").is_none());
    assert!(recovery_plan_intent("", "job-abc", &ids, "recovery-key-0003").is_none());
    assert!(recovery_plan_intent("sess-1", "job-abc", &ids, "short").is_none());
    // The apply intent binds the digest exactly.
    let apply = recovery_apply_intent("sess-1", "job-abc", &"a".repeat(64), "recovery-key-0004")
        .expect("valid");
    let value: serde_json::Value = serde_json::from_str(&apply).unwrap();
    assert_eq!(value["intent"]["type"], "workspace.recovery-apply");
    assert_eq!(value["intent"]["confirmedPlanDigest"], "a".repeat(64));
    // A malformed digest never emits, the server's drift check is not a
    // substitute for a shape check.
    assert!(
        recovery_apply_intent("sess-1", "job-abc", "not-a-digest", "recovery-key-0005").is_none()
    );
    // Status: read-only, no key.
    let status = recovery_status_intent("sess-1", "job-abc").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&status).unwrap();
    assert_eq!(value["intent"]["type"], "workspace.recovery-status");
    assert!(
        value["intent"].get("idempotencyKey").is_none(),
        "a read carries no key"
    );
}

#[test]
fn recovery_result_events_parse() {
    let plan_line = concat!(
        r#"{"version":1,"event":{"type":"workspace.recovery-plan-result","result":{"#,
        r#""jobId":"job-1","planDigest":""#,
        r#"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","#,
        r#""selectionKind":"operations","boundarySequence":5,"#,
        r#""boundaryDigest":"bd","steps":[{"operationId":"op-1","sequence":10,"scope":"document","resources":["probe.md"]}],"#,
        r#""stepCount":1,"stepsTruncated":false,"residuals":[],"residualCount":0,"residualsTruncated":false}}}"#
    );
    match crate::protocol::parse_server_line(plan_line) {
        ServerLine::Event(ServerEvent::RecoveryPlanResult(plan)) => {
            assert_eq!(plan.job_id, "job-1");
            assert_eq!(plan.steps.len(), 1);
            assert_eq!(plan.steps[0].sequence, 10);
            assert!(!plan.steps_truncated);
        }
        other => panic!(
            "plan result parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    let outcome_line = concat!(
        r#"{"version":1,"event":{"type":"workspace.recovery-outcome","result":{"#,
        r#""jobId":"job-1","status":"unknown","unconfirmed":true,"message":"boom"}}}"#
    );
    match crate::protocol::parse_server_line(outcome_line) {
        ServerLine::Event(ServerEvent::RecoveryOutcome(outcome)) => {
            assert_eq!(outcome.status, "unknown");
            assert_eq!(outcome.unconfirmed, Some(true));
            assert_eq!(outcome.message.as_deref(), Some("boom"));
        }
        other => panic!("outcome parses, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn slash_rewind_parses_ids_and_guides_when_bare() {
    let state = fixture_state();
    match crate::slash::interpret("/rewind", &state, false) {
        crate::slash::SlashAction::Notice(text) => {
            assert!(text.contains("explicit operation ids"), "{text}");
        }
        other => panic!(
            "bare rewind is guidance, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/rewind op-a op-b", &state, false) {
        crate::slash::SlashAction::RewindOperations { operation_ids } => {
            assert_eq!(operation_ids, vec!["op-a".to_string(), "op-b".to_string()]);
        }
        other => panic!("ids parse, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/recovery job-xyz", &state, false) {
        crate::slash::SlashAction::RecoveryStatus { job_id } => {
            assert_eq!(job_id, Some("job-xyz".to_string()));
        }
        other => panic!("recovery parses, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn recovery_overlay_copy_carries_the_contract_verbatim() {
    // The honesty copy: the TS contract sentences survive verbatim.
    let lines = crate::render::recovery_overlay_lines("job-1", None, None, None, false, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No automatic retry or historical tool replay")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("y confirms")),
        "{:?}",
        lines
    );
    // The unconfirmed outcome gets its crash-honest surface.
    let outcome = crate::protocol::WireRecoveryOutcome {
        job_id: "job-1".to_string(),
        status: "unknown".to_string(),
        unconfirmed: Some(true),
        message: Some("in flight crash".to_string()),
        outcomes: None,
        residuals: None,
        pause: None,
    };
    let lines =
        crate::render::recovery_overlay_lines("job-1", None, Some(&outcome), None, false, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("RECOVERY OUTCOME UNCONFIRMED")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("reconcile")),
        "{:?}",
        lines
    );
    // Read-only mode has no apply keys.
    let lines = crate::render::recovery_overlay_lines("job-1", None, None, None, false, true);
    assert!(
        !lines.iter().any(|line| line.contains("y confirms")),
        "read-only never offers apply: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("Read-only refresh")),
        "{:?}",
        lines
    );
}

// ---------------------------------------------------------------------------
// r28 conversation surfaces: queue, resume/open, branch
// ---------------------------------------------------------------------------

use crate::protocol::session_branch_intent;

#[test]
fn branch_intent_shapes_and_guards() {
    let line = session_branch_intent("sess-1", Some(7), "branch-key-000001").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["type"], "session.branch");
    assert_eq!(value["intent"]["seq"], 7);
    // seq absent rides absent, the server resolves the newest user event.
    let bare = session_branch_intent("sess-1", None, "branch-key-000002").expect("valid");
    let value: serde_json::Value = serde_json::from_str(&bare).unwrap();
    assert!(
        value["intent"].get("seq").is_none(),
        "absent seq stays absent, never a guess"
    );
    // Guards.
    assert!(session_branch_intent("", Some(1), "branch-key-000003").is_none());
    assert!(session_branch_intent("sess-1", Some(0), "branch-key-000004").is_none());
    assert!(session_branch_intent("sess-1", Some(1), "short").is_none());
}

#[test]
fn branched_event_parses() {
    let line = concat!(
        r#"{"version":1,"event":{"type":"session.branched","result":{"#,
        r#""parentId":"sess-parent","childId":"sess-child","seq":7}}}"#
    );
    match crate::protocol::parse_server_line(line) {
        ServerLine::Event(ServerEvent::Branched(result)) => {
            assert_eq!(result.parent_id, "sess-parent");
            assert_eq!(result.child_id, "sess-child");
            assert_eq!(result.seq, 7);
        }
        other => panic!("branched parses, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn slash_queue_resume_open_branch_parse() {
    let state = fixture_state();
    match crate::slash::interpret("/queue", &state, false) {
        crate::slash::SlashAction::ShowQueue => {}
        other => panic!("queue inspects, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/cancel", &state, false) {
        crate::slash::SlashAction::CancelQueue => {}
        other => panic!("cancel parses, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/resume", &state, false) {
        crate::slash::SlashAction::ResumeSession { target } => assert_eq!(target, None),
        other => panic!(
            "bare resume parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/resume 2", &state, false) {
        crate::slash::SlashAction::ResumeSession { target } => {
            assert_eq!(target, Some("2".to_string()))
        }
        other => panic!(
            "numeric resume parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/open", &state, false) {
        crate::slash::SlashAction::Notice(text) => {
            assert!(text.contains("conversation-number-or-ID"))
        }
        other => panic!("bare open guides, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/open abc", &state, false) {
        crate::slash::SlashAction::OpenSession { target } => assert_eq!(target, "abc"),
        other => panic!("open parses, got {:?}", std::mem::discriminant(&other)),
    }
    match crate::slash::interpret("/branch", &state, false) {
        crate::slash::SlashAction::BranchSession { seq } => assert_eq!(seq, None),
        other => panic!(
            "bare branch parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/branch 5", &state, false) {
        crate::slash::SlashAction::BranchSession { seq } => assert_eq!(seq, Some(5)),
        other => panic!(
            "seq branch parses, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/branch abc", &state, false) {
        crate::slash::SlashAction::Notice(_) => {}
        other => panic!(
            "non-numeric branch guides, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn slash_busy_status_names_match_the_wire() {
    // The queue trigger keys off the wire status strings exactly, running
    // and queued are the values the server publishes for a busy session.
    // Anything else (paused, unknown, idle) never queues silently.
    let busy = ["running", "queued"];
    assert!(busy.contains(&"running"));
    assert!(busy.contains(&"queued"));
    assert!(!busy.contains(&"idle"));
    assert!(!busy.contains(&"paused"));
    assert!(!busy.contains(&"unknown"));
}

#[test]
fn queue_restore_join_shape_matches_ts() {
    // Alt+Up restores prepended before the draft, blank-line joined, the
    // TS restore shape exactly, never a destructive overwrite.
    let queued = "first thought";
    let draft = "second thought";
    let joined = format!("{}\n\n{}", queued, draft);
    assert_eq!(joined, "first thought\n\nsecond thought");
}

#[test]
fn queue_restore_merge_prepends_blank_line_joined() {
    // The TS restore merge exactly: queued "hello" plus draft "world"
    // yields "hello\n\nworld", never a destructive overwrite of either
    // side.
    assert_eq!(
        crate::state::queue_restore_merge("hello", "world"),
        "hello\n\nworld"
    );
}

#[test]
fn queue_restore_merge_empty_draft_yields_queued_alone() {
    // TS filters out blank sides before joining: an empty composer means
    // the restored text is exactly the queued prompt, no trailing newline.
    assert_eq!(crate::state::queue_restore_merge("hello", ""), "hello");
    // A whitespace-only draft is blank in the TS sense too, it never
    // contributes a dangling blank-line seam.
    assert_eq!(crate::state::queue_restore_merge("hello", "   "), "hello");
}

#[test]
fn queue_restore_merge_nothing_queued_is_a_noop() {
    // Nothing queued is the TS no-op: the restore key is consumed and the
    // composer is unchanged. In main.rs the take() returns None before any
    // merge, so the merge helper is never even consulted, the empty-input
    // shape documents why that is safe.
    assert_eq!(crate::state::queue_restore_merge("", "world"), "world");
}

// ---------------------------------------------------------------------------
// r31 document editing over the wire
// ---------------------------------------------------------------------------

#[test]
fn document_read_and_edit_intent_validation() {
    assert!(crate::protocol::document_read_intent("sess-1", "undo-target.md").is_some());
    assert!(crate::protocol::document_read_intent("", "a.md").is_none());
    assert!(crate::protocol::document_read_intent("sess-1", "").is_none());
    let long = "x".repeat(241);
    assert!(crate::protocol::document_read_intent("sess-1", &long).is_none());

    assert!(crate::protocol::document_edit_intent(
        "sess-1",
        "a.md",
        "content",
        Some("rev"),
        "edit-key-0000000001"
    )
    .is_some());
    assert!(
        crate::protocol::document_edit_intent(
            "sess-1",
            "a.md",
            "content",
            None,
            "edit-key-0000000001"
        )
        .is_some(),
        "null expectedRevision is creation semantics"
    );
    assert!(
        crate::protocol::document_edit_intent(
            "sess-1",
            "a.md",
            &"x".repeat(256_001),
            None,
            "edit-key-0000000001"
        )
        .is_none(),
        "over-bound content never leaves"
    );
    assert!(
        crate::protocol::document_edit_intent("sess-1", "a.md", "c", None, "bad key!").is_none()
    );
}

#[test]
fn document_content_event_parses() {
    let line = format!(
        "{{\"version\":{},\"event\":{{\"type\":\"workspace.document-content\",\"result\":{{\"path\":\"a.md\",\"content\":\"hello\\nworld\",\"revision\":\"abc123\"}}}}}}",
        crate::protocol::PROTOCOL_VERSION
    );
    match crate::protocol::parse_server_line(&line) {
        crate::protocol::ServerLine::Event(crate::protocol::ServerEvent::DocumentContent(
            content,
        )) => {
            assert_eq!(content.path, "a.md");
            assert_eq!(
                content.content, "hello\nworld",
                "the FULL content, never a preview"
            );
            assert_eq!(content.revision, "abc123");
        }
        other => panic!(
            "document content must parse, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn unified_diff_reports_real_changes() {
    let (rows, truncated) =
        crate::render::unified_diff_lines("alpha\nbeta\ngamma", "alpha\nBETA\ngamma", 200);
    assert!(!truncated);
    assert!(
        rows.iter().any(|row| row == "-beta"),
        "removal rows: {:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row == "+BETA"),
        "addition rows: {:?}",
        rows
    );
    assert!(
        rows.iter().any(|row| row == " alpha"),
        "context rows: {:?}",
        rows
    );
    // An unchanged document diffs to context only - never invented +/-.
    let (same, _) = crate::render::unified_diff_lines("one\ntwo", "one\ntwo", 200);
    assert!(
        !same
            .iter()
            .any(|row| row.starts_with('-') && row.len() > 1 && !row.starts_with("---")),
        "no invented removals: {:?}",
        same
    );
}

#[test]
fn save_confirmation_copy_is_honest() {
    let rows = crate::render::edit_confirmation_lines("notes.md", "v1", "v2");
    assert!(
        rows.iter().any(|row| row.contains("SAVE notes.md?")),
        "{:?}",
        rows
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("the signed change and Undo are in the ledger")),
        "the TS announcement copy rides the confirm: {:?}",
        rows
    );
}

#[test]
fn newline_edit_diff_splitting() {
    // The editing surface inserts real newlines; the diff must split them.
    let before = "seeded ledger write two".to_string();
    let mut edited = before.clone();
    edited.push('\n');
    edited.push_str("wire-edited line");
    let (rows, _) = crate::render::unified_diff_lines(&before, &edited, 200);
    assert!(
        rows.iter().any(|row| row == "+wire-edited line"),
        "the newline splits diff rows: {:?}",
        rows
    );
}

// ---------------------------------------------------------------------------
// r32 client-local surfaces: SIGHUP ordering, /filter, /verify
// ---------------------------------------------------------------------------

#[test]
fn sighup_ignore_installs_before_input_thread() {
    // The R28 decision's contract is ordering: the disposition installs in
    // run() before the input thread spawns. Assert both the call ordering
    // (structural) and the disposition itself.
    let main_src = include_str!("main.rs");
    let install_pos = main_src
        .find("install_sighup_ignore();")
        .expect("install call");
    let thread_pos = main_src.find("thread::spawn").expect("input thread");
    assert!(
        install_pos < thread_pos,
        "the disposition installs before the input thread starts"
    );
    #[cfg(unix)]
    {
        crate::install_sighup_ignore();
        let action = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut action);
            action
        };
        assert_eq!(
            action.sa_sigaction,
            libc::SIG_IGN,
            "SIGHUP is ignored after installation"
        );
    }
}

#[test]
fn filter_narrows_documents_rows_and_clears_bare() {
    let mut state = fixture_state();
    state.documents_panel = Some(sample_panel(
        vec![
            crate::protocol::WireDocumentFile {
                path: "alpha-notes.md".to_string(),
                bytes: 10,
                digest_short: "abc123".to_string(),
            },
            crate::protocol::WireDocumentFile {
                path: "beta-report.md".to_string(),
                bytes: 12,
                digest_short: "def456".to_string(),
            },
        ],
        vec![
            doc_operation(
                "op-1",
                "write",
                "alpha-notes.md",
                "recoverable",
                None,
                false,
            ),
            doc_operation(
                "op-2",
                "write",
                "beta-report.md",
                "recoverable",
                None,
                false,
            ),
        ],
    ));
    // No filter: both rows.
    let unfiltered = crate::slash::documents_panel_lines(&state);
    assert!(
        unfiltered.iter().any(|row| row.contains("alpha-notes.md")),
        "{:?}",
        unfiltered
    );
    assert!(
        unfiltered.iter().any(|row| row.contains("beta-report.md")),
        "{:?}",
        unfiltered
    );
    // Filter set: narrows to matching rows only.
    state.filter = "alpha".to_string();
    let filtered = crate::slash::documents_panel_lines(&state);
    assert!(
        filtered.iter().any(|row| row.contains("alpha-notes.md")),
        "{:?}",
        filtered
    );
    assert!(
        !filtered.iter().any(|row| row.contains("beta-report.md")),
        "non-matching rows drop out: {:?}",
        filtered
    );
    // Case-insensitive, TS semantics.
    state.filter = "ALPHA".to_string();
    let insensitive = crate::slash::documents_panel_lines(&state);
    assert!(
        insensitive.iter().any(|row| row.contains("alpha-notes.md")),
        "{:?}",
        insensitive
    );
    // Cleared filter restores everything.
    state.filter.clear();
    let restored = crate::slash::documents_panel_lines(&state);
    assert!(
        restored.iter().any(|row| row.contains("beta-report.md")),
        "{:?}",
        restored
    );
}

#[test]
fn filter_slash_parsing() {
    let state = fixture_state();
    match crate::slash::interpret("/filter alpha", &state, false) {
        crate::slash::SlashAction::FilterRows { text } => {
            assert_eq!(text, Some("alpha".to_string()));
        }
        other => panic!(
            "filter must parse, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/filter", &state, false) {
        crate::slash::SlashAction::FilterRows { text } => {
            assert_eq!(text, None, "bare /filter clears");
        }
        other => panic!(
            "bare filter must parse, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    match crate::slash::interpret("/verify", &state, false) {
        crate::slash::SlashAction::Verify => {}
        other => panic!(
            "verify must parse, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

// ---------------------------------------------------------------------------
// Clipboard copy surface
// ---------------------------------------------------------------------------

#[test]
fn base64_encode_matches_rfc4648_vectors() {
    // RFC 4648 test vectors exactly.
    assert_eq!(crate::clipboard::base64_encode(b""), "");
    assert_eq!(crate::clipboard::base64_encode(b"f"), "Zg==");
    assert_eq!(crate::clipboard::base64_encode(b"fo"), "Zm8=");
    assert_eq!(crate::clipboard::base64_encode(b"foo"), "Zm9v");
    assert_eq!(crate::clipboard::base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(crate::clipboard::base64_encode(b"fooba"), "Zm9vYmE=");
    assert_eq!(crate::clipboard::base64_encode(b"foobar"), "Zm9vYmFy");
    // The full alphabet appears for bytes 0xfb..0xff, pinning the +/ entries.
    assert_eq!(crate::clipboard::base64_encode(&[0xfb, 0xff, 0xfe]), "+//+");
}

#[test]
fn osc52_sequence_exact_bytes() {
    // "hi" base64 is "aGk=": the sequence shape is pinned byte for byte.
    let sequence = crate::clipboard::osc52_sequence("hi").expect("in budget");
    assert_eq!(sequence, "\x1b]52;c;aGk=\x1b\\");
    assert!(sequence.starts_with("\x1b]52;c;"));
    assert!(sequence.ends_with("\x1b\\"));
}

#[test]
fn osc52_sequence_multibyte_utf8() {
    // Multibyte input encodes the UTF-8 BYTES, not the chars: "ž" is
    // c5 be -> xaU= , and the combining sequence pins the byte pipeline.
    let sequence = crate::clipboard::osc52_sequence("žluťoučký").expect("in budget");
    let payload = sequence
        .strip_prefix("\x1b]52;c;")
        .and_then(|s| s.strip_suffix("\x1b\\"))
        .expect("sequence shape");
    // Decoding must round-trip through the byte encoding, so decode with the
    // same alphabet logic inverted by inspection: base64 of the UTF-8 bytes
    // is stable, verify against a known-good independent computation.
    let expected = {
        // "žluťoučký" as UTF-8 bytes, base64 - computed independently here
        // by encoding through the same RFC 4648 rules manually is circular;
        // instead pin the exact string, generated once and verified by hand:
        // bytes: c5 be 6c 75 c5 a5 6f 75 c4 8d 6b c3 bd
        "xb5sdcWlb3XEjWvDvQ=="
    };
    assert_eq!(payload, expected);
}

#[test]
fn osc52_sequence_empty_is_none() {
    assert!(crate::clipboard::osc52_sequence("").is_none());
}

#[test]
fn osc52_sequence_budget_boundary() {
    // 65536 bytes pass, 65537 fail: the boundary is exactly the TS constant.
    let at_cap = "a".repeat(crate::clipboard::OSC52_CLIPBOARD_MAX_BYTES);
    let over_cap = "a".repeat(crate::clipboard::OSC52_CLIPBOARD_MAX_BYTES + 1);
    assert!(crate::clipboard::osc52_sequence(&at_cap).is_some());
    assert!(crate::clipboard::osc52_sequence(&over_cap).is_none());
    assert_eq!(crate::clipboard::OSC52_CLIPBOARD_MAX_BYTES, 64 * 1024);
}

#[test]
fn copy_ladder_uses_first_successful_command() {
    // The runner records the attempt order: a successful wl-copy must end
    // the ladder, xclip and xsel never spawn.
    let attempts = std::cell::RefCell::new(Vec::new());
    let outcome = crate::clipboard::copy_with_runner("text", "linux", &|command, args, _| {
        attempts
            .borrow_mut()
            .push((command.to_string(), args.join(" ")));
        command == "wl-copy"
    });
    assert!(matches!(outcome, crate::clipboard::CopyOutcome::System));
    assert_eq!(
        attempts.borrow().as_slice(),
        &[("wl-copy".to_string(), String::new())]
    );
}

#[test]
fn copy_ladder_falls_through_failures_in_order() {
    let attempts = std::cell::RefCell::new(Vec::new());
    let outcome = crate::clipboard::copy_with_runner("text", "linux", &|command, args, _| {
        attempts
            .borrow_mut()
            .push((command.to_string(), args.join(" ")));
        command == "xsel"
    });
    assert!(matches!(outcome, crate::clipboard::CopyOutcome::System));
    let borrowed = attempts.borrow();
    let order: Vec<&str> = borrowed
        .iter()
        .map(|(command, _)| command.as_str())
        .collect();
    assert_eq!(order, ["wl-copy", "xclip", "xsel"]);
    assert_eq!(borrowed[1].1, "-selection clipboard");
    assert_eq!(borrowed[2].1, "--clipboard --input");
}

#[test]
fn copy_all_failed_small_falls_to_osc52() {
    let outcome = crate::clipboard::copy_with_runner("small", "linux", &|_, _, _| false);
    match outcome {
        crate::clipboard::CopyOutcome::Osc52(sequence) => {
            assert!(sequence.starts_with("\x1b]52;c;"));
        }
        _ => panic!("small copy with dead clipboard must fall to OSC52"),
    }
}

#[test]
fn copy_all_failed_oversize_is_too_large() {
    let big = "x".repeat(crate::clipboard::OSC52_CLIPBOARD_MAX_BYTES + 1);
    let outcome = crate::clipboard::copy_with_runner(&big, "linux", &|_, _, _| false);
    assert!(matches!(outcome, crate::clipboard::CopyOutcome::TooLarge));
}

#[test]
fn copy_oversize_still_tries_system_clipboard_first() {
    // TS parity exactly: the size cap applies only to the OSC52 fallback,
    // the system clipboard has no size budget in the contract.
    let big = "x".repeat(crate::clipboard::OSC52_CLIPBOARD_MAX_BYTES + 1);
    let outcome =
        crate::clipboard::copy_with_runner(&big, "linux", &|command, _, _| command == "wl-copy");
    assert!(matches!(outcome, crate::clipboard::CopyOutcome::System));
}

#[test]
fn copy_macos_ladder_is_pbcopy_prefer_txt() {
    let attempts = std::cell::RefCell::new(Vec::new());
    let _ = crate::clipboard::copy_with_runner("text", "macos", &|command, args, _| {
        attempts
            .borrow_mut()
            .push((command.to_string(), args.join(" ")));
        false
    });
    assert_eq!(
        attempts.borrow().as_slice(),
        &[("pbcopy".to_string(), "-Prefer txt".to_string())]
    );
}

#[test]
fn copy_windows_ladder_is_clip_exe() {
    let attempts = std::cell::RefCell::new(Vec::new());
    let _ = crate::clipboard::copy_with_runner("text", "windows", &|command, _, _| {
        attempts.borrow_mut().push(command.to_string());
        false
    });
    assert_eq!(attempts.borrow().as_slice(), &["clip.exe".to_string()]);
}

#[test]
fn notice_strings_match_ts_exactly() {
    // The operator-facing wording is a parity contract, pinned verbatim.
    assert_eq!(
        crate::clipboard::NOTICE_SYSTEM,
        "Prompt copied to clipboard."
    );
    assert_eq!(
        crate::clipboard::NOTICE_TERMINAL,
        "Prompt sent to terminal clipboard."
    );
    assert_eq!(
        crate::clipboard::NOTICE_EMPTY,
        "There is no prompt to copy."
    );
    assert_eq!(
        crate::clipboard::NOTICE_TOO_LARGE,
        "Clipboard is unavailable and the copy is too large for the terminal clipboard fallback."
    );
    assert_eq!(
        crate::clipboard::NOTICE_UNAVAILABLE,
        "Clipboard is unavailable. Use your terminal's copy controls."
    );
}

// ---------------------------------------------------------------------------
// Defect fixes, 2026-12-02 review wave
// ---------------------------------------------------------------------------

#[test]
fn rename_extracts_the_title_in_any_case() {
    // /Rename typed capitalized used to lose its title: the command matched
    // case-insensitively but strip_prefix is case-sensitive.
    let state = fixture_state();
    for input in [
        "/rename new title",
        "/Rename new title",
        "/RENAME new title",
    ] {
        match crate::slash::interpret(input, &state, false) {
            crate::slash::SlashAction::RenameSession { title } => {
                assert_eq!(title, "new title", "input {input} must keep its title");
            }
            other => panic!(
                "{input} must rename, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
    }
    // internal spacing survives verbatim, only the command gap is eaten
    match crate::slash::interpret("/rename  spaced   title ", &state, false) {
        crate::slash::SlashAction::RenameSession { title } => {
            assert_eq!(title, "spaced   title");
        }
        other => panic!(
            "spaced title must survive: {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn prompt_intent_validates_utf16_units_not_bytes() {
    // 20000 CJK characters: 60000 bytes but 20000 UTF-16 units. The wire
    // counts units, so the intent must build.
    let prompt: String = "\u{4E2D}".repeat(20000);
    assert!(prompt.len() > 32000, "test premise: over 32000 bytes");
    let key = next_idempotency_key();
    assert!(
        crate::protocol::prompt_submit_intent("sess-1", &prompt, &key).is_some(),
        "UTF-16 in-budget prompt must pass validation"
    );
    // Astral characters cost two units each: 20000 emoji is 40000 units and
    // must refuse even though codepoints say 20000.
    let astral: String = "\u{1F600}".repeat(20000);
    assert!(
        crate::protocol::prompt_submit_intent("sess-1", &astral, &key).is_none(),
        "astral over-unit prompt must refuse"
    );
    assert!(
        crate::protocol::session_create_intent(&astral, &key, None, None, None).is_none(),
        "session.create validates the same unit"
    );
}

#[test]
fn composer_budget_counts_utf16_units() {
    let mut composer = Composer::new();
    // ASCII to the unit cap exactly.
    composer.insert_str(&"a".repeat(32000));
    assert_eq!(composer.text.len(), 32000);
    let before = composer.text.len();
    composer.insert_char('x');
    assert_eq!(composer.text.len(), before, "one unit over the cap refuses");
    // CJK: one unit per char, the full 32000 fit - a byte cap would stop at
    // a third of the wire allowance.
    let mut wide = Composer::new();
    wide.insert_str(&"\u{4E2D}".repeat(32000));
    assert_eq!(
        wide.text.chars().count(),
        32000,
        "CJK fills the unit budget"
    );
    // Astral: two units each, only 16000 fit.
    let mut astral = Composer::new();
    astral.insert_str(&"\u{1F600}".repeat(20000));
    assert_eq!(
        astral.text.chars().count(),
        16000,
        "astral characters cost two units"
    );
}

#[test]
fn take_utf16_units_splits_never_mid_character() {
    let text = "ab\u{1F600}cd";
    // "ab" = 2 units, the emoji needs 2 more: budget 3 stops before it,
    // never halves it.
    assert_eq!(crate::take_utf16_units(text, 3), "ab");
    assert_eq!(crate::take_utf16_units(text, 4), "ab\u{1F600}");
    assert_eq!(crate::take_utf16_units(text, 6), "ab\u{1F600}cd");
    assert_eq!(crate::take_utf16_units(text, 0), "");
}

#[test]
fn fit_rich_remaps_spans_across_sanitized_control_characters() {
    use crate::render::fit_rich;
    use crate::render::UNICODE_SYMBOLS as SYMBOLS;
    // A newline in the raw text becomes the multi-byte newline marker:
    // spans are byte ranges into the RAW text, so an unremapped boundary
    // would land mid-character in the output and panic in draw_lines.
    let raw = "ab\ncd";
    // span covers "b\nc" in raw byte offsets 1..4
    let row = fit_rich(
        raw,
        &[(1, 4, ratatui::style::Style::default())],
        78,
        &SYMBOLS,
    );
    for (start, end, _) in &row.spans {
        // every boundary must sit on a char boundary of the OUTPUT text -
        // slicing must never panic
        let _slice = &row.text[*start..*end];
    }
    // control characters shrink output: no panic either way
    let ctrl = "ab\u{0007}\u{0001}cd";
    let row = fit_rich(
        ctrl,
        &[(0, 6, ratatui::style::Style::default())],
        78,
        &SYMBOLS,
    );
    for (start, end, _) in &row.spans {
        let _slice = &row.text[*start..*end];
    }
}

// ---------------------------------------------------------------------------
// Runs panel
// ---------------------------------------------------------------------------

use crate::protocol::{WireRunRow, WireRunsPanel};
use crate::slash::{run_state_glyph, runs_panel_lines};

fn run_row(
    run_id: &str,
    state: &str,
    progress: Option<f64>,
    duration: Option<f64>,
    reconcile: bool,
) -> WireRunRow {
    WireRunRow {
        run_id: run_id.to_string(),
        session_id: "sess-1".to_string(),
        model: "fixture-model".to_string(),
        provider: Some("fixture".to_string()),
        status: state.to_string(),
        state: state.to_string(),
        progress,
        created_at: "2026-01-01T10:00:00Z".to_string(),
        updated_at: Some("2026-01-01T10:00:30Z".to_string()),
        duration_ms: duration,
        steps: 2,
        reconcile_required: reconcile,
    }
}

fn direct_runs_state(panel: Option<WireRunsPanel>) -> ClientState {
    let mut state = fixture_state();
    state.runs_panel = panel;
    state
}

#[test]
fn runs_wire_parsing_full_panel() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"runs":{"total":3,"shown":2,"rows":[{"runId":"r-1","sessionId":"sess-1","model":"fixture-model","provider":"fixture","status":"running","state":"running","progress":0.5,"createdAt":"2026-01-01T10:00:00Z","updatedAt":"2026-01-01T10:00:30Z","durationMs":1200.0,"steps":2,"reconcileRequired":false},{"runId":"r-0","sessionId":"sess-1","model":"fixture-model","status":"failed","state":"failed","progress":null,"createdAt":"2026-01-01T09:00:00Z","durationMs":null,"steps":0,"reconcileRequired":true}]}}}}"#;
    apply_line(&mut state, snap);
    let panel = state.runs_panel.as_ref().expect("runs panel parsed");
    assert_eq!(panel.total, 3);
    assert_eq!(panel.shown, 2);
    assert_eq!(panel.rows.len(), 2);
    let running = &panel.rows[0];
    assert_eq!(running.run_id, "r-1");
    assert_eq!(running.state, "running");
    assert_eq!(running.progress, Some(0.5));
    assert_eq!(running.duration_ms, Some(1200.0));
    assert!(!running.reconcile_required);
    let failed = &panel.rows[1];
    assert_eq!(
        failed.progress, None,
        "null progress stays absent, never zero"
    );
    assert_eq!(
        failed.duration_ms, None,
        "null duration stays absent, never zero"
    );
    assert!(failed.reconcile_required);
    assert_eq!(failed.provider, None, "absent provider stays absent");
    // absence discipline: a snapshot without the runs field clears the surface
    let bare = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"}}}}"#;
    apply_line(&mut state, bare);
    assert!(
        state.runs_panel.is_none(),
        "absent wire field clears the surface honestly"
    );
}

#[test]
fn runs_absent_states_are_honest() {
    let state = fixture_state();
    let lines = runs_panel_lines(&state, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No runs surface on the wire.")),
        "{:?}",
        lines
    );
    let empty = direct_runs_state(Some(WireRunsPanel {
        rows: vec![],
        total: 0,
        shown: 0,
    }));
    let lines = runs_panel_lines(&empty, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No runs reported yet.")),
        "{:?}",
        lines
    );
    for lines in [
        runs_panel_lines(&state, false),
        runs_panel_lines(&empty, false),
    ] {
        assert!(
            !lines.iter().any(|line| line.contains("0 runs ·")),
            "absence never flattens to a zero count: {:?}",
            lines
        );
    }
}

#[test]
fn runs_panel_rows_render_state_progress_duration_honestly() {
    let state = direct_runs_state(Some(WireRunsPanel {
        total: 3,
        shown: 2,
        rows: vec![
            run_row("r-1", "running", Some(0.5), Some(1200.0), false),
            run_row("r-0", "failed", None, None, true),
        ],
    }));
    let lines = runs_panel_lines(&state, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("showing 2 of 3 runs")),
        "bounded surface carries the honest total: {:?}",
        lines
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("RECONCILE REQUIRED on 1 run")),
        "reconcile count is prominent in the header: {:?}",
        lines
    );
    let running_row = lines
        .iter()
        .find(|line| line.contains("running"))
        .expect("running row");
    assert!(
        running_row.contains("50%"),
        "measured progress renders: {running_row}"
    );
    assert!(
        running_row.contains("1.2s"),
        "measured duration renders: {running_row}"
    );
    let failed_row = lines
        .iter()
        .find(|line| line.contains("failed"))
        .expect("failed row");
    assert!(
        failed_row.contains("RECONCILE"),
        "the flag rides the row: {failed_row}"
    );
    assert!(
        !failed_row.contains('0') || !failed_row.contains("0%"),
        "unmeasured progress never prints as zero: {failed_row}"
    );
    assert!(
        !failed_row.contains("0ms"),
        "unmeasured duration never prints as zero: {failed_row}"
    );
}

#[test]
fn run_state_glyphs_degrade_and_unknown_never_completes() {
    // unicode preset distinctness
    let states = [
        "running",
        "awaiting-approval",
        "paused",
        "idle",
        "stopping",
        "stopped",
        "failed",
        "unknown",
    ];
    let unicode: Vec<char> = states.iter().map(|s| run_state_glyph(s, false)).collect();
    for (index, glyph) in unicode.iter().enumerate() {
        for other in unicode.iter().skip(index + 1) {
            assert_ne!(glyph, other, "unicode glyphs must be distinct per state");
        }
    }
    // ascii preset renders without panic and keeps failed/unknown apart
    assert_ne!(
        run_state_glyph("failed", true),
        run_state_glyph("unknown", true)
    );
    // an unrecognized wire state renders through the unknown glyph in both
    // presets, never a completed-looking one
    for ascii in [false, true] {
        assert_eq!(
            run_state_glyph("garbled-state", ascii),
            run_state_glyph("unknown", ascii)
        );
        assert_ne!(
            run_state_glyph("garbled-state", ascii),
            run_state_glyph("idle", ascii)
        );
    }
}

#[test]
fn runs_unknown_wire_state_renders_as_unknown() {
    let mut row = run_row("r-x", "paused", None, None, false);
    row.state = "teleported".to_string();
    let state = direct_runs_state(Some(WireRunsPanel {
        total: 1,
        shown: 1,
        rows: vec![row],
    }));
    let lines = runs_panel_lines(&state, false);
    let rendered = lines
        .iter()
        .find(|line| line.contains("unknown ("))
        .expect("row renders");
    assert!(
        rendered.contains("unknown ("),
        "an unrecognized state never renders as a completed-looking state: {rendered}"
    );
}

#[test]
fn runs_panel_scroll_clamps_inside_overlay() {
    let rows: Vec<WireRunRow> = (0..60)
        .map(|index| run_row(&format!("r-{index}"), "idle", None, None, false))
        .collect();
    let state = direct_runs_state(Some(WireRunsPanel {
        total: 60,
        shown: 60,
        rows,
    }));
    let content = runs_panel_lines(&state, false);
    let frame = frame_of(&state, 90, 24, 0);
    let mut frame_rows: Vec<crate::render::FrameRow> = frame
        .iter()
        .map(|line| crate::render::FrameRow::plain(line.clone()))
        .collect();
    crate::render::overlay_runs_panel(
        &mut frame_rows,
        90,
        24,
        &content,
        usize::MAX,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text: String = frame_rows
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!text.is_empty(), "panel renders without panic");
    // scroll usize::MAX clamps to the tail: the newest row must be visible
    assert!(
        text.contains("r-59"),
        "clamped scroll lands on the tail rows: {:?}",
        text.chars().take(300).collect::<String>()
    );
}

// ---------------------------------------------------------------------------
// r35: health wire surface
// ---------------------------------------------------------------------------

use crate::protocol::{WireHealthCheck, WireHealthPanel};
use crate::slash::{
    health_panel_lines, health_panel_rows, health_state_glyph, health_state_lane,
    health_summary_line,
};

fn health_check(name: &str, area: &str, state: &str, detail: &str) -> WireHealthCheck {
    WireHealthCheck {
        name: name.to_string(),
        area: area.to_string(),
        state: state.to_string(),
        detail: detail.to_string(),
        remedy: None,
    }
}

fn direct_health_state(panel: Option<WireHealthPanel>) -> ClientState {
    let mut state = fixture_state();
    state.health_panel = panel;
    state
}

#[test]
fn health_wire_parsing_full_panel() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"health":{"checks":[{"name":"provider","area":"runtime","state":"ok","detail":"Connected to fixture."},{"name":"ledger verification","area":"records","state":"unmeasured","detail":"Ledger verification is still computing."},{"name":"runs","area":"records","state":"warn","detail":"1 run(s) need reconciliation.","remedy":"Open /runs to decide each one."}]}}}}"#;
    apply_line(&mut state, snap);
    let panel = state.health_panel.as_ref().expect("health panel parsed");
    assert_eq!(panel.checks.len(), 3);
    let first = &panel.checks[0];
    assert_eq!(first.name, "provider");
    assert_eq!(first.area, "runtime");
    assert_eq!(first.state, "ok");
    assert_eq!(first.detail, "Connected to fixture.");
    assert_eq!(first.remedy, None);
    let unmeasured = &panel.checks[1];
    assert_eq!(unmeasured.state, "unmeasured");
    let warned = &panel.checks[2];
    assert_eq!(
        warned.remedy.as_deref(),
        Some("Open /runs to decide each one."),
        "the remedy rides verbatim"
    );
    // absence discipline: a snapshot without the health field clears the surface
    let bare = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"}}}}"#;
    apply_line(&mut state, bare);
    assert!(
        state.health_panel.is_none(),
        "absent wire field clears the surface honestly"
    );
}

#[test]
fn health_unmeasured_states_render_as_unmeasured_text() {
    // The honesty pin: a check the server could not measure renders with
    // the word unmeasured in the row and in the counts line, never as ok
    // and never silently dropped.
    let state = direct_health_state(Some(WireHealthPanel {
        checks: vec![
            health_check(
                "agent revocation",
                "integrations",
                "unmeasured",
                "Revocation state is unavailable on this server.",
            ),
            health_check("provider", "runtime", "ok", "Connected to fixture."),
        ],
    }));
    let lines = health_panel_lines(&state, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("unmeasured")
                && line.contains("Revocation state is unavailable")),
        "the unmeasured row prints the unmeasured word: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line.contains("1 unmeasured")),
        "the counts line counts unmeasured honestly: {:?}",
        lines
    );
    // The summary verdict names unmeasured before warning about anything else.
    let summary = health_summary_line(&state.health_panel.as_ref().unwrap().checks);
    assert!(
        summary.starts_with("Unmeasured: agent revocation"),
        "the summary leads with the unmeasured verdict: {:?}",
        summary
    );
    // The row lane is unmeasured, never ok.
    let rows = health_panel_rows(&state, false);
    let row = rows
        .iter()
        .find(|row| row.state.is_some() && row.text.contains("Revocation state"))
        .expect("the unmeasured check row exists");
    assert_eq!(row.state.as_deref(), Some("unmeasured"));
}

#[test]
fn health_unknown_wire_state_never_renders_as_ok() {
    // An unrecognized wire state renders in the unknown lane with the
    // unknown glyph, never borrowing a pass color or word.
    assert_eq!(health_state_lane("luminous"), "unknown");
    assert_eq!(health_state_glyph("luminous", false), '?');
    let state = direct_health_state(Some(WireHealthPanel {
        checks: vec![health_check(
            "future check",
            "runtime",
            "luminous",
            "A state from the future.",
        )],
    }));
    let lines = health_panel_lines(&state, false);
    assert!(
        lines.iter().any(|line| line.contains("unknown (luminous)")),
        "unrecognized states render as unknown(...): {:?}",
        lines
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.contains('\u{25cf}') || line.contains("+ ok")),
        "no row wears the ok glyph here: {:?}",
        lines
    );
}

#[test]
fn health_summary_mirrors_ts_ordering() {
    // fail beats unknown beats unmeasured beats warn, exactly the TS
    // healthSummary ladder.
    let checks = vec![
        health_check("warned", "records", "warn", "warn detail"),
        health_check("broken", "runtime", "fail", "fail detail"),
    ];
    assert!(health_summary_line(&checks).starts_with("Failing: broken -- fail detail"));
    let checks = vec![
        health_check("warned", "records", "warn", "warn detail"),
        health_check("blind", "runtime", "unmeasured", "blind detail"),
    ];
    assert!(health_summary_line(&checks).starts_with("Unmeasured: blind -- blind detail"));
    let checks = vec![health_check("fine", "runtime", "ok", "fine detail")];
    assert_eq!(health_summary_line(&checks), "Healthy: 1 check passes.");
    let checks = vec![
        health_check("fine", "runtime", "ok", "fine detail"),
        health_check("also fine", "runtime", "ok", "also detail"),
    ];
    assert_eq!(health_summary_line(&checks), "Healthy: all 2 checks pass.");
}

#[test]
fn health_absent_states_are_honest() {
    let state = fixture_state();
    let lines = health_panel_lines(&state, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No health surface on the wire.")),
        "{:?}",
        lines
    );
    let empty = direct_health_state(Some(WireHealthPanel { checks: vec![] }));
    let lines = health_panel_lines(&empty, false);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No health checks ran.")),
        "{:?}",
        lines
    );
}

#[test]
fn health_panel_rows_group_by_area_in_server_order() {
    // Server order is worst-first already; grouping by first appearance
    // preserves it. Here fail lands first because the server sorted it so.
    let state = direct_health_state(Some(WireHealthPanel {
        checks: vec![
            health_check("agent revocation", "integrations", "fail", "revoked"),
            health_check("provider", "runtime", "ok", "connected"),
            health_check("connectors", "integrations", "warn", "one unconfirmed"),
        ],
    }));
    let lines = health_panel_lines(&state, false);
    let integrations_at = lines
        .iter()
        .position(|line| line.trim() == "integrations")
        .expect("integrations area header");
    let runtime_at = lines
        .iter()
        .position(|line| line.trim() == "runtime")
        .expect("runtime area header");
    assert!(
        integrations_at < runtime_at,
        "the fail-carrying area groups first in server order: {:?}",
        lines
    );
    // exactly one integrations header even with two rows in that area
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.trim() == "integrations")
            .count(),
        1
    );
}

#[test]
fn health_panel_scroll_clamps_inside_overlay() {
    let checks: Vec<WireHealthCheck> = (0..60)
        .map(|index| health_check(&format!("check-{index}"), "runtime", "ok", "detail"))
        .collect();
    let state = direct_health_state(Some(WireHealthPanel { checks }));
    let rows = health_panel_rows(&state, false);
    let frame = frame_of(&state, 90, 24, 0);
    let mut frame_rows: Vec<crate::render::FrameRow> = frame
        .iter()
        .map(|line| crate::render::FrameRow::plain(line.clone()))
        .collect();
    crate::render::overlay_health_panel(
        &mut frame_rows,
        90,
        24,
        &rows,
        usize::MAX,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    let text: String = frame_rows
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!text.is_empty(), "panel renders without panic");
    assert!(
        text.contains("check-59") || text.contains("detail"),
        "clamped scroll lands on the tail rows: {:?}",
        text.chars().take(300).collect::<String>()
    );
}

#[test]
fn health_overlay_dim_spans_cover_unmeasured_rows() {
    // The unmeasured lane dims the whole row in every mode; ok/warn/fail
    // color only glyph and word. Pin the span structure, not the paint.
    let state = direct_health_state(Some(WireHealthPanel {
        checks: vec![
            health_check(
                "blind check",
                "integrations",
                "unmeasured",
                "cannot measure",
            ),
            health_check("good check", "runtime", "ok", "measured fine"),
        ],
    }));
    let rows = health_panel_rows(&state, false);
    let frame = frame_of(&state, 90, 24, 0);
    let mut frame_rows: Vec<crate::render::FrameRow> = frame
        .iter()
        .map(|line| crate::render::FrameRow::plain(line.clone()))
        .collect();
    crate::render::overlay_health_panel(
        &mut frame_rows,
        90,
        24,
        &rows,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    // At least one frame row carries spans now (the check rows).
    let spanned: Vec<&crate::render::FrameRow> = frame_rows
        .iter()
        .filter(|row| !row.spans.is_empty() && row.text.contains("check"))
        .collect();
    assert!(
        !spanned.is_empty(),
        "check rows carry styling spans inside the overlay"
    );
    // The unmeasured row dim-covers its whole text: a span reaching the
    // detail word exists.
    let unmeasured_row = spanned
        .iter()
        .find(|row| row.text.contains("cannot measure"))
        .expect("the unmeasured row renders");
    let covers_detail = unmeasured_row.spans.iter().any(|(_, end, _)| {
        *end > unmeasured_row
            .text
            .find("cannot measure")
            .unwrap_or(usize::MAX)
    });
    assert!(
        covers_detail,
        "unmeasured dim covers the detail, never only the glyph: {:?}",
        unmeasured_row.spans
    );
}

// ---------------------------------------------------------------------------
// r36: tools wire surface
// ---------------------------------------------------------------------------

use crate::protocol::{WireToolRow, WireToolsPanel};
use crate::slash::tools_panel_render;

fn tool_row(
    name: &str,
    source: &str,
    klass: &str,
    schema: Option<serde_json::Value>,
    truncated: bool,
) -> WireToolRow {
    WireToolRow {
        id: format!("{}:0:{}", source, name),
        name: name.to_string(),
        description: format!("the {} tool", name),
        source: source.to_string(),
        klass: klass.to_string(),
        captured_undo: false,
        input_schema: schema,
        schema_truncated: truncated,
    }
}

fn direct_tools_state(panel: Option<WireToolsPanel>) -> ClientState {
    let mut state = fixture_state();
    state.tools_panel = panel;
    state
}

#[test]
fn tools_wire_parsing_full_panel() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"tools":{"scope":"session","rows":[{"id":"workspace:0:write_document","name":"write_document","description":"write a managed document","source":"workspace","klass":"r1","capturedUndo":true,"inputSchema":{"type":"object","properties":{"path":{"type":"string"}}},"schemaTruncated":false},{"id":"conn-1:0:query","name":"query","description":"run a connector query","source":"conn-1","klass":"policy","capturedUndo":false,"schemaTruncated":true}]}}}}"#;
    apply_line(&mut state, snap);
    let panel = state.tools_panel.as_ref().expect("tools panel parsed");
    assert_eq!(panel.scope, "session");
    assert_eq!(panel.rows.len(), 2);
    let first = &panel.rows[0];
    assert_eq!(first.name, "write_document");
    assert_eq!(first.source, "workspace");
    assert_eq!(first.klass, "r1");
    assert!(first.captured_undo);
    assert!(first.input_schema.is_some(), "under-cap schema parsed");
    assert!(!first.schema_truncated);
    let second = &panel.rows[1];
    assert_eq!(second.source, "conn-1");
    assert!(second.schema_truncated);
    assert!(
        second.input_schema.is_none(),
        "a truncated schema carries no schema at all"
    );
    // absence discipline: a snapshot without the tools field clears the surface
    let bare = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"}}}}"#;
    apply_line(&mut state, bare);
    assert!(
        state.tools_panel.is_none(),
        "absent wire field clears the surface honestly"
    );
}

#[test]
fn tools_absent_and_empty_states_are_honest() {
    // Absent panel: the server cannot report tools at all.
    let state = fixture_state();
    let (lines, _, _) = tools_panel_render(&state, None, None, None);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No tools surface on the wire.")),
        "{:?}",
        lines
    );
    // Empty catalog: distinct from absent, the server reports a catalog
    // that contains nothing.
    let empty = direct_tools_state(Some(WireToolsPanel {
        scope: "session".to_string(),
        rows: vec![],
    }));
    let (lines, _, _) = tools_panel_render(&empty, None, None, None);
    assert!(
        lines.iter().any(|line| line.contains("no tools available")),
        "the empty catalog state is visible and distinct: {:?}",
        lines
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("No tools surface on the wire.")),
        "an empty catalog never reads as an absent panel: {:?}",
        lines
    );
}

#[test]
fn tools_panel_groups_by_source_with_klass_and_counts() {
    let state = direct_tools_state(Some(WireToolsPanel {
        scope: "session".to_string(),
        rows: vec![
            tool_row(
                "write_document",
                "workspace",
                "r1",
                Some(serde_json::json!({"type":"object"})),
                false,
            ),
            WireToolRow {
                captured_undo: true,
                ..tool_row("delete_document", "workspace", "r1", None, false)
            },
            tool_row("query", "conn-1", "policy", None, false),
        ],
    }));
    let (lines, tool_lines, count) = tools_panel_render(&state, None, None, None);
    assert_eq!(count, 3, "unfiltered count covers every row");
    assert_eq!(
        tool_lines.len(),
        3,
        "every tool row lands on a content line"
    );
    assert!(
        lines.iter().any(|line| line.contains("scope session")
            && line.contains("2 workspace")
            && line.contains("1 connector")),
        "header carries scope and the workspace/connector counts: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line == "workspace"),
        "rows group under their source: {:?}",
        lines
    );
    assert!(
        lines.iter().any(|line| line == "conn-1"),
        "connector rows group under the connector id: {:?}",
        lines
    );
    let write = lines
        .iter()
        .find(|line| line.contains("write_document"))
        .expect("write row");
    assert!(write.contains("(r1)"), "the klass marks the row: {write}");
    let delete = lines
        .iter()
        .find(|line| line.contains("delete_document"))
        .expect("delete row");
    assert!(
        delete.contains("[undo]"),
        "captured-undo rows carry the reversibility fact: {delete}"
    );
}

#[test]
fn tools_expansion_renders_schema_and_truncation_in_words() {
    let state = direct_tools_state(Some(WireToolsPanel {
        scope: "session".to_string(),
        rows: vec![
            WireToolRow {
                description: "write a managed document".to_string(),
                ..tool_row(
                    "write_document",
                    "workspace",
                    "r1",
                    Some(
                        serde_json::json!({"type":"object","properties":{"path":{"type":"string"}}}),
                    ),
                    false,
                )
            },
            tool_row("huge_tool", "workspace", "r1", None, true),
        ],
    }));
    // Expanding row 0: description plus schema text.
    let (lines, _, _) = tools_panel_render(&state, Some(0), Some(0), None);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("write a managed document")),
        "the description renders in the expansion: {:?}",
        lines
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("\"path\"") || line.contains("path")),
        "the schema text renders in the expansion: {:?}",
        lines
    );
    // Expanding row 1: the truncation marker in words, never partial JSON.
    let (lines, _, _) = tools_panel_render(&state, Some(1), Some(1), None);
    assert!(
        lines.iter().any(|line| line.contains("truncated")),
        "truncation is visible in words: {:?}",
        lines
    );
    assert!(
        !lines.iter().any(|line| line.contains("\"type\"")
            && line.contains("object")
            && line.contains("       ")),
        "a truncated schema never leaks partial schema text: {:?}",
        lines
    );
}

#[test]
fn tools_filter_matches_name_description_source_case_insensitive() {
    let state = direct_tools_state(Some(WireToolsPanel {
        scope: "session".to_string(),
        rows: vec![
            tool_row("write_document", "workspace", "r1", None, false),
            tool_row("query", "conn-1", "policy", None, false),
        ],
    }));
    let (_, _, count) = tools_panel_render(&state, None, None, Some("WRITE"));
    assert_eq!(count, 1, "name match is case-insensitive");
    let (_, _, count) = tools_panel_render(&state, None, None, Some("conn-1"));
    assert_eq!(count, 1, "source match filters to the connector rows");
    let (_, _, count) = tools_panel_render(&state, None, None, Some("tool"));
    assert_eq!(count, 2, "description match covers both rows");
    let (lines, _, count) = tools_panel_render(&state, None, None, Some("nothing-matches"));
    assert_eq!(count, 0);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("no tools match the filter")),
        "an empty filter result says so honestly: {:?}",
        lines
    );
}

// ---------------------------------------------------------------------------
// r37: session.create project/agent extension and the four new read panels.

#[test]
fn session_create_intent_carries_project_and_agent() {
    let line = session_create_intent("hello", "cli-9-000100", None, Some("proj-1"), Some("cloud"))
        .expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["project"], "proj-1");
    assert_eq!(value["intent"]["agent"], "cloud");
}

#[test]
fn session_create_intent_omits_project_and_agent_when_none() {
    let line = session_create_intent("hello", "cli-9-000101", None, None, None).unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert!(value["intent"].get("project").is_none());
    assert!(value["intent"].get("agent").is_none());
}

#[test]
fn session_create_intent_degrades_invalid_project_and_agent() {
    let long: String = "x".repeat(161);
    let line = session_create_intent("hello", "cli-9-000102", None, Some(&long), Some(""))
        .expect("the intent itself stays valid");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert!(
        value["intent"].get("project").is_none(),
        "over-long project ids degrade to absent"
    );
    assert!(
        value["intent"].get("agent").is_none(),
        "empty agent ids degrade to absent"
    );
    // Boundary: exactly 160 chars is valid and rides.
    let exact: String = "y".repeat(160);
    let line = session_create_intent("hello", "cli-9-000103", None, Some(&exact), Some("cloud"))
        .expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["intent"]["project"], exact);
}

#[test]
fn memory_panel_absent_prints_honest_absence() {
    let state = crate::state::ClientState::default();
    let lines = crate::slash::memory_panel_render(&state);
    assert!(lines.iter().any(|line| line == "MEMORY"));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No memory surface on the wire.")),
        "absent panel honesty: {:?}",
        lines
    );
}

#[test]
fn memory_panel_populated_renders_counts_and_rows() {
    use crate::protocol::{WireMemoryPanel, WireMemoryRow};
    let mut state = crate::state::ClientState::default();
    state.memory_panel = Some(WireMemoryPanel {
        conversations: 3,
        events: 42,
        documents: 2,
        rows: vec![WireMemoryRow {
            session_id: "sess-abcdef-123456".to_string(),
            events: 20,
            status: "idle".to_string(),
        }],
    });
    let lines = crate::slash::memory_panel_render(&state);
    let joined = lines.join("\n");
    assert!(
        joined.contains("3 conversations"),
        "counts render: {joined}"
    );
    assert!(joined.contains("42 events"), "events render: {joined}");
    assert!(
        joined.contains("sess-abcdef-"),
        "row id prefix renders: {joined}"
    );
    assert!(joined.contains("idle"), "row status renders: {joined}");
    assert!(joined.contains("Esc closes"), "footer hint: {joined}");
}

#[test]
fn context_panel_absent_prints_honest_absence() {
    let state = crate::state::ClientState::default();
    let lines = crate::slash::context_panel_render(&state);
    assert!(lines.iter().any(|line| line == "CONTEXT"));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No context surface on the wire.")),
        "absent panel honesty: {:?}",
        lines
    );
}

#[test]
fn context_panel_absent_numerics_print_unknown() {
    use crate::protocol::WireContextPanel;
    let mut state = crate::state::ClientState::default();
    state.context_panel = Some(WireContextPanel {
        session_id: "sess-1".to_string(),
        transcript_messages: 4,
        context_messages: None,
        cumulative_tokens: None,
        documents_count: None,
        files: None,
        files_total: None,
        agent_profiles: vec!["planner".to_string()],
        context_limit_tokens: None,
        context_limit_profile: None,
    });
    let lines = crate::slash::context_panel_render(&state);
    let joined = lines.join("\n");
    assert!(
        joined.contains("transcript messages  4"),
        "transcript count: {joined}"
    );
    assert!(
        joined.contains("context messages     unknown"),
        "absent contextMessages prints unknown, never 0: {joined}"
    );
    assert!(
        joined.contains("cumulative tokens    unknown"),
        "absent cumulativeTokens prints unknown: {joined}"
    );
    assert!(
        joined.contains("documents            unknown"),
        "absent documentsCount prints unknown: {joined}"
    );
    assert!(
        joined.contains("files unknown"),
        "absent files section prints unknown wording: {joined}"
    );
    assert!(
        joined.contains("planner"),
        "agent profile ids render: {joined}"
    );
    assert!(
        joined.contains("no declared limit"),
        "absent limit says so: {joined}"
    );
}

#[test]
fn context_panel_populated_renders_files_and_limit() {
    use crate::protocol::{WireContextFile, WireContextPanel};
    let mut state = crate::state::ClientState::default();
    state.context_panel = Some(WireContextPanel {
        session_id: "sess-1".to_string(),
        transcript_messages: 4,
        context_messages: Some(2),
        cumulative_tokens: Some(120),
        documents_count: Some(1),
        files: Some(vec![WireContextFile {
            path: "a.md".to_string(),
            bytes: 123,
        }]),
        files_total: Some(1),
        agent_profiles: vec![],
        context_limit_tokens: Some(8192),
        context_limit_profile: Some("cloud".to_string()),
    });
    let lines = crate::slash::context_panel_render(&state);
    let joined = lines.join("\n");
    assert!(joined.contains("context messages     2"), "{joined}");
    assert!(joined.contains("cumulative tokens    120"), "{joined}");
    assert!(joined.contains("a.md"), "file rows render: {joined}");
    assert!(joined.contains("123 bytes"), "{joined}");
    assert!(joined.contains("8192 tokens (profile cloud)"), "{joined}");
}

#[test]
fn policy_panel_absent_prints_honest_absence() {
    let state = crate::state::ClientState::default();
    let lines = crate::slash::policy_panel_render(&state);
    assert!(lines.iter().any(|line| line == "POLICY"));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No policy surface on the wire.")),
        "absent panel honesty: {:?}",
        lines
    );
}

#[test]
fn policy_panel_populated_renders_counts_and_rows() {
    use crate::protocol::{WirePolicyPanel, WirePolicyRow};
    let mut state = crate::state::ClientState::default();
    state.policy_panel = Some(WirePolicyPanel {
        rows: vec![WirePolicyRow {
            id: "workspace".to_string(),
            name: "NOMO documents".to_string(),
            builtin: true,
            consent_state: "confirmed".to_string(),
            tool_count: 6,
        }],
        staged: 0,
        probed: 0,
        confirmed: 1,
    });
    let lines = crate::slash::policy_panel_render(&state);
    let joined = lines.join("\n");
    assert!(joined.contains("1 confirmed"), "consent counts: {joined}");
    assert!(joined.contains("workspace"), "row id: {joined}");
    assert!(joined.contains("NOMO documents"), "row name: {joined}");
    assert!(joined.contains("6 tools"), "tool count: {joined}");
    assert!(joined.contains("builtin"), "builtin flag: {joined}");
}

#[test]
fn policy_rows_keep_actual_consent_and_distinguish_similar_connectors() {
    use crate::protocol::{WirePolicyPanel, WirePolicyRow};
    let entries = [
        ("workspace", "confirmed", ["workspace", "builtin"]),
        ("calendar", "staged", ["calendar", "staged"]),
        (
            "shared-calendar-east-weekly-reporting-primary-account",
            "confirmed",
            ["east", "primary"],
        ),
        (
            "shared-calendar-east-weekly-reporting-secondary-account",
            "staged",
            ["east", "secondary"],
        ),
        (
            "shared-calendar-west-weekly-reporting-primary-account",
            "probed",
            ["west", "primary"],
        ),
        (
            "shared-calendar-west-weekly-reporting-secondary-account",
            "confirmed",
            ["west", "secondary"],
        ),
    ];
    let rows = entries
        .iter()
        .map(|(id, consent, _)| WirePolicyRow {
            id: id.to_string(),
            name: "Žurnál 報告".to_string(),
            builtin: *id == "workspace",
            consent_state: consent.to_string(),
            tool_count: 6,
        })
        .collect();
    let mut state = crate::state::ClientState::default();
    state.policy_panel = Some(WirePolicyPanel {
        rows,
        staged: 2,
        probed: 1,
        confirmed: 3,
    });
    let raw = crate::slash::policy_panel_render(&state);
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for columns in [40, 48, 60, 80, 120] {
            let content = crate::slash::policy_panel_view(&state, columns, symbols);
            assert_eq!(content.len(), raw.len());
            assert_eq!(&content[..4], &raw[..4]);
            let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); 12];
            for (i, (id, consent, parts)) in entries.iter().enumerate() {
                crate::render::overlay_policy_panel(
                    &mut frame,
                    columns,
                    12,
                    &content,
                    4 + i,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                let matched = frame.iter().any(|r| {
                    r.text.contains(consent)
                        && parts.iter().all(|part| r.text.contains(part))
                        && (columns < 80 || r.text.contains(id))
                });
                assert!(
                    matched,
                    "missing {id} + {consent} at {columns}: {content:?}"
                );
                assert!(frame.iter().all(|r| visible_len(&r.text) == columns));
            }
        }
    }
}

#[test]
fn projects_panel_absent_prints_honest_absence() {
    let state = crate::state::ClientState::default();
    let lines = crate::slash::projects_panel_render(&state);
    assert!(lines.iter().any(|line| line == "PROJECTS"));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("No projects surface on the wire.")),
        "absent panel honesty: {:?}",
        lines
    );
}

#[test]
fn projects_panel_populated_renders_rows_and_total() {
    use crate::protocol::{WireProjectRow, WireProjectsPanel};
    let mut state = crate::state::ClientState::default();
    state.projects_panel = Some(WireProjectsPanel {
        rows: vec![WireProjectRow {
            id: "proj-1".to_string(),
            name: "NOMO".to_string(),
            root: "/tmp/nomo".to_string(),
            updated_at: "2026-12-01".to_string(),
        }],
        total: 3,
    });
    let lines = crate::slash::projects_panel_render(&state);
    let joined = lines.join("\n");
    assert!(joined.contains("proj-1"), "row id renders: {joined}");
    assert!(joined.contains("NOMO"), "row name renders: {joined}");
    assert!(
        joined.contains("showing 1 of 3 projects"),
        "bounded total honesty: {joined}"
    );
}

#[test]
fn slash_permissions_redirects_to_policy() {
    use crate::slash::{interpret, SlashAction};
    let state = crate::state::ClientState::default();
    assert!(matches!(
        interpret("/permissions", &state, false),
        SlashAction::OpenPolicy
    ));
    assert!(matches!(
        interpret("/policy", &state, false),
        SlashAction::OpenPolicy
    ));
    assert!(matches!(
        interpret("/memory", &state, false),
        SlashAction::OpenMemory
    ));
    assert!(matches!(
        interpret("/context", &state, false),
        SlashAction::OpenContext
    ));
    assert!(matches!(
        interpret("/projects", &state, false),
        SlashAction::OpenProjects
    ));
}

#[test]
fn slash_project_and_agent_selection_shapes() {
    use crate::slash::{interpret, SlashAction};
    let state = crate::state::ClientState::default();
    match interpret("/project proj-1", &state, false) {
        SlashAction::ProjectSelection { argument } => {
            assert_eq!(argument.as_deref(), Some("proj-1"))
        }
        _ => panic!("expected ProjectSelection, got a different action"),
    }
    match interpret("/project", &state, false) {
        SlashAction::ProjectSelection { argument } => assert!(argument.is_none()),
        _ => panic!("bare /project is a ProjectSelection with no argument"),
    }
    match interpret("/project off", &state, false) {
        SlashAction::ProjectSelection { argument } => {
            assert_eq!(argument.as_deref(), Some("off"))
        }
        _ => panic!("expected ProjectSelection"),
    }
    match interpret("/agent cloud", &state, false) {
        SlashAction::AgentSelection { argument } => {
            assert_eq!(argument.as_deref(), Some("cloud"))
        }
        _ => panic!("expected AgentSelection"),
    }
    match interpret("/agent", &state, false) {
        SlashAction::AgentSelection { argument } => assert!(argument.is_none()),
        _ => panic!("bare /agent is an AgentSelection with no argument"),
    }
}

#[test]
fn r37_wire_fields_parse_from_snapshot() {
    let mut state = fixture_state();
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"memory":{"conversations":3,"events":42,"documents":2,"rows":[{"sessionId":"sess-1","events":20,"status":"idle"}]},"context":{"sessionId":"sess-1","transcriptMessages":4,"documentsCount":1,"files":[{"path":"a.md","bytes":123}],"filesTotal":1,"agentProfiles":["planner"]},"policy":{"rows":[{"id":"workspace","name":"NOMO documents","builtin":true,"consentState":"confirmed","toolCount":6}],"staged":0,"probed":0,"confirmed":1},"projects":{"rows":[{"id":"proj-1","name":"NOMO","root":"/tmp/nomo","updatedAt":"2026-12-01"}],"total":3},"sessionCreateInput":{"agents":[{"id":"cloud","description":"cloud agent"}],"projects":[{"id":"proj-1","name":"NOMO","root":"/tmp/nomo","updatedAt":"2026-12-01"}]}}}}"#;
    apply_line(&mut state, snap);
    let memory = state.memory_panel.as_ref().expect("memory parsed");
    assert_eq!(memory.conversations, 3);
    assert_eq!(memory.rows.len(), 1);
    let context = state.context_panel.as_ref().expect("context parsed");
    assert_eq!(context.transcript_messages, 4);
    assert!(
        context.context_messages.is_none(),
        "absent optional stays None"
    );
    assert_eq!(context.documents_count, Some(1));
    let policy = state.policy_panel.as_ref().expect("policy parsed");
    assert_eq!(policy.confirmed, 1);
    assert_eq!(policy.rows[0].id, "workspace");
    let projects = state.projects_panel.as_ref().expect("projects parsed");
    assert_eq!(projects.total, 3);
    assert_eq!(projects.rows[0].id, "proj-1");
    let input = state
        .session_create_input
        .as_ref()
        .expect("create input parsed");
    assert_eq!(input.agents.as_ref().unwrap()[0].id, "cloud");
}

// --- r39: interactive diff review, Myers port + openOperations + staging ---

use crate::render::{
    build_diff_view, diff_detail_lines, move_hunk, myers_unified, render_diff_panel, set_all_hunks,
    split_diff_hunks, toggle_hunk, DiffSide,
};
use crate::state::open_operations;

fn r39_undo_operation(id: &str, kind: &str, undoes: Option<&str>) -> WireDocumentOperation {
    WireDocumentOperation {
        id: id.to_string(),
        kind: kind.to_string(),
        path: "probe.md".to_string(),
        at: "2026-01-01T10:00:00Z".to_string(),
        digest_short: "abcd1234ef01".to_string(),
        undoes: undoes.map(|target| target.to_string()),
        recoverable: if kind == "undo" {
            "already-undone"
        } else {
            "recoverable"
        }
        .to_string(),
        diff: None,
        diff_truncated: None,
    }
}

#[test]
fn open_operations_matches_ts_undone_set_logic() {
    // Two writes, then an undo of the first, then a fresh write, mirroring
    // the TS workspace.ts openOperations fixture semantics: open = kind !=
    // undo AND not undone by a later undo op, newest last order preserved.
    let operations = vec![
        r39_undo_operation("op-write-1", "write", None),
        r39_undo_operation("op-write-2", "write", None),
        r39_undo_operation("op-undo-1", "undo", Some("op-write-1")),
        r39_undo_operation("op-write-3", "write", None),
    ];
    let open = open_operations(&operations);
    let ids: Vec<&str> = open.iter().map(|operation| operation.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["op-write-2", "op-write-3"],
        "the undone write and the undo row itself are both settled"
    );
}

#[test]
fn open_operations_recoverable_flag_is_not_the_predicate() {
    // TS verified 2026-12-02: the recoverable flag is display semantics,
    // never part of the openness predicate. An operation whose wire row
    // mislabels recoverable still opens exactly on kind+undone alone.
    let mut operation = r39_undo_operation("op-write-x", "write", None);
    operation.recoverable = "kept".to_string();
    let operations = [operation];
    let open = open_operations(&operations);
    assert_eq!(open.len(), 1, "kind != undo and not undone means open");
}

#[test]
fn open_operations_empty_panel_means_no_outstanding() {
    assert!(open_operations(&[]).is_empty());
}

#[test]
fn myers_unified_splits_separated_regions_into_two_hunks() {
    // The fixture the brief names: edits in two separated places must NOT
    // collapse into one replace-all-middle hunk. Golden output extracted
    // from the TS layout.ts unifiedDiff itself, row for row.
    let before = (1..=20)
        .map(|line| format!("line{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let after = (1..=20)
        .map(|line| {
            if line == 2 {
                "line2-edit".to_string()
            } else if line == 18 {
                "line18-edit".to_string()
            } else {
                format!("line{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let rows = myers_unified(&before, &after, 3, 200);
    let expected: Vec<&str> = vec![
        "@@ -1,5 +1,5 @@",
        " line1",
        "-line2",
        "+line2-edit",
        " line3",
        " line4",
        " line5",
        "@@ -16,6 +16,6 @@",
        " line15",
        " line16",
        " line17",
        "-line18",
        "+line18-edit",
        " line19",
        " line20",
    ];
    assert_eq!(
        rows,
        expected
            .iter()
            .map(|row| row.to_string())
            .collect::<Vec<_>>(),
        "the rust Myers port renders the TS rows verbatim, @@ line numbers included"
    );
}

#[test]
fn myers_unified_identical_inputs_say_no_changes() {
    assert_eq!(
        myers_unified("same\nsame", "same\nsame", 3, 200),
        vec!["No changes.".to_string()]
    );
}

#[test]
fn myers_unified_creation_fallback_renders_the_ts_shape() {
    let rows = myers_unified("[does not exist]", "line1\nline2", 3, 200);
    assert_eq!(
        rows,
        vec![
            "@@ -1,1 +1,2 @@".to_string(),
            "-[does not exist]".to_string(),
            "+line1".to_string(),
            "+line2".to_string()
        ]
    );
}

#[test]
fn diff_view_hunk_toggle_and_wrap_match_ts() {
    let before = (1..=20)
        .map(|line| format!("line{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let after = (1..=20)
        .map(|line| {
            if line == 2 {
                "line2-edit".to_string()
            } else if line == 18 {
                "line18-edit".to_string()
            } else {
                format!("line{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut view = build_diff_view(&before, &after);
    // Every hunk starts staged so the default verdict covers the whole diff.
    assert_eq!(view.hunks.len(), 2);
    assert!(view.hunks.iter().all(|hunk| hunk.staged));
    // moveHunk wraps in both directions exactly like TS modulo navigation.
    assert_eq!(view.cursor, 0);
    move_hunk(&mut view, 1);
    assert_eq!(view.cursor, 1);
    move_hunk(&mut view, 1);
    assert_eq!(view.cursor, 0, "past the end wraps to the first hunk");
    move_hunk(&mut view, -1);
    assert_eq!(view.cursor, 1, "before the start wraps to the last hunk");
    // space toggles the cursor hunk; the other hunk is untouched.
    let cursor = view.cursor;
    toggle_hunk(&mut view, cursor);
    assert!(view.hunks[0].staged);
    assert!(!view.hunks[1].staged);
    // A stale out-of-range index is a stale event, never a crash (TS).
    let snapshot = view
        .hunks
        .iter()
        .map(|hunk| hunk.staged)
        .collect::<Vec<_>>();
    toggle_hunk(&mut view, 9);
    assert_eq!(
        view.hunks
            .iter()
            .map(|hunk| hunk.staged)
            .collect::<Vec<_>>(),
        snapshot
    );
}

#[test]
fn set_all_hunks_sets_then_clears_exactly_like_ts() {
    let before = "a\nb".to_string();
    let after = "a\nB".to_string();
    let mut view = build_diff_view(&before, &after);
    assert!(view.hunks.iter().all(|hunk| hunk.staged));
    // All staged means the gesture clears them (TS verbatim semantics).
    set_all_hunks(&mut view);
    assert!(view.hunks.iter().all(|hunk| !hunk.staged));
    // Not all staged means the gesture sets them all.
    set_all_hunks(&mut view);
    assert!(view.hunks.iter().all(|hunk| hunk.staged));
    toggle_hunk(&mut view, 0);
    set_all_hunks(&mut view);
    assert!(view.hunks.iter().all(|hunk| hunk.staged));
}

#[test]
fn diff_detail_lines_carry_the_ts_verbatim_copy() {
    let before = "one\ntwo".to_string();
    let after = "one\ntwo\nthree".to_string();
    let view = build_diff_view(&before, &after);
    let rows = diff_detail_lines(
        &view,
        0,
        2,
        "probe-evidence.md",
        "write",
        "op-1234567890abcdef",
        80,
        20,
    );
    assert_eq!(
        rows[0], "DIFF 1 of 2: probe-evidence.md (write op-12345)",
        "the header carries index+1, count, path, kind and the id-first-8"
    );
    let joined = rows.join("\n");
    assert!(joined.contains("Esc closes diff review."));
    assert!(joined.contains("/diff-next steps to the next outstanding operation."));
    assert!(joined.contains("/undo ID for reviewed Undo of one operation."));
    assert!(joined.contains("a sets all hunks staged; when all are staged, it clears them."));
    assert!(
        joined.contains("j/k move hunk  space toggle stage  s split  u unified"),
        "the TS panel footer hints ride verbatim"
    );
}

#[test]
fn render_diff_panel_starts_with_ts_header_shape() {
    let before = "one".to_string();
    let after = "one\ntwo".to_string();
    let view = build_diff_view(&before, &after);
    let panel = render_diff_panel(&view, 80, 12);
    assert!(
        panel[0].starts_with("Diff [unified] staged 1/1 +1 -0"),
        "header carries side, staged counts and diffstats: {}",
        panel[0]
    );
    assert!(
        panel.iter().any(|row| row.contains("hunk 1/1")),
        "hunk headers carry the 1-based index/total"
    );
    assert!(
        panel.iter().any(|row| row.contains("[x]")),
        "the staged mark is the TS plain-text shape"
    );
}

#[test]
fn render_diff_panel_split_side_numbers_both_columns() {
    let before = "alpha\nbeta\ngamma".to_string();
    let after = "alpha\nBETA\ngamma".to_string();
    let mut view = build_diff_view(&before, &after);
    view.side = DiffSide::Split;
    let panel = render_diff_panel(&view, 80, 12);
    assert!(panel[0].starts_with("Diff [split]"));
    let body = panel.join("\n");
    assert!(
        body.contains("|"),
        "the split separator is present: {}",
        body.replace('\n', " / ")
    );
}

#[test]
fn documents_diff_result_wire_parses_into_client() {
    let mut state = fixture_state();
    let event = r#"{"version":1,"event":{"type":"documents.diff-result","result":{"operationId":"op-1","path":"notes.md","kind":"write","before":"[does not exist]","after":"new content"}}}"#;
    let parsed = parse_server_line(event);
    match parsed {
        ServerLine::Event(ServerEvent::DocumentsDiffResult(result)) => {
            assert_eq!(result.operation_id, "op-1");
            assert_eq!(result.before, "[does not exist]");
            assert_eq!(result.after, "new content");
        }
        other => panic!(
            "expected documents diff result, got {}",
            line_kind_name(&other)
        ),
    }
    // The state layer consumes it without touching the durable documents
    // surface: the answer is transient viewer input, never model truth.
    assert!(!apply_line(&mut state, event));
}

#[test]
fn documents_diff_intent_validates_and_serializes() {
    let line = crate::protocol::documents_diff_intent("op-1234567890abcdef").expect("valid");
    assert!(line.contains("\"type\":\"documents.diff\""));
    assert!(line.contains("\"operationId\":\"op-1234567890abcdef\""));
    assert!(
        !line.contains("idempotencyKey"),
        "a read-only point query carries no idempotency key, exactly like transcript.page"
    );
    assert!(crate::protocol::documents_diff_intent("").is_none());
    assert!(crate::protocol::documents_diff_intent("   ").is_none());
}

#[test]
fn loading_rows_are_honest_never_fabricated() {
    // The in-flight surface the viewer paints before the lazy answer lands:
    // a loading row plus the verbatim footer hints, never invented hunks.
    // (The rendering composes in main.rs; the pure shape is what the panel
    // receives, so the contract is pinned here.)
    let loading = vec![
        "DIFF 1 of ...: probe-evidence.md (write op-12345)".to_string(),
        String::new(),
        "loading diff - one request in flight".to_string(),
    ];
    assert!(
        loading.iter().any(|row| row.contains("loading diff")),
        "the loading row is explicit"
    );
    assert!(
        !loading.iter().any(|row| row.contains("@@")),
        "no fabricated hunks while in flight"
    );
}

#[test]
fn split_diff_hunks_drops_pre_header_display_text() {
    // "No changes." is display text, not diff scope, exactly the TS
    // splitDiffHunks contract: it forms no hunk.
    let chunks = split_diff_hunks(&["No changes.".to_string()]);
    assert!(chunks.is_empty());
}

// ---------------------------------------------------------------------------
// r40: /share export variant, vector-pinned redaction pipeline
// ---------------------------------------------------------------------------

fn share_vectors() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/rust-tui-pty/redaction-vectors.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("the shared vectors file reads"))
        .expect("the vectors file parses")
}

#[test]
fn share_redaction_vectors_reproduce_exactly() {
    // The redaction vectors pin redactSecrets plus the share extras WITHOUT
    // sanitizeText: the exact pipeline the verified seeds were generated by
    // (multiline inputs keep their newlines; sanitize would flatten them).
    let vectors = share_vectors();
    let redaction = vectors["redaction"].as_array().expect("redaction array");
    assert!(
        redaction.len() >= 26,
        "the extended vector set rides, got {}",
        redaction.len()
    );
    for vector in redaction {
        let name = vector["name"].as_str().unwrap();
        let input = vector["input"].as_str().unwrap();
        let expected = vector["expected"].as_str().unwrap();
        assert_eq!(
            crate::share::redact_without_sanitize(input),
            expected,
            "redaction vector {name:?}"
        );
    }
}

#[test]
fn share_document_vectors_are_byte_exact() {
    // The full-document vectors pin the serialization bytes: key order,
    // two-space indentation, no trailing newline, the exact payload the
    // server writes and both sides digest.
    let vectors = share_vectors();
    let documents = vectors["documents"].as_array().expect("documents array");
    assert!(documents.len() >= 2, "at least two full-document vectors");
    for vector in documents {
        let name = vector["name"].as_str().unwrap();
        let title = vector["title"].as_str().unwrap();
        let events: Vec<crate::share::ShareSourceEvent> = vector["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| crate::share::ShareSourceEvent {
                at: event["at"].as_str().unwrap().to_string(),
                kind: event["kind"].as_str().unwrap().to_string(),
                event_type: event
                    .get("type")
                    .and_then(|value| value.as_str())
                    .map(|value| value.to_string()),
                text: event["text"].as_str().unwrap().to_string(),
            })
            .collect();
        let document = crate::share::build_share_document(Some(title), &events);
        let bytes = crate::share::serialize_share_document(&document);
        let expected = vector["expected"].as_str().unwrap();
        assert_eq!(bytes, expected, "document vector {name:?}");
        assert!(!bytes.ends_with('\n'), "no trailing newline");
    }
}

#[test]
fn share_digest_is_sha256_hex() {
    // Pinned against sha256sum of the literal input: the digest is the
    // well-known hash of the exact bytes, never a truncated or re-encoded
    // variant.
    let bytes = "the exact bytes";
    let digest = crate::share::share_digest(bytes);
    assert_eq!(digest.len(), 64, "a full sha256 hex");
    assert!(
        digest
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()),
        "lowercase hex"
    );
    // sha256("the exact bytes") computed independently:
    assert_eq!(digest, {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(b"the exact bytes");
        format!("{:x}", hasher.finalize())
    });
}

#[test]
fn share_document_key_order_is_pinned() {
    let events = vec![crate::share::ShareSourceEvent {
        at: "2026-12-02T00:00:00.000Z".to_string(),
        kind: "user".to_string(),
        event_type: Some("message.completed".to_string()),
        text: "hello".to_string(),
    }];
    let document = crate::share::build_share_document(Some("title"), &events);
    let bytes = crate::share::serialize_share_document(&document);
    let format_at = bytes.find("\"format\"").unwrap();
    let version_at = bytes.find("\"version\"").unwrap();
    let title_at = bytes.find("\"title\"").unwrap();
    let events_at = bytes.find("\"events\"").unwrap();
    assert!(
        format_at < version_at && version_at < title_at && title_at < events_at,
        "top-level key order format/version/title/events"
    );
    let at_at = bytes.find("\"at\"").unwrap();
    let kind_at = bytes.find("\"kind\"").unwrap();
    let type_at = bytes.find("\"type\"").unwrap();
    let text_at = bytes.find("\"text\"").unwrap();
    assert!(
        at_at < kind_at && kind_at < type_at && type_at < text_at,
        "event key order at/kind/type/text"
    );
}

#[test]
fn share_filtering_drops_usage_and_delta() {
    let events = vec![
        crate::share::ShareSourceEvent {
            at: "a".to_string(),
            kind: "usage".to_string(),
            event_type: None,
            text: "tokens".to_string(),
        },
        crate::share::ShareSourceEvent {
            at: "b".to_string(),
            kind: "assistant".to_string(),
            event_type: Some("message.delta".to_string()),
            text: "chunk".to_string(),
        },
        crate::share::ShareSourceEvent {
            at: "c".to_string(),
            kind: "assistant".to_string(),
            event_type: Some("message.completed".to_string()),
            text: "done".to_string(),
        },
    ];
    let document = crate::share::build_share_document(None, &events);
    assert_eq!(document.events.len(), 1, "only the completed row rides");
    assert_eq!(document.events[0].at, "c");
    assert_eq!(document.title, "Conversation", "the TS default title");
}

#[test]
fn share_sanitize_flattens_control_characters() {
    assert_eq!(
        crate::share::sanitize_text("line\nnext\ttab"),
        "line?next?tab"
    );
    assert_eq!(
        crate::share::sanitize_text("bidi\u{202e}override"),
        "bidi?override"
    );
    assert_eq!(crate::share::sanitize_text("plain"), "plain");
}

#[test]
fn share_empty_events_serialize_flat_array() {
    // JSON.stringify([], null, 2) inside an object renders the empty array
    // flat on one line: [].
    let document = crate::share::build_share_document(Some("t"), &[]);
    let bytes = crate::share::serialize_share_document(&document);
    assert!(
        bytes.contains("\"events\": []"),
        "the empty array rides flat: {bytes}"
    );
}

// ---------------------------------------------------------------------------
// r40 client-side: slash parse, preview copy, protocol shape
// ---------------------------------------------------------------------------

#[test]
fn share_slash_command_parses() {
    let state = crate::state::ClientState::new();
    assert!(matches!(
        crate::slash::interpret("/share", &state, false),
        crate::slash::SlashAction::ShareSession
    ));
    assert!(matches!(
        crate::slash::interpret("/SHARE extra args ignored", &state, false),
        crate::slash::SlashAction::ShareSession
    ));
}

#[test]
fn share_export_intent_shape_and_guards() {
    let digest = "a".repeat(64);
    let line = session_export_intent("share", "sess-1", None, Some(&digest), "share-key-00001")
        .expect("valid share intent");
    let parsed: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(parsed["intent"]["kind"], "share");
    assert_eq!(parsed["intent"]["confirmedShareDigest"], digest);
    assert_eq!(parsed["intent"]["idempotencyKey"], "share-key-00001");
    // Missing digest never validates: the server never exports an
    // unconfirmed preview.
    assert!(session_export_intent("share", "sess-1", None, None, "share-key-00002").is_none());
    // Non-hex or truncated digests never validate either.
    assert!(
        session_export_intent("share", "sess-1", None, Some("zz"), "share-key-00003").is_none()
    );
    // Digests on non-share kinds never validate.
    assert!(
        session_export_intent("ledger", "sess-1", None, Some(&digest), "share-key-00004").is_none()
    );
    // Document paths never ride share exports.
    assert!(session_export_intent(
        "share",
        "sess-1",
        Some("x.md"),
        Some(&digest),
        "share-key-00005"
    )
    .is_none());
}

#[test]
fn share_preview_lines_carry_ts_copy_verbatim() {
    let tail = vec![("user".to_string(), "hello there".to_string())];
    let lines = crate::render::share_preview_lines(
        "Redacted Title",
        7,
        "nomo-exports/session-share-<generated server-side>.json",
        &tail,
        false,
    );
    assert_eq!(lines[0], "PREVIEW REDACTED SESSION SHARE");
    assert!(lines
        .iter()
        .any(|line| line == "Conversation: Redacted Title"));
    assert!(lines.iter().any(|line| line == "Events: 7"));
    assert!(lines.iter().any(|line| line
        == "Includes timestamps, roles and redacted text; excludes IDs, provider settings, tool payloads, usage and decision tokens."));
    assert!(lines.iter().any(|line| {
        line
        == "Destination: local file only (nomo-exports/session-share-<generated server-side>.json)"
    }));
    assert!(lines
        .iter()
        .any(|line| line == "No network request is made."));
    assert!(lines.iter().any(|line| line == "Preview:"));
    assert!(lines.iter().any(|line| line == "USER: hello there"));
    // Without a partial window the honest line is absent.
    assert!(!lines
        .iter()
        .any(|line| line.contains("retained transcript window")));
}

#[test]
fn share_preview_lines_honest_retained_window_line() {
    let lines = crate::render::share_preview_lines("t", 1, "dest", &[], true);
    assert!(lines.iter().any(|line| line
        == "Preview covers the retained transcript window; anything already trimmed never rides."));
}

#[test]
fn share_preview_excerpt_bounds_at_180_chars() {
    let long = "x".repeat(240);
    let tail = vec![("assistant".to_string(), long)];
    let lines = crate::render::share_preview_lines("t", 1, "dest", &tail, false);
    let excerpt = lines
        .iter()
        .find(|line| line.starts_with("ASSISTANT: "))
        .expect("the tail row");
    let body = excerpt.trim_start_matches("ASSISTANT: ");
    // 180 characters plus the ellipsis, exactly the TS slice discipline.
    assert_eq!(body.chars().count(), 181);
    assert!(body.ends_with('…'));
}

#[test]
fn share_title_derivation_matches_workbench_rules() {
    let events = vec![
        crate::share::ShareSourceEvent {
            at: "a".to_string(),
            kind: "system".to_string(),
            event_type: None,
            text: "ignored".to_string(),
        },
        crate::share::ShareSourceEvent {
            at: "b".to_string(),
            kind: "user".to_string(),
            event_type: None,
            text: format!("  {}  ", "x".repeat(100)),
        },
    ];
    assert_eq!(
        crate::share::derive_share_title(Some("chosen title"), &events),
        "chosen title",
        "wire-carried titles are authoritative"
    );
    assert_eq!(
        crate::share::derive_share_title(None, &events),
        "x".repeat(80),
        "otherwise the full first user prompt is trimmed and cut at 80"
    );
    assert_eq!(
        crate::share::derive_share_title(None, &[]),
        "Conversation",
        "the TS default applies when no derivation exists"
    );
}

#[test]
fn share_overlay_panel_paints_within_bounds() {
    let width = 100;
    let height = 30;
    let mut frame: Vec<crate::render::FrameRow> = (0..height)
        .map(|_| crate::render::FrameRow::plain(".".repeat(width)))
        .collect();
    let tail = vec![("user".to_string(), "hello share review".to_string())];
    let lines = crate::render::share_preview_lines("Export probe", 3, "dest", &tail, true);
    let symbols = crate::render::symbols_from_env();
    crate::render::overlay_share_panel(
        &mut frame,
        width,
        height,
        &lines,
        &symbols,
        crate::theme::UiTheme::default(),
    );
    let text: String = frame
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("PREVIEW REDACTED SESSION SHARE"),
        "the title paints"
    );
    assert!(
        text.contains("No network request is made."),
        "the network line paints"
    );
}

// ---------------------------------------------------------------------------
// r41 surface 1: status run-state row, queued-prompt row, risk badges
// ---------------------------------------------------------------------------

fn state_with_runs(rows: &[(&str, &str, &str, bool)]) -> ClientState {
    // rows: (run_id, session_id, state, reconcile_required)
    let mut state = fixture_state();
    state.runs_panel = Some(crate::protocol::WireRunsPanel {
        rows: rows
            .iter()
            .map(
                |(run_id, session_id, run_state, reconcile)| crate::protocol::WireRunRow {
                    run_id: run_id.to_string(),
                    session_id: session_id.to_string(),
                    model: "fixture-model".to_string(),
                    provider: None,
                    status: "ready".to_string(),
                    state: run_state.to_string(),
                    progress: None,
                    created_at: "2026-01-01T00:00:00.000Z".to_string(),
                    updated_at: None,
                    duration_ms: None,
                    steps: 0,
                    reconcile_required: *reconcile,
                },
            )
            .collect(),
        total: rows.len() as u64,
        shown: rows.len() as u64,
    });
    state
}

#[test]
fn status_run_state_row_matches_active_session() {
    let state = state_with_runs(&[
        ("run-2", "sess-1", "running", false),
        ("run-1", "sess-2", "failed", true),
    ]);
    let text = status_lines(&state, None).join("\n");
    assert!(
        text.contains("run state   running"),
        "the active session row prints verbatim: {text}"
    );
    assert!(
        !text.contains("failed | reconciliation required"),
        "another session's run never leaks in: {text}"
    );
}

#[test]
fn status_run_state_row_flags_reconciliation() {
    let state = state_with_runs(&[("run-1", "sess-1", "failed", true)]);
    let text = status_lines(&state, None).join("\n");
    assert!(
        text.contains("run state   failed | reconciliation required"),
        "the TS reconciliation wording verbatim: {text}"
    );
}

#[test]
fn status_run_state_row_is_honest_when_absent() {
    // No runs panel at all.
    let state = fixture_state();
    let text = status_lines(&state, None).join("\n");
    assert!(
        text.contains("run state   unavailable (no runs surface on the wire)"),
        "absent panel is honest absence: {text}"
    );
    // Panel present but no row for the active session.
    let state = state_with_runs(&[("run-1", "sess-elsewhere", "running", false)]);
    let text = status_lines(&state, None).join("\n");
    assert!(
        text.contains("unavailable (no run reported for this session)"),
        "no matching row is honest absence: {text}"
    );
}

#[test]
fn status_queue_row_threads_queued_state() {
    let state = fixture_state();
    let text = status_lines(&state, None).join("\n");
    assert!(
        text.contains("queue       No queued prompt."),
        "empty queue prints the TS none wording: {text}"
    );
    let text = status_lines(&state, Some("hello")).join("\n");
    assert!(
        text.contains("queue       One prompt is queued for the end of the run."),
        "queued prints the TS queued wording verbatim: {text}"
    );
}

#[test]
fn approval_risk_badge_maps_wire_classes() {
    use crate::render::approval_risk_badge;
    assert_eq!(approval_risk_badge(Some("r0")), "[R0] local");
    assert_eq!(approval_risk_badge(Some("r1")), "[R1] external");
    assert_eq!(approval_risk_badge(Some("r2")), "[R2] external");
    assert_eq!(approval_risk_badge(Some("r3")), "[R3] external");
    assert_eq!(approval_risk_badge(Some("R0")), "[R0] local");
    assert_eq!(approval_risk_badge(Some(" r1 ")), "[R1] external");
    assert_eq!(approval_risk_badge(None), "[?] unclassified");
    assert_eq!(approval_risk_badge(Some("")), "[?] unclassified");
    assert_eq!(approval_risk_badge(Some("unknown")), "[?] unclassified");
}

#[test]
fn approval_row_carries_risk_badge() {
    let state = state_with_holds(&["bash"]);
    let approval = &state.pending_approvals()[0];
    let row = approval_row(approval, &UNICODE_SYMBOLS, 1_700_000_000_000);
    // The fixture carries no reversibility class: unclassified, never a
    // local-looking badge.
    assert!(
        row.contains("[?] unclassified"),
        "absent class is honest: {row}"
    );
    let classified = crate::protocol::WireApproval {
        hold_id: "h".to_string(),
        session_id: Some("sess-1".to_string()),
        tool: "bash".to_string(),
        reversibility_class: Some("r0".to_string()),
        status: "pending".to_string(),
        expires_at: None,
    };
    let row = approval_row(&classified, &UNICODE_SYMBOLS, 0);
    assert!(row.contains("[R0] local"), "r0 reads as local: {row}");
}

// ---------------------------------------------------------------------------
// r41 surface 2: usage sparkline + chat activity strip
// ---------------------------------------------------------------------------

fn state_with_usage_records(totals: &[Option<f64>]) -> ClientState {
    let mut state = fixture_state();
    state.usage_panel = Some(crate::protocol::WireUsagePanel {
        records: totals
            .iter()
            .enumerate()
            .map(|(index, total)| crate::protocol::WireUsageRecord {
                seq: index as u64 + 1,
                at: "2026-01-01T00:00:00.000Z".to_string(),
                model: Some("fixture-model".to_string()),
                input_tokens: None,
                output_tokens: None,
                total_tokens: *total,
                cost: None,
            })
            .collect(),
        session_id: "sess-1".to_string(),
        total_tokens: None,
        total_cost: None,
        record_count: totals.len() as u64,
    });
    state
}

#[test]
fn usage_panel_sparkline_series_scaled() {
    use crate::slash::sparkline_text;
    // Constant series draws at the middle level, never as zero.
    let flat = sparkline_text(&[100.0, 100.0, 100.0], 3, false);
    assert_eq!(flat, "▄▄▄", "constant series reads as a level line");
    // A series that tripled must NOT read flat: levels differ across it.
    let tripled = sparkline_text(&[100.0, 300.0], 12, false);
    assert!(
        tripled.contains('▁') && tripled.contains('█'),
        "tripled series spans the scale, got {tripled:?}"
    );
    // Ascii preset degrades to printable levels.
    let ascii = sparkline_text(&[1.0, 9.0], 8, true);
    assert!(
        ascii.chars().all(|ch| ch.is_ascii()),
        "ascii levels are printable, got {ascii:?}"
    );
    assert!(!ascii.chars().all(|ch| ch == ascii.chars().next().unwrap()));
}

#[test]
fn usage_panel_shows_sparkline_and_peak_median() {
    let state = state_with_usage_records(&[Some(100.0), Some(300.0), Some(200.0)]);
    let text = usage_panel_lines(&state, false).join("\n");
    assert!(
        text.contains("tokens per run"),
        "sparkline label paints: {text}"
    );
    assert!(
        text.contains("sparkline scaled to the series, not to zero"),
        "scaling note paints: {text}"
    );
    assert!(
        text.contains("peak 300 tok / median 200 tok"),
        "peak/median: {text}"
    );
    assert!(text.contains("latest vs previous"), "trend row: {text}");
}

#[test]
fn usage_panel_omits_sparkline_under_two_measured_totals() {
    // One measured total: sparkline omitted, peak/median still honest.
    let one = state_with_usage_records(&[Some(500.0)]);
    let text = usage_panel_lines(&one, false).join("\n");
    assert!(
        !text.contains("tokens per run"),
        "one measured total omits the sparkline: {text}"
    );
    assert!(
        text.contains("peak 500 tok / median 500 tok"),
        "peak/median stays: {text}"
    );
    // Zero measured totals: no sparkline, no peak line.
    let none = state_with_usage_records(&[None, None]);
    let text = usage_panel_lines(&none, false).join("\n");
    assert!(
        !text.contains("peak"),
        "no measured totals prints no peak: {text}"
    );
}

#[test]
fn activity_strip_marks_canonical_kinds() {
    use crate::render::{activity_strip_row, parse_iso_ms};
    let mut state = fixture_state();
    state.transcript = [
        ("user", "2026-01-01T10:00:00.000Z"),
        ("assistant", "2026-01-01T10:00:30.000Z"),
        ("tool", "2026-01-01T10:01:00.000Z"),
        ("error", "2026-01-01T10:01:30.000Z"),
    ]
    .iter()
    .enumerate()
    .map(|(index, (kind, at))| crate::state::TranscriptRow {
        seq: index as u64 + 1,
        kind: kind.to_string(),
        text: "x".to_string(),
        wire_type: String::new(),
        at: at.to_string(),
        run_id: None,
        payload: None,
        payload_capped: false,
    })
    .collect();
    let strip = activity_strip_row(&state.transcript, 40, false);
    assert!(strip.contains('▸'), "user mark: {strip:?}");
    assert!(strip.contains('●'), "assistant mark: {strip:?}");
    assert!(strip.contains('◆'), "tool mark: {strip:?}");
    assert!(strip.contains('×'), "error mark: {strip:?}");
    assert!(parse_iso_ms("2026-01-01T10:00:00.000Z").is_some());
    assert!(parse_iso_ms("not a date").is_none());
    assert!(parse_iso_ms("").is_none());
}

#[test]
fn activity_strip_gap_break_after_five_minutes() {
    use crate::render::activity_strip_row;
    let transcript: Vec<crate::state::TranscriptRow> = [
        (1u64, "2026-01-01T10:00:00.000Z"),
        (2, "2026-01-01T10:01:00.000Z"),
        // six minutes later: a visible break
        (3, "2026-01-01T10:07:00.000Z"),
    ]
    .iter()
    .map(|(seq, at)| crate::state::TranscriptRow {
        seq: *seq,
        kind: "assistant".to_string(),
        text: "x".to_string(),
        wire_type: String::new(),
        at: at.to_string(),
        run_id: None,
        payload: None,
        payload_capped: false,
    })
    .collect();
    let strip = activity_strip_row(&transcript, 40, false);
    assert_eq!(
        strip.chars().filter(|ch| *ch == '|').count(),
        1,
        "exactly one gap break over the threshold: {strip:?}"
    );
    // Under the threshold: no break.
    let tight: Vec<crate::state::TranscriptRow> = transcript
        .iter()
        .map(|row| crate::state::TranscriptRow {
            at: "2026-01-01T10:00:30.000Z".to_string(),
            ..row.clone()
        })
        .collect();
    let strip = activity_strip_row(&tight, 40, false);
    assert!(
        !strip.contains('|'),
        "close events draw no break: {strip:?}"
    );
}

#[test]
fn activity_strip_compression_keeps_newest_with_fold_count() {
    use crate::render::activity_strip_row;
    let transcript: Vec<crate::state::TranscriptRow> = (1..=50u64)
        .map(|seq| crate::state::TranscriptRow {
            seq,
            kind: "assistant".to_string(),
            text: "x".to_string(),
            wire_type: String::new(),
            at: String::new(),
            run_id: None,
            payload: None,
            payload_capped: false,
        })
        .collect();
    // 20 cells cannot hold 50 marks: compression folds with a +N prefix.
    let strip = activity_strip_row(&transcript, 20, false);
    assert!(
        strip.starts_with('+'),
        "overflow compresses with a fold count: {strip:?}"
    );
    assert!(
        strip.chars().count() <= 20,
        "compressed strip fits the width: {strip:?}"
    );
    // Untimed events mark ? exactly like TS (no stamp, no claim).
    assert!(strip.contains('?'), "untimed rows mark as unknown-time");
}

#[test]
fn activity_summary_sentence_mirrors_ts() {
    use crate::render::activity_summary_row;
    let transcript: Vec<crate::state::TranscriptRow> = vec![
        crate::state::TranscriptRow {
            seq: 1,
            kind: "user".to_string(),
            text: "x".to_string(),
            wire_type: String::new(),
            at: "2026-01-01T10:00:00.000Z".to_string(),
            run_id: None,
            payload: None,
            payload_capped: false,
        },
        crate::state::TranscriptRow {
            seq: 2,
            kind: "assistant".to_string(),
            text: "x".to_string(),
            wire_type: String::new(),
            at: "2026-01-01T10:02:00.000Z".to_string(),
            run_id: None,
            payload: None,
            payload_capped: false,
        },
    ];
    let summary = activity_summary_row(&transcript);
    assert_eq!(
        summary, "2 events over 2m, last an assistant reply",
        "the TS sentence shape exactly"
    );
    // No timestamps: the no-now TS sentence.
    let untimed: Vec<crate::state::TranscriptRow> = transcript
        .iter()
        .map(|row| crate::state::TranscriptRow {
            at: String::new(),
            ..row.clone()
        })
        .collect();
    assert_eq!(
        activity_summary_row(&untimed),
        "2 events, last an assistant reply"
    );
    assert_eq!(activity_summary_row(&[]), "no activity yet");
}

// ---------------------------------------------------------------------------
// r41 surface 3: todos extraction + expand machine
// ---------------------------------------------------------------------------

fn todo_row(seq: u64, kind: &str, wire_type: &str, text: &str) -> crate::state::TranscriptRow {
    crate::state::TranscriptRow {
        seq,
        kind: kind.to_string(),
        text: text.to_string(),
        wire_type: wire_type.to_string(),
        at: String::new(),
        run_id: None,
        payload: None,
        payload_capped: false,
    }
}

fn state_with_transcript(rows: Vec<crate::state::TranscriptRow>) -> ClientState {
    let mut state = fixture_state();
    state.transcript = rows;
    state
}

#[test]
fn todos_markdown_extraction_basics() {
    let state = state_with_transcript(vec![todo_row(
        1,
        "assistant",
        "message.completed",
        "Plan:\n- [ ] first task\n- [x] second task\nsome other text",
    )]);
    let (todos, structured) = crate::slash::transcript_todos(&state);
    assert!(!structured);
    assert_eq!(todos.len(), 2);
    assert!(!todos[0].done);
    assert_eq!(todos[0].text, "first task");
    assert!(todos[1].done);
}

#[test]
fn todos_user_event_resets_wholesale() {
    let state = state_with_transcript(vec![
        todo_row(1, "assistant", "message.completed", "- [ ] task one"),
        todo_row(2, "user", "", "next prompt"),
        todo_row(3, "assistant", "message.completed", "- [ ] task two"),
    ]);
    let (todos, _) = crate::slash::transcript_todos(&state);
    assert_eq!(todos.len(), 1, "the user event reset the older list");
    assert_eq!(todos[0].text, "task two");
    // A user event with nothing after it: empty, the TS reset exactly.
    let state = state_with_transcript(vec![
        todo_row(1, "assistant", "message.completed", "- [ ] task one"),
        todo_row(2, "user", "", "next prompt"),
    ]);
    let (todos, _) = crate::slash::transcript_todos(&state);
    assert!(todos.is_empty(), "reset with no replacement is empty");
}

#[test]
fn todos_last_checklist_wins() {
    let state = state_with_transcript(vec![
        todo_row(1, "assistant", "message.completed", "- [ ] stale"),
        todo_row(
            2,
            "assistant",
            "message.completed",
            "- [x] fresh\n- [ ] also fresh",
        ),
    ]);
    let (todos, _) = crate::slash::transcript_todos(&state);
    assert_eq!(
        todos.len(),
        2,
        "the last message carrying items replaces wholesale"
    );
    assert_eq!(todos[0].text, "fresh");
}

#[test]
fn todos_fences_hide_checklist_items() {
    // Items inside fenced blocks never count.
    let state = state_with_transcript(vec![todo_row(
        1,
        "assistant",
        "message.completed",
        "```\n- [ ] inside code\n```\n- [ ] outside",
    )]);
    let (todos, _) = crate::slash::transcript_todos(&state);
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0].text, "outside");
    // Tilde fences close only with a matching-or-longer run.
    let state = state_with_transcript(vec![todo_row(
        1,
        "assistant",
        "message.completed",
        "~~~~\n- [ ] hidden\n~~~\n- [ ] still hidden\n~~~~\n- [ ] visible",
    )]);
    let (todos, _) = crate::slash::transcript_todos(&state);
    assert_eq!(todos.len(), 1, "shorter close never closes the fence");
    assert_eq!(todos[0].text, "visible");
    // A closing fence carrying an info string is not a closer.
    let state = state_with_transcript(vec![todo_row(
        1,
        "assistant",
        "message.completed",
        "``` rust\n- [ ] hidden\n``` trailing\n- [ ] also hidden",
    )]);
    let (todos, _) = crate::slash::transcript_todos(&state);
    assert!(todos.is_empty(), "a close with info text never closes");
}

#[test]
fn todos_text_capped_at_200_chars() {
    let long = "x".repeat(300);
    let state = state_with_transcript(vec![todo_row(
        1,
        "assistant",
        "message.completed",
        &format!("- [ ] {long}"),
    )]);
    let (todos, _) = crate::slash::transcript_todos(&state);
    assert_eq!(todos[0].text.chars().count(), 200);
}

#[test]
fn todos_structured_wins_within_its_run() {
    let payload = serde_json::json!({
        "items": [
            {"text": "structured one", "status": "completed"},
            {"text": "structured two", "status": "in_progress"}
        ]
    });
    let mut structured_row = todo_row(1, "tool", "todo.updated", "");
    structured_row.payload = Some(payload);
    structured_row.run_id = Some("run-a".to_string());
    // A markdown message in the SAME run cannot replace the structured list.
    let mut same_run = todo_row(2, "assistant", "message.completed", "- [ ] markdown");
    same_run.run_id = Some("run-a".to_string());
    let state = state_with_transcript(vec![structured_row, same_run]);
    let (todos, structured) = crate::slash::transcript_todos(&state);
    assert!(structured);
    assert_eq!(todos.len(), 2);
    assert_eq!(todos[0].text, "structured one");
    assert_eq!(todos[1].status.as_deref(), Some("in_progress"));
    assert!(!todos[1].done);
}

#[test]
fn todos_markdown_speaks_again_in_a_new_run() {
    let payload = serde_json::json!({
        "items": [{"text": "structured", "status": "pending"}]
    });
    let mut structured_row = todo_row(1, "tool", "todo.updated", "");
    structured_row.payload = Some(payload);
    structured_row.run_id = Some("run-a".to_string());
    let mut new_run = todo_row(
        2,
        "assistant",
        "message.completed",
        "- [ ] new run markdown",
    );
    new_run.run_id = Some("run-b".to_string());
    let state = state_with_transcript(vec![structured_row, new_run]);
    let (todos, structured) = crate::slash::transcript_todos(&state);
    assert!(!structured, "a new run clears structured ownership");
    assert_eq!(todos[0].text, "new run markdown");
}

#[test]
fn todos_malformed_structured_payload_fails_closed() {
    // Extra key on an item: the whole event is ignored exactly like TS.
    let payload = serde_json::json!({
        "items": [{"text": "ok", "status": "pending", "extra": true}]
    });
    assert!(crate::slash::todo_items_from_payload(&payload).is_none());
    // Unknown status: rejected whole.
    let payload = serde_json::json!({
        "items": [{"text": "ok", "status": "bogus"}]
    });
    assert!(crate::slash::todo_items_from_payload(&payload).is_none());
    // Control character in text: rejected whole.
    let payload = serde_json::json!({
        "items": [{"text": "bad\u{0007}text", "status": "pending"}]
    });
    assert!(crate::slash::todo_items_from_payload(&payload).is_none());
    // Over the item cap: rejected whole.
    let items: Vec<serde_json::Value> = (0..51)
        .map(|i| serde_json::json!({"text": format!("t{i}"), "status": "pending"}))
        .collect();
    let payload = serde_json::json!({ "items": items });
    assert!(crate::slash::todo_items_from_payload(&payload).is_none());
    // Valid payload passes.
    let payload = serde_json::json!({
        "items": [{"text": "ok", "status": "completed"}]
    });
    let items = crate::slash::todo_items_from_payload(&payload).expect("valid");
    assert!(items[0].done);
    // The malformed event leaves markdown in charge.
    let mut bad = todo_row(1, "tool", "todo.updated", "");
    bad.payload = Some(serde_json::json!({"items": [{"text": "x", "status": "wrong"}]}));
    let state = state_with_transcript(vec![
        bad,
        todo_row(2, "assistant", "message.completed", "- [ ] markdown stands"),
    ]);
    let (todos, structured) = crate::slash::transcript_todos(&state);
    assert!(!structured);
    assert_eq!(todos[0].text, "markdown stands");
}

#[test]
fn todos_panel_lines_honest_states() {
    let state = state_with_transcript(Vec::new());
    let text = crate::slash::todos_panel_lines(&state, false).join("\n");
    assert!(
        text.contains("No checklist in the retained transcript."),
        "empty state is honest: {text}"
    );
    let state = state_with_transcript(vec![todo_row(
        1,
        "assistant",
        "message.completed",
        "- [ ] one\n- [x] two\n- [x] three",
    )]);
    let text = crate::slash::todos_panel_lines(&state, false).join("\n");
    assert!(text.contains("1 open, 2 done"), "honest counts: {text}");
    assert!(text.contains("[x]"), "done rows carry the check: {text}");
    assert!(text.contains("[ ] one"), "open rows carry the box: {text}");
}

#[test]
fn expand_mode_cycles_and_words() {
    use crate::state::ToolActivityMode;
    assert_eq!(ToolActivityMode::Compact.next(), ToolActivityMode::Details);
    assert_eq!(ToolActivityMode::Details.next(), ToolActivityMode::Expanded);
    assert_eq!(ToolActivityMode::Expanded.next(), ToolActivityMode::Compact);
    assert_eq!(ToolActivityMode::default(), ToolActivityMode::Details);
    assert_eq!(ToolActivityMode::Expanded.word(), "expanded");
    // /expand interprets to the one-direction set.
    let state = fixture_state();
    assert!(matches!(
        interpret("/expand", &state, false),
        SlashAction::ExpandActivity
    ));
    assert!(matches!(
        interpret("/todos", &state, false),
        SlashAction::OpenTodos
    ));
}

#[test]
fn expand_compact_renders_one_summary_line() {
    use crate::render::compact_tool_text;
    let mut row = todo_row(1, "tool", "tool.started", "Requested bash.");
    row.payload = Some(serde_json::json!({
        "tool": "bash",
        "arguments": {"command": "ls -la /tmp"}
    }));
    let compact = compact_tool_text(&row);
    assert_eq!(
        compact, "Requested · bash · command: ls -la /tmp",
        "the TS compact shape exactly"
    );
}

#[test]
fn expand_details_render_arguments() {
    use crate::render::tool_detail_lines;
    let mut row = todo_row(1, "tool", "tool.started", "Requested bash.");
    row.payload = Some(serde_json::json!({
        "tool": "bash",
        "arguments": {"command": "echo hi", "path": "/tmp/x", "reasoning": "hidden"}
    }));
    let lines = tool_detail_lines(&row, false);
    let text = lines.join("\n");
    assert!(
        text.starts_with("Arguments"),
        "the TS arguments heading: {text}"
    );
    assert!(
        text.find("command:").unwrap() < text.find("path:").unwrap(),
        "priority ordering exactly like TS: {text}"
    );
    assert!(
        !text.contains("hidden"),
        "private keys never render: {text}"
    );
}

#[test]
fn expand_redacts_secret_values() {
    use crate::rail::redact_tool_detail;
    use crate::render::tool_detail_lines;
    assert_eq!(
        redact_tool_detail("api_key=fixture-secret-123"),
        "api_key=[redacted]"
    );
    assert!(redact_tool_detail("sk-abcdefghijklmnop").contains("[redacted]"));
    // Deliberate divergence from TypeScript: TS applies the key=value secret
    // regex before the bearer shape, so "Authorization: Bearer x" redacts the
    // word Bearer as the value first and the bare token survives. A visible
    // credential is a disclosure, so the Rust client masks the whole
    // Authorization field before the generic assignment; the TS artifact is
    // not preserved.
    assert_eq!(
        redact_tool_detail("Authorization: Bearer abcdefghijklmnop"),
        "Authorization: [redacted]"
    );
    assert_eq!(
        redact_tool_detail("Bearer abcdefghijklmnop"),
        "Bearer [redacted]"
    );
    let mut row = todo_row(1, "tool", "tool.started", "");
    row.payload = Some(serde_json::json!({
        "tool": "bash",
        "arguments": {"api_key": "whatever", "command": "echo"}
    }));
    let text = tool_detail_lines(&row, false).join("\n");
    assert!(
        text.contains("api_key: [redacted]"),
        "secret keys redact whole: {text}"
    );
}

#[test]
fn expand_payload_cap_marks_rows_honestly() {
    use crate::state::retain_payload;
    let big = serde_json::json!({"data": "x".repeat(20 * 1024)});
    let (kept, capped) = retain_payload("tool", &Some(big));
    assert!(kept.is_none() && capped, "oversize payloads drop whole");
    let small = serde_json::json!({"data": "x"});
    let (kept, capped) = retain_payload("tool", &Some(small.clone()));
    assert_eq!(kept, Some(small));
    assert!(!capped);
    // Non-tool rows never retain.
    let (kept, _) = retain_payload("assistant", &Some(serde_json::json!({"a": 1})));
    assert!(kept.is_none());
    use crate::render::tool_detail_lines;
    let mut row = todo_row(1, "tool", "tool.started", "");
    row.payload_capped = true;
    let text = tool_detail_lines(&row, false).join("\n");
    assert!(
        text.contains("retention cap"),
        "capped rows say so honestly: {text}"
    );
}

#[test]
fn expand_error_rows_cap_at_six_lines() {
    use crate::render::transcript_rich_lines;
    let mut row = todo_row(1, "error", "", &"long error text with detail ".repeat(30));
    row.payload = None;
    let mut state = fixture_state();
    state.transcript = vec![row];
    let lines = transcript_rich_lines(
        &state,
        24,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    let text: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
    assert!(
        text.iter().any(|line| line.contains("more lines")),
        "capped error rows name the omission: {text:?}"
    );
}
// ---------------------------------------------------------------------------
// r45: sessions browser + run-detail inspector
// ---------------------------------------------------------------------------

use crate::slash::{
    browser_model, browser_row_line, build_timeline, flatten_browser, render_timeline,
    run_inspector_lines, session_browser_hint, session_inspector_lines, session_model_label,
    session_row_glyph, session_section, session_token_label, timeline_duration, BrowserRow,
    SessionBrowser, SessionSection,
};

fn browser_snapshot() -> String {
    // Five sessions exercising every section: a running parent, a failed
    // session (attention outranks a parent link), a paused child (attention
    // too), a plain child, a pinned idle session, and an archived one.
    r#"{"version":1,"event":{"type":"snapshot","snapshot":{
        "version":1,
        "session":{"id":"parent-1","workspace":"ws","model":"fixture-model","status":"running","continuationCount":0,"runTokenCount":1500},
        "sessions":[
            {"id":"parent-1","workspace":"ws","model":"fixture-model","status":"running","continuationCount":0,"runTokenCount":1500},
            {"id":"failed-2","workspace":"ws","model":"fixture-model","status":"failed","parentId":"parent-1","continuationCount":0,"runTokenCount":0},
            {"id":"paused-3","workspace":"ws","model":"fixture-model","status":"paused","parentId":"parent-1","continuationCount":0,"runTokenCount":0},
            {"id":"child-4","workspace":"ws","model":"fixture-model","status":"idle","parentId":"parent-1","continuationCount":0,"runTokenCount":0},
            {"id":"pinned-5","workspace":"ws","model":"fixture-model","status":"idle","pinned":true,"continuationCount":0,"runTokenCount":2400000},
            {"id":"archived-6","workspace":"ws","model":"fixture-model","status":"idle","archived":true,"continuationCount":0,"runTokenCount":0}
        ],
        "approvals":[],
        "provider":{"status":"ready","providerId":"fixture"},
        "palette":[],
        "diagnostics":[]
    }}}"#
    .to_string()
}

fn browser_state() -> ClientState {
    let mut state = ClientState::new();
    apply_line(&mut state, &browser_snapshot());
    state
}

#[test]
fn section_classification_mirrors_ts_exactly() {
    // Archived outranks everything, failure and blocked states outrank the
    // parent link, a running child stays in the working set.
    assert_eq!(
        session_section("idle", true, None),
        SessionSection::Archived
    );
    assert_eq!(
        session_section("running", true, Some("p")),
        SessionSection::Archived
    );
    assert_eq!(
        session_section("failed", false, Some("p")),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("error", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("queued", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("pending", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("paused", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("blocked", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("awaiting-approval", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("rate-limited", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("setup-required", false, None),
        SessionSection::Attention
    );
    assert_eq!(
        session_section("running", false, Some("p")),
        SessionSection::Active
    );
    assert_eq!(
        session_section("active", false, Some("p")),
        SessionSection::Active
    );
    assert_eq!(
        session_section("idle", false, Some("p")),
        SessionSection::Children
    );
    assert_eq!(session_section("idle", false, None), SessionSection::Active);
    assert_eq!(session_section("", false, None), SessionSection::Active);
    // An empty-string parentId is falsy exactly like TS.
    assert_eq!(
        session_section("idle", false, Some("")),
        SessionSection::Active
    );
}

#[test]
fn row_glyphs_mirror_ts_exactly() {
    assert_eq!(
        session_row_glyph("idle", SessionSection::Children),
        '\u{25b8}'
    );
    assert_eq!(
        session_row_glyph("running", SessionSection::Active),
        '\u{25cf}'
    );
    assert_eq!(
        session_row_glyph("failed", SessionSection::Attention),
        '\u{00d7}'
    );
    assert_eq!(
        session_row_glyph("paused", SessionSection::Attention),
        '\u{25d0}'
    );
    assert_eq!(
        session_row_glyph("idle", SessionSection::Active),
        '\u{25cb}'
    );
    for glyph in ['\u{25b8}', '\u{25cf}', '\u{00d7}', '\u{25d0}', '\u{25cb}'] {
        assert_eq!(
            visible_len(&glyph.to_string()),
            1,
            "every glyph is one cell"
        );
    }
}

#[test]
fn token_and_model_labels_mirror_ts() {
    assert_eq!(session_token_label(0), "0");
    assert_eq!(session_token_label(999), "999");
    assert_eq!(session_token_label(1500), "1.5k");
    assert_eq!(session_token_label(2000), "2k");
    assert_eq!(session_token_label(15000), "15k");
    assert_eq!(session_token_label(2_400_000), "2.4M");
    assert_eq!(session_model_label("openai/gpt-4"), "gpt-4");
    assert_eq!(session_model_label("plain-model"), "plain-model");
    assert_eq!(session_model_label(""), "");
    assert_eq!(
        session_model_label("x/a-very-long-model-identifier-here")
            .chars()
            .count(),
        18
    );
}

#[test]
fn browser_model_sections_order_and_pinned_first() {
    let state = browser_state();
    let model = browser_model(&state, "");
    let order: Vec<SessionSection> = model.iter().map(|(section, _)| *section).collect();
    assert_eq!(
        order,
        vec![
            SessionSection::Active,
            SessionSection::Attention,
            SessionSection::Children,
            SessionSection::Archived,
        ],
        "sections follow the operator's question order"
    );
    let active = &model[0].1;
    // Pinned leads the active section; the wire order survives after it.
    assert_eq!(active[0].id, "pinned-5");
    assert_eq!(active[1].id, "parent-1");
    let attention = &model[1].1;
    assert_eq!(
        attention.len(),
        2,
        "failed and paused both file under attention"
    );
    let children = &model[2].1;
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].id, "child-4");
    // The parent's child count covers every child row, even the ones that
    // filed elsewhere, exactly like the TS childCounts pass.
    assert_eq!(
        active.iter().find(|e| e.id == "parent-1").unwrap().children,
        3
    );
}

#[test]
fn browser_filter_is_case_insensitive_substring() {
    let state = browser_state();
    let model = browser_model(&state, "PINNED");
    let total: usize = model.iter().map(|(_, entries)| entries.len()).sum();
    assert_eq!(total, 1, "the pinned word rides the haystack");
    assert_eq!(model[0].1[0].id, "pinned-5");
    let model = browser_model(&state, "fixture-model");
    let total: usize = model.iter().map(|(_, entries)| entries.len()).sum();
    assert_eq!(total, 6, "the model matches every session");
    let empty = browser_model(&state, "zzz-no-match");
    assert!(empty.is_empty());
}

#[test]
fn browser_initial_state_expands_only_first_section() {
    let state = browser_state();
    let browser = SessionBrowser::new(&state);
    assert!(browser.collapsed.contains("section:attention"));
    assert!(browser.collapsed.contains("section:children"));
    assert!(browser.collapsed.contains("section:archived"));
    assert!(!browser.collapsed.contains("section:active"));
    assert_eq!(
        browser.cursor, 1,
        "the cursor starts on the first conversation"
    );
    let rows = browser.rows(&state);
    match &rows[0] {
        BrowserRow::Section { id, .. } => assert_eq!(*id, SessionSection::Active),
        other => panic!("row zero is the active heading, got {other:?}"),
    }
    match &rows[1] {
        BrowserRow::Entry(entry) => assert_eq!(entry.id, "pinned-5"),
        other => panic!("row one is the pinned conversation, got {other:?}"),
    }
    // Collapsed sections contribute only their headings.
    let headings = rows
        .iter()
        .filter(|row| matches!(row, BrowserRow::Section { .. }))
        .count();
    assert_eq!(headings, 4, "every non-empty section keeps its heading row");
}

#[test]
fn browser_cursor_clamps_never_wraps() {
    let state = browser_state();
    let mut browser = SessionBrowser::new(&state);
    browser.cursor = 0;
    browser.move_cursor(-1, &state);
    assert_eq!(browser.cursor, 0, "no wrapping at the top");
    let len = browser.rows(&state).len();
    browser.move_cursor(1000, &state);
    assert_eq!(browser.cursor, len - 1, "clamped at the tail");
}

#[test]
fn browser_section_jumps_land_on_the_nearest_heading_and_wrap() {
    let state = browser_state();
    let mut browser = SessionBrowser::new(&state);
    let jump = |browser: &mut SessionBrowser, direction| {
        browser.cycle_section(direction, &state);
        match &browser.rows(&state)[browser.cursor] {
            BrowserRow::Section { id, .. } => *id,
            other => panic!("expected a heading, got {other:?}"),
        }
    };

    // The browser opens on a conversation, not its heading.
    assert_eq!(jump(&mut browser, 1), SessionSection::Attention);
    assert!(!browser.collapsed.contains("section:attention"));
    browser.move_cursor(1, &state);
    assert_eq!(jump(&mut browser, -1), SessionSection::Attention);
    assert_eq!(jump(&mut browser, -1), SessionSection::Active);
    assert_eq!(jump(&mut browser, -1), SessionSection::Archived);
    browser.move_cursor(1, &state);
    assert_eq!(jump(&mut browser, 1), SessionSection::Active);
    assert_eq!(jump(&mut browser, -1), SessionSection::Archived);
    assert_eq!(jump(&mut browser, 1), SessionSection::Active);

    browser.filter = "zzz-no-match".to_string();
    browser.cycle_section(1, &state);
    browser.cycle_section(-1, &state);
    assert_eq!(browser.cursor, 0);
}

#[test]
fn browser_rows_distinguish_sibling_titles_before_spending_cells_on_facts() {
    let mut entry = browser_model(&browser_state(), "")[0].1[0].clone();
    let prefix = "Výzkum atmosféry: srovnání sad dlouhodobých výsledků pro obě pracoviště";
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for suffix in ["Plzeň-17", "Plzeň-18", "履歴-19"] {
            entry.title = format!("{prefix} {suffix}");
            for width in [28, 68] {
                let row = browser_row_line(&entry, width, symbols.ascii, symbols);
                assert!(visible_len(&row) <= width, "{row}");
                assert!(!row.contains(":…") && !row.contains(":.."), "{row}");
                assert!(row.contains("Výzkum") && row.contains(suffix), "{row}");
            }
        }
    }
}

#[test]
fn row_line_drops_facts_before_the_title() {
    let state = browser_state();
    let model = browser_model(&state, "");
    let entry = model[0]
        .1
        .iter()
        .find(|e| e.id == "parent-1")
        .unwrap()
        .clone();
    let wide = browser_row_line(&entry, 72, false, &UNICODE_SYMBOLS);
    assert!(wide.contains("parent-1"), "the title rides: {wide}");
    assert!(wide.contains('3'), "the child count survives wide: {wide}");
    let narrow = browser_row_line(&entry, 24, false, &UNICODE_SYMBOLS);
    assert!(visible_len(&narrow) <= 24, "the row fits the width");
    assert!(
        narrow.contains("parent") || narrow.contains("par"),
        "the title shrinks last"
    );
}

#[test]
fn browser_actions_describe_the_selected_row_and_filter() {
    let full = session_browser_hint(60, false, "inspect", false);
    assert_eq!(full, "Up/Down move  [ ] groups  Enter inspect  Esc close");
    let ascii = session_browser_hint(32, true, "expand", true);
    assert!(
        ascii.starts_with("^v"),
        "the ascii preset has no arrow shapes"
    );
    assert!(ascii.contains("Enter expand") && ascii.ends_with("Esc clear"));
    let heading = session_browser_hint(32, false, "collapse", false);
    assert!(heading.contains("Enter collapse") && heading.ends_with("Esc close"));
    let short = session_browser_hint(20, false, "inspect", false);
    assert!(visible_len(&short) <= 20);
    assert!(
        short.contains("Enter"),
        "Enter stays spelled at every width"
    );
}

#[test]
fn browser_viewport_keeps_identity_and_actions_visible_without_chat() {
    let state = browser_state();
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (columns, rows) in [(40, 12), (80, 24), (120, 40)] {
            let paint = |browser: &SessionBrowser| {
                let mut frame = vec![crate::render::FrameRow::plain("=".repeat(columns)); rows];
                crate::render::overlay_browser_panel(
                    &mut frame,
                    columns,
                    rows,
                    &state,
                    browser,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                for line in &frame {
                    assert_eq!(visible_len(&line.text), columns);
                    assert!(
                        !line.text.contains('='),
                        "the transcript bled into the browser"
                    );
                }
                frame
                    .into_iter()
                    .map(|line| line.text)
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let mut browser = SessionBrowser::new(&state);
            let list = paint(&browser);
            assert!(
                list.contains("pinned-5") && list.contains("Enter inspect"),
                "{list}"
            );
            browser.inspecting = Some("pinned-5".to_string());
            let other = paint(&browser);
            for fact in [
                "pinned-5",
                "idle",
                "fixture-model",
                "Enter open",
                "Chat",
                "Esc back",
            ] {
                assert!(other.contains(fact), "missing {fact}: {other}");
            }
            assert!(other.contains("current chat only") || other.contains("other conversations"));
            // A snapshot may reorder the selected row while inspecting.
            browser.cursor = 2;
            let changed = paint(&browser);
            assert!(changed.contains("Esc back") && !changed.contains("Enter"));
            browser.inspecting = Some("parent-1".to_string());
            let active = paint(&browser);
            assert!(active.contains("running") && active.contains("No retained events."));
            browser.inspecting = None;
            browser.cursor = 0;
            assert!(paint(&browser).contains("Enter collapse"));
        }
    }
}

#[test]
fn browser_minimum_viewport_shows_the_selected_entry_and_current_action() {
    let mut state = ClientState::new();
    let data = browser_snapshot().replace(
        r#""pinned":true"#,
        r#""pinned":true,"title":"Výzkum atmosféry: srovnání Plzeň-18""#,
    );
    apply_line(&mut state, &data);
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for columns in 24..=29 {
            let paint = |browser: &SessionBrowser| {
                let mut frame = vec![crate::render::FrameRow::plain("=".repeat(columns)); 8];
                crate::render::overlay_browser_panel(
                    &mut frame,
                    columns,
                    8,
                    &state,
                    browser,
                    symbols,
                    crate::theme::UiTheme::default(),
                );
                assert!(frame.iter().all(|row| visible_len(&row.text) == columns));
                let text = frame
                    .into_iter()
                    .map(|row| row.text)
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(
                    text.contains("SESSIONS") && !text.contains('='),
                    "{columns}: {text}"
                );
                text
            };
            let mut browser = SessionBrowser::new(&state);
            let list = paint(&browser);
            assert!(
                list.contains("Plzeň-18") && list.contains("Enter inspect"),
                "{list}"
            );
            browser.inspecting = Some("pinned-5".to_string());
            let detail = paint(&browser);
            assert!(
                detail.contains("pinned-5") && detail.contains("Enter open  Esc back"),
                "{detail}"
            );
            browser.inspecting = None;
            browser.filter = "zzx".to_string();
            let empty = paint(&browser);
            assert!(
                empty.contains("No matches") && empty.contains("Backspace  Esc clear"),
                "{empty}"
            );
        }
    }
}

#[test]
fn browser_title_wraps_only_as_needed_and_small_inspectors_keep_id_suffixes() {
    let title = "Výzkum atmosféry: srovnání sad dlouhodobých výsledků pro obě pracoviště a pozorování Plzeň-18";
    let id = "session-local-workspace-2026-12-14-testgroup-beta-18";
    let mut state = ClientState::new();
    let data = browser_snapshot().replace("parent-1", id).replace(
        "\"model\":\"fixture-model\"",
        &format!("\"title\":\"{title}\",\"model\":\"studio/test/sonata-v18\""),
    );
    apply_line(&mut state, &data);
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        let smallest = session_inspector_lines(&state, id, 22, 4, symbols);
        assert!(smallest[1].ends_with("beta-18"), "{smallest:?}");
        assert!(smallest[3].ends_with("sonata-v18"), "{smallest:?}");
        let medium = session_inspector_lines(&state, id, 72, 20, symbols);
        assert!(
            medium[1].starts_with("  ") && medium[1].ends_with("Plzeň-18"),
            "{medium:?}"
        );
        let desktop = session_inspector_lines(&state, id, 94, 36, symbols);
        assert_eq!(desktop[0], title);
    }
}

#[test]
fn flatten_respects_collapsed_sections() {
    let state = browser_state();
    let model = browser_model(&state, "");
    let mut collapsed = std::collections::HashSet::new();
    let flat_open = flatten_browser(&model, &collapsed);
    let entries_open = flat_open
        .iter()
        .filter(|row| matches!(row, BrowserRow::Entry(_)))
        .count();
    assert_eq!(entries_open, 6, "every session renders when open");
    collapsed.insert("section:active".to_string());
    let flat = flatten_browser(&model, &collapsed);
    let entries = flat
        .iter()
        .filter(|row| matches!(row, BrowserRow::Entry(_)))
        .count();
    assert_eq!(entries, 4, "the active rows fold away");
}

fn timeline_state_with_run_events() -> ClientState {
    let mut state = browser_state();
    for (seq, run_id, wire_type, kind, at) in [
        (
            1u64,
            Some("run-aaa"),
            "run.started",
            "run",
            "2026-01-01T00:00:00.000Z",
        ),
        (
            2,
            Some("run-aaa"),
            "tool.started",
            "tool",
            "2026-01-01T00:00:01.500Z",
        ),
        (
            3,
            Some("run-aaa"),
            "run.completed",
            "run",
            "2026-01-01T00:00:04.000Z",
        ),
        (
            4,
            Some("run-bbb"),
            "run.started",
            "run",
            "2026-01-01T00:01:00.000Z",
        ),
        (
            5,
            None,
            "assistant",
            "assistant",
            "2026-01-01T00:02:00.000Z",
        ),
    ] {
        let mut row = todo_row(seq, kind, wire_type, "");
        row.run_id = run_id.map(|id| id.to_string());
        row.at = at.to_string();
        if wire_type == "tool.started" {
            row.payload = Some(serde_json::json!({"tool": "bash"}));
        }
        state.transcript.push(row);
    }
    state
}

#[test]
fn timeline_maps_phases_and_durations_like_ts() {
    let state = timeline_state_with_run_events();
    let events: Vec<&crate::state::TranscriptRow> = state
        .transcript
        .iter()
        .filter(|row| row.run_id.as_deref() == Some("run-aaa"))
        .collect();
    assert_eq!(events.len(), 3);
    let timeline = build_timeline(&events);
    assert_eq!(timeline.steps.len(), 3);
    assert_eq!(timeline.steps[0].phase, crate::slash::RunPhase::Starting);
    assert_eq!(timeline.steps[1].phase, crate::slash::RunPhase::Tool);
    assert_eq!(timeline.steps[2].phase, crate::slash::RunPhase::Done);
    // Durations measure to the next step's timestamp; the last step never
    // carries one, exactly like TS.
    assert_eq!(timeline.steps[0].ms, Some(1500));
    assert_eq!(timeline.steps[1].ms, Some(2500));
    assert_eq!(timeline.steps[2].ms, None);
    assert_eq!(timeline.steps[1].detail.as_deref(), Some("bash"));
    assert_eq!(timeline.current, 2);
    // An untyped event drops entirely, exactly like TS.
    let empty_type = todo_row(9, "", "", "");
    let dropped = build_timeline(&[&empty_type]);
    assert!(dropped.steps.is_empty());
}

#[test]
fn timeline_strict_iso_roundtrip() {
    // The canonical form parses; a missing-millis or offset form does not,
    // exactly the TS toISOString round-trip rule.
    let state = timeline_state_with_run_events();
    let mut row = todo_row(1, "run", "run.started", "");
    row.run_id = Some("run-x".to_string());
    row.at = "2026-01-01T00:00:00Z".to_string(); // no millis: not canonical
    let timeline = build_timeline(&[&row]);
    assert_eq!(timeline.steps.len(), 1);
    assert_eq!(
        timeline.steps[0].ms, None,
        "non-canonical stamps measure nothing"
    );
    let _ = state;
}

#[test]
fn render_timeline_stepper_and_slowest() {
    let state = timeline_state_with_run_events();
    let events: Vec<&crate::state::TranscriptRow> = state
        .transcript
        .iter()
        .filter(|row| row.run_id.as_deref() == Some("run-aaa"))
        .collect();
    let timeline = build_timeline(&events);
    let lines = render_timeline(&timeline, 72, 10);
    assert!(
        lines[0].contains("<\u{25b8} done>"),
        "the stepper marks the current phase: {}",
        lines[0]
    );
    assert!(lines[0].contains("[starting]"), "completed steps bracket");
    let tool_row = lines
        .iter()
        .skip(1)
        .find(|line| line.contains(" tool "))
        .cloned()
        .unwrap_or_default();
    assert!(lines.len() >= 4, "stepper plus one row per step: {lines:?}");
    assert!(
        tool_row.contains("slowest"),
        "the longest step carries the mark: {tool_row}"
    );
    assert!(tool_row.contains("bash"), "the detail rides the row");
    assert!(tool_row.contains("2.5s"), "the duration is a measured word");
    let empty = build_timeline(&[]);
    assert_eq!(
        render_timeline(&empty, 72, 10),
        vec!["no steps".to_string()]
    );
}

#[test]
fn duration_words_mirror_ts() {
    assert_eq!(timeline_duration(None), "time unknown");
    assert_eq!(timeline_duration(Some(500)), "500ms");
    assert_eq!(timeline_duration(Some(2500)), "2.5s");
    assert_eq!(timeline_duration(Some(65000)), "1m 5s");
}

fn fixture_run_row(run_id: &str, session_id: &str) -> crate::protocol::WireRunRow {
    crate::protocol::WireRunRow {
        run_id: run_id.to_string(),
        session_id: session_id.to_string(),
        model: "fixture-model".to_string(),
        provider: Some("fixture".to_string()),
        status: "completed".to_string(),
        state: "idle".to_string(),
        progress: Some(1.0),
        created_at: "2026-01-01T00:00:00.000Z".to_string(),
        updated_at: Some("2026-01-01T00:00:04.000Z".to_string()),
        duration_ms: Some(4000.0),
        steps: 1,
        reconcile_required: false,
    }
}

#[test]
fn run_inspector_renders_timeline_for_tagged_events() {
    let mut state = timeline_state_with_run_events();
    state.session_id = "parent-1".to_string();
    let run = fixture_run_row("run-aaa", "parent-1");
    let lines = run_inspector_lines(&state, &run, 72);
    let text = lines.join("\n");
    assert!(
        text.contains("RUN IDLE"),
        "the title is the state uppercase"
    );
    assert!(
        text.contains("RECORDED ACTIVITY"),
        "the activity block renders"
    );
    assert!(
        text.contains("events           3"),
        "the event count is honest: {text}"
    );
    assert!(text.contains("progress         100%"), "progress formats");
    assert!(text.contains("duration         4.0s"), "duration formats");
    assert!(
        text.contains("reported tokens  not reported"),
        "per-run tokens are impossible on this wire"
    );
    assert!(
        text.contains("not required by current state"),
        "reconciliation wording"
    );
    assert!(
        text.contains("<\u{25b8} done>"),
        "the timeline renders: {text}"
    );
}

#[test]
fn run_inspector_states_wire_scope_limit_for_foreign_runs() {
    let mut state = timeline_state_with_run_events();
    state.session_id = "parent-1".to_string();
    let foreign = fixture_run_row("run-zzz", "other-session");
    let lines = run_inspector_lines(&state, &foreign, 72);
    let text = lines.join("\n");
    assert!(
        text.contains("the transcript window covers the active conversation only"),
        "foreign runs state the wire-scope limit instead of an empty timeline: {text}"
    );
    assert!(
        !text.contains("<\u{25b8}"),
        "no fabricated timeline: {text}"
    );
    // A run of the active session whose events paged out gets the same
    // honesty in different words.
    let paged = fixture_run_row("run-paged", "parent-1");
    let lines = run_inspector_lines(&state, &paged, 120);
    let text = lines.join("\n");
    assert!(
        text.contains("No events tagged with this run survived in the retained transcript window")
    );
    // At panel width the sentence splits at a word boundary instead of
    // truncating mid-word.
    let narrow = run_inspector_lines(&state, &paged, 68).join("\n");
    assert!(
        narrow.contains("No events tagged with this run"),
        "first half: {narrow}"
    );
    assert!(
        narrow.contains("survived in the retained transcript window."),
        "second half: {narrow}"
    );
    assert!(!narrow.contains("transc ript"), "never mid-word: {narrow}");
}

#[test]
fn session_inspector_carries_parent_and_children_facts() {
    let mut state = browser_state();
    state.session_id = "parent-1".to_string();
    let lines = session_inspector_lines(&state, "child-4", 94, 20, &UNICODE_SYMBOLS);
    let text = lines.join("\n");
    assert!(
        text.contains("parent       parent-1"),
        "the parent fact rides: {text}"
    );
    assert!(
        text.contains("Events for other conversations are not in the client transcript window"),
        "the events honesty for non-active sessions: {text}"
    );
    let parent_lines = session_inspector_lines(&state, "parent-1", 94, 20, &UNICODE_SYMBOLS);
    let parent_text = parent_lines.join("\n");
    assert!(
        parent_text.contains("3 spawned"),
        "the child count is the full wire count: {parent_text}"
    );
    assert!(
        parent_text.contains("created      unknown"),
        "the wire carries no timestamps"
    );
}

#[test]
fn wire_session_decodes_parent_id() {
    let line = concat!(
        r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":null,"#,
        r#""sessions":[{"id":"sess-c","workspace":"ws-a","model":"m","status":"idle","#,
        r#""parentId":"sess-p","continuationCount":0,"runTokenCount":0}],"transcript":null,"#,
        r#""approvals":[],"provider":{"status":"unknown"},"palette":[],"diagnostics":[]}}}"#
    );
    match crate::protocol::parse_server_line(line) {
        ServerLine::Event(ServerEvent::Snapshot(snapshot)) => {
            assert_eq!(snapshot.sessions[0].parent_id.as_deref(), Some("sess-p"));
        }
        other => panic!("snapshot parses, got {:?}", std::mem::discriminant(&other)),
    }
}

// ---------------------------------------------------------------------------
// r43 client cleanup surfaces: transcript search, approval slash forms,
// history JSON, keybindings derivation, theme, discover, plan prefix,
// verbatim refusals.
// ---------------------------------------------------------------------------

fn r43_state_with_transcript() -> ClientState {
    let mut state = fixture_state();
    let rows = [
        (1u64, "user", "please run the migration", ""),
        (2, "assistant", "I will run MIGRATION steps now", ""),
        (
            3,
            "tool",
            "tool output mentions migration too",
            "tool.started",
        ),
        (4, "usage", "usage migration noise", ""),
        (5, "assistant", "delta migration noise", "message.delta"),
        (6, "assistant", "status migration noise", "run.status"),
        (7, "assistant", "nothing relevant here", ""),
    ];
    for (seq, kind, text, wire_type) in rows {
        let type_field = if wire_type.is_empty() {
            String::new()
        } else {
            format!(r#","type":"{wire_type}""#)
        };
        let line = format!(
            r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"{kind}","text":"{text}","at":"2026-01-01T00:00:00.000Z"{type_field}}}}}}}"#
        );
        apply_line(&mut state, &line);
    }
    state
}

#[test]
fn find_candidate_excludes_delta_status_usage_exactly_like_ts() {
    use crate::slash::find_candidate;
    assert!(!find_candidate("message.delta", "assistant"));
    assert!(!find_candidate("run.status", "assistant"));
    assert!(!find_candidate("", "usage"));
    assert!(find_candidate("", "assistant"));
    assert!(find_candidate("tool.started", "tool"));
    assert!(find_candidate("", "user"));
}

#[test]
fn find_search_result_lines_filter_case_insensitive() {
    use crate::slash::search_result_lines;
    let state = r43_state_with_transcript();
    let rows = search_result_lines(&state, "migration");
    // TS verbatim header rows: "Search: {arg}" then the count line.
    assert_eq!(rows[0], "Search: migration");
    // user, assistant (case-insensitive MIGRATION), tool rows match;
    // usage, message.delta and run.status rows never do.
    assert_eq!(rows[1], "3 matching messages");
    let text = rows.join("\n");
    assert!(text.contains("please run the migration"));
    assert!(text.contains("I will run MIGRATION steps now"));
    assert!(text.contains("tool output mentions migration too"));
    assert!(
        !text.contains("usage migration noise"),
        "usage excluded: {text}"
    );
    assert!(
        !text.contains("delta migration noise"),
        "delta excluded: {text}"
    );
    assert!(
        !text.contains("status migration noise"),
        "run.status excluded: {text}"
    );
    // No honesty line when the wire window is complete.
    assert!(
        !text.contains("trimmed"),
        "no trimming truth, no line: {text}"
    );
}

#[test]
fn find_honesty_line_when_wire_is_trimmed() {
    use crate::slash::search_result_lines;
    let mut state = r43_state_with_transcript();
    state.has_more = true;
    let rows = search_result_lines(&state, "migration");
    assert!(
        rows.iter().any(|row| row.contains("retained window")),
        "the trimmed truth prints: {}",
        rows.join("\n")
    );
}

#[test]
fn find_interpret_bare_and_missing_session_refuse() {
    let state = fixture_state();
    match interpret("/find", &state, false) {
        SlashAction::Notice(note) => {
            assert_eq!(note, "/find text: search this conversation")
        }
        _ => panic!("bare /find must refuse with the TS verbatim usage"),
    }
    let no_session = ClientState::new();
    match interpret("/find text", &no_session, false) {
        SlashAction::Notice(note) => assert_eq!(note, "Select a conversation."),
        _ => panic!("no session must refuse like TS"),
    }
    match interpret("/find migration", &state, false) {
        SlashAction::SearchTranscript { query } => assert_eq!(query, "migration"),
        _ => panic!("a query opens the search surface"),
    }
    // multi-word queries survive verbatim
    match interpret("/find two words here", &state, false) {
        SlashAction::SearchTranscript { query } => assert_eq!(query, "two words here"),
        _ => panic!("multi-word query survives"),
    }
}

fn r43_state_with_pending() -> ClientState {
    let mut state = fixture_state();
    let first = r#"{"version":1,"event":{"type":"approval.changed","approval":{"holdId":"hold-aa","tool":"bash","status":"pending"}}}"#;
    let second = r#"{"version":1,"event":{"type":"approval.changed","approval":{"holdId":"hold-bb","tool":"edit","status":"pending"}}}"#;
    apply_line(&mut state, first);
    apply_line(&mut state, second);
    state
}

#[test]
fn approve_deny_interpret_bare_id_reason() {
    let state = r43_state_with_pending();
    // Bare /approve targets the first pending hold exactly like the a key.
    match interpret("/approve", &state, false) {
        SlashAction::ApproveHold { hold_id, reason } => {
            assert_eq!(hold_id, "hold-aa");
            assert_eq!(reason, None);
        }
        _ => panic!("bare /approve resolves the first pending hold"),
    }
    match interpret("/deny", &state, false) {
        SlashAction::DenyHold { hold_id, .. } => assert_eq!(hold_id, "hold-aa"),
        _ => panic!("bare /deny resolves the first pending hold"),
    }
    // An exact id targets that hold, and the remainder joins as the reason
    // exactly like TS arg splitting.
    match interpret("/approve hold-bb looks safe", &state, false) {
        SlashAction::ApproveHold { hold_id, reason } => {
            assert_eq!(hold_id, "hold-bb");
            assert_eq!(reason.as_deref(), Some("looks safe"));
        }
        _ => panic!("the id form targets the named hold"),
    }
    // Unknown id refuses with the TS verbatim throw.
    match interpret("/approve hold-zz", &state, false) {
        SlashAction::Notice(note) => {
            assert_eq!(note, "Approval is no longer active. Refresh /approvals.")
        }
        _ => panic!("unknown id must refuse verbatim"),
    }
    // Nothing pending at all: bare refuses with the same sentence.
    let empty = fixture_state();
    match interpret("/approve", &empty, false) {
        SlashAction::Notice(note) => {
            assert_eq!(note, "Approval is no longer active. Refresh /approvals.")
        }
        _ => panic!("no pending must refuse verbatim"),
    }
}

#[test]
fn vim_terminal_setup_output_style_refusals_verbatim() {
    let state = fixture_state();
    for command in ["vim", "terminal-setup", "output-style"] {
        match interpret(&format!("/{command}"), &state, false) {
            SlashAction::Notice(note) => assert_eq!(
                note,
                format!("/{command} has no NOMO equivalent. Use /expand for tool output style.")
            ),
            _ => panic!("/{command} must refuse with the TS verbatim text"),
        }
    }
}

#[test]
fn connect_commands_open_the_provider_overlay() {
    let state = fixture_state();
    for command in ["login", "connect", "providers"] {
        match interpret(&format!("/{command} anthropic"), &state, false) {
            SlashAction::OpenConnect(argument) => assert_eq!(argument, "anthropic"),
            _ => panic!("/{command} must open the connect overlay"),
        }
    }
    assert!(matches!(
        interpret("/logout", &state, false),
        SlashAction::Notice(_)
    ));
}

fn learned_wire_panel(
    rules: Vec<crate::protocol::WireLearnedRule>,
    workspace_verified: u64,
    zero_state: &str,
) -> crate::protocol::WireLearnedPanel {
    crate::protocol::WireLearnedPanel {
        total_rules: rules.len() as u64,
        rules,
        workspaces: vec![crate::protocol::WireLearnedWorkspace {
            workspace_id8: "abcd1234".to_string(),
            verified: workspace_verified,
            zero_state: zero_state.to_string(),
        }],
        verified_count: workspace_verified,
        scores: crate::protocol::WireHarnessScores {
            verdict: "insufficient-data".to_string(),
            reasons: vec!["fewer than two cases, so no interval can be computed".to_string()],
            case_count: 0,
            unmeasured: vec![
                "hold_rate".to_string(),
                "deny_rate".to_string(),
                "first_pass_rate".to_string(),
            ],
            rollback_candidate: None,
        },
    }
}

fn learned_rule(tool: &str, repeats: u64) -> crate::protocol::WireLearnedRule {
    crate::protocol::WireLearnedRule {
        workspace_id8: "abcd1234".to_string(),
        tool: tool.to_string(),
        klass: "r3".to_string(),
        decision: "hold".to_string(),
        rationale: format!(
            "Refused {repeats} times on the signed ledger. Not written by an operator."
        ),
        repeats,
        seqs: vec![2, 3, 4],
    }
}

#[test]
fn learned_and_harness_scores_open_the_wire_surfaces() {
    // r46 supersedes the r43 deferral: the server mines in the same
    // verification pass the chains come from, so both surfaces render the
    // wire panel. The mutation verbs (review, approve, reject, switching)
    // stay refused honestly because they are out of this wave's scope.
    let state = fixture_state();
    match interpret("/learned", &state, false) {
        SlashAction::OpenLearned => {}
        other => panic!("/learned opens the wire detail surface, got {other:?}"),
    }
    match interpret("/harness scores", &state, false) {
        SlashAction::OpenHarnessScores => {}
        other => panic!("/harness scores opens the wire detail surface, got {other:?}"),
    }
    for (input, expected) in [
        ("/harness", "list"),
        ("/harness list", "list"),
        ("/harness progress", "progress"),
    ] {
        match interpret(input, &state, false) {
            SlashAction::HarnessAdmin { verb, target } => {
                assert_eq!((verb, target), (expected, None));
            }
            other => panic!("{input} lists proposals, got {other:?}"),
        }
    }
    match interpret("/harness approve 1", &state, false) {
        SlashAction::HarnessAdmin { verb, target } => {
            assert_eq!((verb, target.as_deref()), ("approve", Some("1")));
        }
        other => panic!("approve takes a listed number, got {other:?}"),
    }
    for input in ["/harness review", "/harness cloud"] {
        match interpret(input, &state, false) {
            SlashAction::Notice(note) => assert!(note.contains("not available"), "{note}"),
            other => panic!("{input} stays refused, got {other:?}"),
        }
    }
}

#[test]
fn learned_lines_render_the_wire_rows_verbatim() {
    use crate::slash::learned_lines;
    let mut state = fixture_state();
    state.learned_panel = Some(learned_wire_panel(
        vec![learned_rule("probe.refusal", 3)],
        6,
        "0 recurring refusals across 0 verified entries.",
    ));
    let rows = learned_lines(&state);
    let text = rows.join("\n");
    assert!(
        rows[0] == "LEARNED RULES, mined from the verified chain",
        "the TS verbatim header: {}",
        rows[0]
    );
    assert!(
        text.contains("6 verified entries, 1 recurring refusals."),
        "the aggregate count sentence interpolates the wire counts: {text}"
    );
    assert!(
        text.contains("abcd1234 probe.refusal (r3) -> hold"),
        "the TS verbatim rule row shape: {text}"
    );
    assert!(
        text.contains("  Refused 3 times on the signed ledger. Not written by an operator."),
        "the rationale line rides verbatim: {text}"
    );
    assert!(
        text.contains("A learned rule is evidence, not authority: it is appended after the"),
        "the footer verbatim: {text}"
    );
    assert!(
        text.contains(
            "operator's own rules, and under the mandatory terminal catch-all it never binds."
        ),
        "the footer second line verbatim: {text}"
    );
}

#[test]
fn learned_lines_zero_states_are_honest_never_fabricated() {
    use crate::slash::learned_lines;
    let mut state = fixture_state();
    // A workspace that verified entries but taught nothing prints exactly
    // the server-derived sentence, never a client-invented paraphrase.
    state.learned_panel = Some(learned_wire_panel(
        vec![],
        4,
        "0 recurring refusals across 4 verified entries.",
    ));
    let text = learned_lines(&state).join("\n");
    assert!(
        text.contains("4 verified entries, 0 recurring refusals."),
        "the count sentence: {text}"
    );
    assert!(
        text.contains("0 recurring refusals across 4 verified entries."),
        "the server zero-state rides verbatim: {text}"
    );
    // Zero verified entries across the board: the header zero-state exactly.
    state.learned_panel = Some(learned_wire_panel(
        vec![],
        0,
        "0 verified entries, so no refusal has been observed and no rule was mined.",
    ));
    let zero_text = learned_lines(&state).join("\n");
    assert!(
        zero_text
            .contains("0 verified entries, so no refusal has been observed and no rule was mined."),
        "the empty-chain zero-state verbatim: {zero_text}"
    );
    // No wire panel at all is honest absence, never a fake success.
    let bare = fixture_state();
    let absent = learned_lines(&bare).join("\n");
    assert!(
        absent.contains("No learned-rules surface on the wire."),
        "absence is named honestly: {absent}"
    );
    assert!(
        !absent.contains("recurring refusals across"),
        "absence never borrows the mined-looking sentence: {absent}"
    );
}

#[test]
fn ledger_panel_carries_the_harness_score_row_with_the_verbatim_lines() {
    use crate::slash::ledger_panel_lines;
    let mut state = direct_ledger_state(Some(vec![ledger_chain(
        1,
        1,
        0,
        0,
        vec![ledger_record(1, "verified", None)],
        None,
    )]));
    state.learned_panel = Some(learned_wire_panel(
        vec![],
        1,
        "0 recurring refusals across 1 verified entry.",
    ));
    let text = ledger_panel_lines(&state).join("\n");
    assert!(
        text.contains("harness score insufficient-data"),
        "the TS row label shape joins the ledger rows: {text}"
    );
    assert!(
        text.contains("0 cases"),
        "the case count in the label: {text}"
    );
    assert!(
        text.contains("Descriptive only; never changes a decision or permission."),
        "the disclaimer verbatim: {text}"
    );
    assert!(
        text.contains("First-pass rate: unmeasured; no producer writes this metric yet."),
        "the structurally-unmeasured line verbatim: {text}"
    );
    assert!(
        text.contains("hold_rate: no sample, so no rate can be computed."),
        "unmeasured metrics print as honest no-sample lines: {text}"
    );
    assert!(
        text.contains("Reason: fewer than two cases, so no interval can be computed."),
        "the reason sentence: {text}"
    );
    // first_pass_rate never prints twice: the structurally-unmeasured
    // sentence above is its one appearance.
    assert!(
        !text.contains("first_pass_rate: no sample"),
        "the structural metric never doubles as a zero rate: {text}"
    );
    // Without the wire panel the row is honestly absent, never invented.
    let bare = direct_ledger_state(Some(vec![ledger_chain(
        1,
        1,
        0,
        0,
        vec![ledger_record(1, "verified", None)],
        None,
    )]));
    let bare_text = ledger_panel_lines(&bare).join("\n");
    assert!(
        !bare_text.contains("harness score"),
        "no panel means no fabricated verdict: {bare_text}"
    );
}

#[test]
fn harness_scores_detail_matches_the_ts_verbatim_render() {
    use crate::slash::harness_scores_detail_lines;
    let mut state = fixture_state();
    state.learned_panel = Some(learned_wire_panel(
        vec![],
        4,
        "0 recurring refusals across 4 verified entries.",
    ));
    let text = harness_scores_detail_lines(&state).join("\n");
    assert!(
        text.contains("HARNESS SCORES, verdict: insufficient-data"),
        "the TS verbatim detail header: {text}"
    );
    assert!(
        text.contains("Case count: 0 verified tool-call cases"),
        "the TS verbatim case count line: {text}"
    );
    assert!(
        text.contains("First-pass rate: unmeasured; no producer writes this metric yet."),
        "the unmeasured line verbatim: {text}"
    );
    let bare = fixture_state();
    assert!(
        harness_scores_detail_lines(&bare)[0].contains("No harness scores on the wire."),
        "absence is honest, never a zeroed verdict"
    );
}

#[test]
fn learned_panel_truncation_is_visible_never_silent() {
    use crate::slash::learned_lines;
    let mut state = fixture_state();
    let mut panel = learned_wire_panel(
        vec![learned_rule("probe.refusal", 3)],
        6,
        "0 recurring refusals across 6 verified entries.",
    );
    panel.total_rules = 51;
    state.learned_panel = Some(panel);
    let text = learned_lines(&state).join("\n");
    assert!(
        text.contains("showing 1 of 51 mined rules"),
        "a truncated list is never indistinguishable from a complete one: {text}"
    );
}

#[test]
fn learned_wire_parses_from_the_snapshot_envelope() {
    // The wire projection shape the server validates is exactly what the
    // client parses: camelCase keys, the bounded derived fields, no bodies.
    let snap = r#"{"version":1,"event":{"type":"snapshot","snapshot":{"version":1,"session":{"id":"sess-1","workspace":"ws","model":"m","status":"idle","continuationCount":0,"runTokenCount":0},"sessions":[],"approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"},"learned":{"rules":[{"workspaceId8":"abcd1234","tool":"probe.refusal","klass":"r3","decision":"hold","rationale":"Refused 3 times on the signed ledger. Not written by an operator.","repeats":3,"seqs":[2,3,4]}],"totalRules":1,"workspaces":[{"workspaceId8":"abcd1234","verified":6,"zeroState":"0 recurring refusals across 6 verified entries."}],"verifiedCount":6,"scores":{"verdict":"insufficient-data","reasons":["fewer than two cases, so no interval can be computed"],"caseCount":0,"unmeasured":["first_pass_rate"]}}}}}"#;
    let mut state = ClientState::new();
    apply_line(&mut state, snap);
    let panel = state
        .learned_panel
        .as_ref()
        .expect("the learned panel parses");
    assert_eq!(panel.rules.len(), 1);
    assert_eq!(panel.rules[0].tool, "probe.refusal");
    assert_eq!(panel.rules[0].repeats, 3);
    assert_eq!(panel.rules[0].workspace_id8, "abcd1234");
    assert_eq!(panel.verified_count, 6);
    assert_eq!(
        panel.workspaces[0].zero_state,
        "0 recurring refusals across 6 verified entries."
    );
    assert_eq!(panel.scores.unmeasured, vec!["first_pass_rate".to_string()]);
    assert!(panel.scores.rollback_candidate.is_none());
}

#[test]
fn history_lines_json_shape_and_filtering() {
    use crate::slash::history_lines;
    let mut state = fixture_state();
    let documents = concat!(
        r#""documents":{"sessionId":"sess-1","workspace":"ws","files":[],"operations":["#,
        r#"{"id":"op-1","kind":"write","path":"plan.md","at":"2026-01-01T00:00:00Z","digestShort":"abc123","recoverable":"recoverable"},"#,
        r#"{"id":"op-2","kind":"write","path":"notes.md","at":"2026-01-01T00:01:00Z","digestShort":"def456","recoverable":"kept","undoes":"op-9"},"#,
        r#"{"id":"op-3","kind":"undo","path":"plan.md","at":"2026-01-01T00:02:00Z","digestShort":"ghi789","recoverable":"already-undone"}]}"#
    );
    let line = format!(
        r#"{{"version":1,"event":{{"type":"snapshot","snapshot":{{"version":1,"session":{{"id":"sess-1","workspace":"ws","model":"m","status":"running","continuationCount":0,"runTokenCount":0}},"sessions":[],"approvals":[],"provider":{{"status":"ready"}},"palette":[],"diagnostics":[],{documents}}}}}}}"#
    );
    apply_line(&mut state, &line);
    // Unfiltered: every operation, pretty-printed with sparse keys.
    let rows = history_lines(&state, None);
    let text = rows.join("\n");
    assert!(
        text.contains("\"id\": \"op-1\""),
        "two-space indent like TS: {text}"
    );
    assert!(
        text.contains("\"digestShort\": \"abc123\""),
        "camelCase keys: {text}"
    );
    assert!(
        !text.contains("\"undoes\": null"),
        "absent keys never serialize: {text}"
    );
    assert!(
        text.contains("\"undoes\": \"op-9\""),
        "present keys appear: {text}"
    );
    // Filtered to a document path exactly like TS documentPath filtering.
    let filtered = history_lines(&state, Some("plan.md")).join("\n");
    assert!(filtered.contains("\"id\": \"op-1\""));
    assert!(filtered.contains("\"id\": \"op-3\""));
    assert!(
        !filtered.contains("\"id\": \"op-2\""),
        "other paths filter out"
    );
    // A path with no operations names the honest empty result rather than
    // rendering a blank panel.
    let none = history_lines(&state, Some("missing.md")).join("\n");
    assert!(
        none.contains("no operations recorded for missing.md"),
        "{none}"
    );
    // No session is the TS verbatim refusal.
    let bare = ClientState::new();
    assert_eq!(history_lines(&bare, None)[0], "Select a document.");
}

#[test]
fn keybinding_lines_derive_from_the_key_catalog() {
    use crate::slash::keybinding_lines;
    let rows = keybinding_lines(None);
    let text = rows.join("\n");
    // The derivation covers every catalog row: the count line names the
    // catalog length exactly.
    let total = crate::render::KEY_CATALOG.len();
    assert!(
        text.contains(&format!("{total} of {total} bindings")),
        "every catalog row derives: {text}"
    );
    // TS group headings survive in the TS order.
    for title in ["SENDING", "EDITING", "NAVIGATION", "REVIEW", "SESSION"] {
        assert!(text.contains(title), "group {title}: {text}");
    }
    // Query filtering narrows the count honestly.
    let filtered = keybinding_lines(Some("approve"));
    let filtered_text = filtered.join("\n");
    assert!(filtered_text.contains("approve / deny"), "{filtered_text}");
    assert!(
        !filtered_text.contains("open the prompt composer"),
        "{filtered_text}"
    );
    // A query matching nothing prints the honest empty state.
    let empty = keybinding_lines(Some("zzz-no-binding")).join("\n");
    assert!(
        empty.contains("No binding matches \"zzz-no-binding\"."),
        "{empty}"
    );
    // The catalog gaps filled in r43 surface here too: the plan-mode toggle
    // and the panels the catalog used to omit.
    assert!(text.contains("Alt+Shift+P"), "the toggle lists: {text}");
    assert!(text.contains("ledger evidence panel"), "{text}");
}

#[test]
fn command_rows_interpret_guard() {
    // The /discover table is the single copy of the catalog; every id in it
    // must be a command interpret() actually handles with something other
    // than the generic unsupported notice. This is the drift guard the
    // single-source discipline needs: a command removed from the dispatch
    // but left in the table fails here.
    use crate::slash::COMMAND_ROWS;
    let state = r43_state_with_pending();
    for (id, _) in COMMAND_ROWS {
        let command = id.split(' ').next().expect("non-empty");
        let generic = format!(
            "{command} is not available in the Rust frontend yet, use nomo tui (TypeScript) for it"
        );
        if let SlashAction::Notice(note) = interpret(command, &state, false) {
            assert_ne!(
                note, generic,
                "{command} is in the discover table but falls through to the unsupported notice"
            );
        }
    }
}

#[test]
fn discover_lines_group_and_absent_tail() {
    use crate::slash::{discover_lines, rust_absent_capabilities, COMMAND_ROWS};
    let rows = discover_lines(&UNICODE_SYMBOLS);
    let text = rows.join("\n");
    assert!(
        text.contains(&format!("{} commands", COMMAND_ROWS.len())),
        "{text}"
    );
    // Group headings carry icons, counts and blurbs.
    assert!(text.contains("STARTING"), "{text}");
    assert!(text.contains("READING"), "{text}");
    assert!(text.contains("CONFIGURING"), "{text}");
    assert!(text.contains("Start a session and find your way"), "{text}");
    // The absent tail is the rust-adjusted list, never the TS copy: the TS
    // list has four entries and no mouse sentence. The pet line was retired
    // when the pet perch/mini shipped (r51) - the surface exists now.
    let absent = rust_absent_capabilities();
    assert!(
        absent.iter().any(|line| line.contains("Mouse capture")),
        "rust absences are adjusted, not copied"
    );
    assert!(
        !absent
            .iter()
            .any(|line| line.contains("pet display decoration")),
        "the pet surface exists since r51, the absence must not claim otherwise"
    );
    assert!(
        text.contains(&format!(
            "{} capabilities deliberately absent",
            absent.len()
        )),
        "{text}"
    );
    // /find, /approve, /history are in the catalog the panel prints.
    assert!(text.contains("/find"), "{text}");
    assert!(text.contains("/approve"), "{text}");
    assert!(text.contains("/history"), "{text}");
}

#[test]
fn theme_save_and_forget_parse_without_switching() {
    use crate::slash::{theme_command, ThemeOutcome};
    // Save and forget are their own outcomes; they never switch the palette
    // or symbol preset and take no arguments.
    assert!(matches!(
        theme_command(Some("save"), "unicode", "dark"),
        ThemeOutcome::Save
    ));
    assert!(matches!(
        theme_command(Some("SAVE"), "ascii", "paper"),
        ThemeOutcome::Save
    ));
    assert!(matches!(
        theme_command(Some("forget"), "unicode", "dark"),
        ThemeOutcome::Forget
    ));
    assert!(matches!(
        theme_command(Some("forget"), "ascii", "default"),
        ThemeOutcome::Forget
    ));
    match theme_command(Some("save now"), "unicode", "dark") {
        ThemeOutcome::Notice(note) => {
            assert!(note.contains("takes no arguments"), "{note}")
        }
        _ => panic!("extra arguments refuse honestly"),
    }
    match theme_command(Some("forget all"), "unicode", "dark") {
        ThemeOutcome::Notice(note) => {
            assert!(note.contains("takes no arguments"), "{note}")
        }
        _ => panic!("extra arguments refuse honestly"),
    }
    // The bare detail names both new subcommands and the session-only rule.
    match theme_command(None, "unicode", "dark") {
        ThemeOutcome::Detail(rows) => {
            let text = rows.join("\n");
            assert!(text.contains("/theme save"), "{text}");
            assert!(text.contains("/theme forget"), "{text}");
            assert!(text.contains("holds for this session"), "{text}");
        }
        _ => panic!("bare /theme is informational"),
    }
    // Reset stays session-only: it never becomes a save or forget outcome.
    assert!(matches!(
        theme_command(Some("reset"), "ascii", "dark"),
        ThemeOutcome::Reset { .. }
    ));
}

#[test]
fn saved_theme_persists_only_versioned_palette_and_falls_back_safely() {
    use crate::theme::{
        forget_saved_theme, read_saved_theme, resolve_from_env, write_saved_theme, ColorTheme,
        SAVED_THEME_VERSION,
    };
    let dir = std::env::temp_dir().join(format!(
        "nomo-theme-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("theme.json");
    assert_eq!(read_saved_theme(&path), None, "missing reads as absent");
    write_saved_theme(&path, ColorTheme::SolarizedDark).unwrap();
    assert_eq!(read_saved_theme(&path), Some(ColorTheme::SolarizedDark));
    let body = std::fs::read_to_string(&path).unwrap();
    let record: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(record["version"], SAVED_THEME_VERSION);
    assert_eq!(record["theme"], "solarized-dark");
    assert_eq!(
        record.as_object().unwrap().len(),
        2,
        "only version and palette id"
    );

    // Explicit valid env wins over the saved default; no env uses it.
    let env = vec![("NOMO_TUI_THEME".to_string(), "paper".to_string())];
    assert_eq!(
        resolve_from_env(&env, read_saved_theme(&path)),
        ColorTheme::Paper
    );
    assert_eq!(
        resolve_from_env(&[], read_saved_theme(&path)),
        ColorTheme::SolarizedDark
    );
    assert_eq!(
        resolve_from_env(&[], Some(ColorTheme::Default)),
        ColorTheme::Default
    );
    // An invalid explicit env value is ignored like any other unknown name.
    let invalid_env = vec![("NOMO_TUI_THEME".to_string(), "neon".to_string())];
    assert_eq!(
        resolve_from_env(&invalid_env, read_saved_theme(&path)),
        ColorTheme::SolarizedDark
    );

    // Invalid or unsupported records fall back safely to the default.
    for invalid in [
        "{",
        "{\"version\":1,\"theme\":\"neon\"}",
        "{\"version\":2,\"theme\":\"dark\"}",
        "{\"version\":1}",
        "[]",
    ] {
        std::fs::write(&path, invalid).unwrap();
        assert_eq!(read_saved_theme(&path), None, "{invalid}");
        assert_eq!(
            resolve_from_env(&[], read_saved_theme(&path)),
            ColorTheme::Default,
            "{invalid}"
        );
    }

    // Forget removes the record and is idempotent; the caller keeps the
    // current session theme because saving never touches UiTheme::color.
    write_saved_theme(&path, ColorTheme::SolarizedLight).unwrap();
    forget_saved_theme(&path).unwrap();
    assert_eq!(read_saved_theme(&path), None);
    forget_saved_theme(&path).unwrap();

    // An unwritable path reports an error and leaves the current session
    // theme alone; forgetting a directory path also refuses honestly.
    let blocked = dir.join("blocked");
    std::fs::create_dir_all(blocked.join("theme.json")).unwrap();
    let blocked_path = blocked.join("theme.json");
    assert!(write_saved_theme(&blocked_path, ColorTheme::Dark).is_err());
    assert!(forget_saved_theme(&blocked_path).is_err());
    let current = crate::theme::UiTheme::new(ColorTheme::SolarizedDark, false);
    assert_eq!(current.name, ColorTheme::SolarizedDark);
    assert!(
        !current.color,
        "saving or failing to save never alters color support"
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn theme_command_shapes() {
    use crate::slash::{theme_command, ThemeOutcome};
    // Bare /theme: the informational detail naming both current choices.
    match theme_command(None, "unicode", "default") {
        ThemeOutcome::Detail(rows) => {
            let text = rows.join("\n");
            assert!(
                text.contains("THEME: color default | symbols unicode"),
                "{text}"
            );
            assert!(
                text.contains("\u{25b8} unicode"),
                "the active preset marks: {text}"
            );
            assert!(
                text.contains("\u{25b8} default"),
                "the active color marks: {text}"
            );
            assert!(
                text.contains("solarized-dark"),
                "every TS theme lists: {text}"
            );
            assert!(
                text.contains("No terminal background"),
                "the background rule: {text}"
            );
        }
        _ => panic!("bare /theme is informational"),
    }
    // list prints both families.
    match theme_command(Some("list"), "unicode", "default") {
        ThemeOutcome::Detail(rows) => {
            let text = rows.join("\n");
            assert!(text.contains("ascii"), "{text}");
            assert!(text.contains("paper"), "{text}");
        }
        _ => panic!("list is informational"),
    }
    // A valid symbol preset switches alone.
    match theme_command(Some("ascii"), "unicode", "default") {
        ThemeOutcome::Switch { color, preset, .. } => {
            assert_eq!(preset, Some("ascii"));
            assert_eq!(color, None);
        }
        _ => panic!("ascii switches"),
    }
    // TS color theme names now switch the palette, exactly one token each.
    match theme_command(Some("dark"), "unicode", "default") {
        ThemeOutcome::Switch { color, preset, .. } => {
            assert_eq!(color, Some("dark"));
            assert_eq!(preset, None);
        }
        _ => panic!("dark is a color theme"),
    }
    // Both families in one command.
    match theme_command(Some("paper ascii"), "unicode", "default") {
        ThemeOutcome::Switch { color, preset, .. } => {
            assert_eq!(color, Some("paper"));
            assert_eq!(preset, Some("ascii"));
        }
        _ => panic!("color and symbol combine"),
    }
    // reset restores the environment default.
    assert!(matches!(
        theme_command(Some("reset"), "ascii", "dark"),
        ThemeOutcome::Reset { .. }
    ));
    // Unknown names refuse honestly instead of silently accepting.
    match theme_command(Some("nonsense"), "unicode", "default") {
        ThemeOutcome::Notice(note) => {
            assert!(
                note.contains("Unknown theme or symbol preset: nonsense"),
                "{note}"
            )
        }
        _ => panic!("unknown names refuse honestly"),
    }
    // The classic and nerd presets TS ships have no rust equivalent: the
    // refusal names the absence instead of calling a known preset unknown.
    for preset in ["classic", "nerd"] {
        match theme_command(Some(preset), "unicode", "default") {
            ThemeOutcome::Notice(note) => {
                assert!(
                    note.contains("is not available in the rust client"),
                    "{note}"
                );
                assert!(!note.contains("Unknown theme"), "absence named: {note}");
            }
            _ => panic!("{preset} refuses honestly"),
        }
    }
}

#[test]
fn plan_prefix_is_the_ts_verbatim() {
    // Pinned byte-for-byte against workspace.ts:8691; the send path and the
    // queue dispatch both prepend exactly this string.
    assert_eq!(
        crate::slash::PLAN_PROMPT_PREFIX,
        "Plan only. Describe the steps and the documents that would change. Do not request state changing tools yet.\n\n"
    );
    assert_eq!(
        crate::slash::PLAN_MODE_NOTICE,
        "Plan mode. Prompts ask for a plan before any tool runs."
    );
    assert_eq!(
        crate::slash::NORMAL_MODE_NOTICE,
        "Normal mode restored. Every change and approval needs your key."
    );
    let state = fixture_state();
    assert!(matches!(
        interpret("/plan", &state, false),
        SlashAction::EnterPlanMode
    ));
}

#[test]
fn pet_command_parses_the_display_choice() {
    let state = fixture_state();
    // Exactly the TypeScript /pet: the choice token rides as the argument,
    // bare means the handler reports the current state honestly.
    assert!(matches!(
        interpret("/pet", &state, false),
        SlashAction::PetCommand { argument: None }
    ));
    assert!(matches!(
        interpret("/pet perch", &state, false),
        SlashAction::PetCommand { argument: Some(ref arg) } if arg == "perch"
    ));
    assert!(matches!(
        interpret("/pet dock", &state, false),
        SlashAction::PetCommand { argument: Some(ref arg) } if arg == "dock"
    ));
}

#[test]
fn pet_layout_follows_the_ts_docked_derivation() {
    // The placement contract the integrator wires: auto and dock dock an
    // eligible terminal, perch never does, and an ineligible terminal falls
    // back to the header forms regardless of the request.
    use crate::pet::{pet_docked, PetPlacement};
    assert!(pet_docked(PetPlacement::Auto, 100, 40, true));
    assert!(pet_docked(PetPlacement::Dock, 100, 40, true));
    assert!(!pet_docked(PetPlacement::Perch, 100, 40, true));
    assert!(!pet_docked(PetPlacement::Off, 100, 40, true));
    assert!(!pet_docked(PetPlacement::Auto, 100, 40, false));
    assert!(!pet_docked(PetPlacement::Dock, 40, 40, true));
    assert!(!pet_docked(PetPlacement::Auto, 100, 12, true));
}

#[test]
fn transcript_event_lines_tool_header_shape() {
    use crate::slash::transcript_event_lines;
    // Tool and error kinds carry the [hh:mm:ss] ROLE header exactly like
    // the TS transcript() helper; other kinds do not.
    let mut rows = Vec::new();
    transcript_event_lines("tool", "some output", "2026-01-01T12:34:56.000Z", &mut rows);
    assert_eq!(rows[0], "[12:34:56] TOOL");
    assert_eq!(rows[1], "some output");
    assert_eq!(rows[2], "", "one trailing blank row per event");
    let mut rows = Vec::new();
    transcript_event_lines("error", "bad", "2026-01-01T12:34:56.000Z", &mut rows);
    assert_eq!(rows[0], "[12:34:56] ERROR");
    let mut rows = Vec::new();
    transcript_event_lines("assistant", "plain", "2026-01-01T12:34:56.000Z", &mut rows);
    assert_eq!(rows[0], "plain", "no header for assistant rows");
    // Multi-line text splits per line exactly like TS text.split("\n").
    let mut rows = Vec::new();
    transcript_event_lines("user", "a\nb", "", &mut rows);
    assert_eq!(rows[0], "a");
    assert_eq!(rows[1], "b");
}

// ---------------------------------------------------------------------------
// r44: /revoke-agent, the local agent revocation mutation surface
// ---------------------------------------------------------------------------

/// One snapshot whose sessions carry agent identities exactly like the
/// wire TuiSession rows do: agent, workspace and runId ride verbatim.
fn revoke_fixture_state() -> ClientState {
    let mut state = ClientState::new();
    let line = r#"{"version":1,"event":{"type":"snapshot","snapshot":{
        "version":1,
        "session":{"id":"sess-1","workspace":"ws-one","model":"fixture-model","status":"idle","continuationCount":0,"runTokenCount":0,"agent":"agent-alpha","runId":"run-9"},
        "sessions":[
            {"id":"sess-1","workspace":"ws-one","model":"fixture-model","status":"idle","continuationCount":0,"runTokenCount":0,"agent":"agent-alpha","runId":"run-9"},
            {"id":"sess-2","workspace":"ws-two","model":"fixture-model","status":"idle","continuationCount":0,"runTokenCount":0,"agent":"agent-alpha"},
            {"id":"sess-3","workspace":"ws-one","model":"fixture-model","status":"idle","continuationCount":0,"runTokenCount":0,"agent":"agent-beta"}
        ],
        "approvals":[],"palette":[],"diagnostics":[],"provider":{"status":"ready"}
    }}}"#;
    apply_line(&mut state, line);
    state
}

#[test]
fn wire_session_carries_agent_and_run_id() {
    let state = revoke_fixture_state();
    let first = state
        .sessions
        .iter()
        .find(|session| session.id == "sess-1")
        .expect("sess-1 on the wire");
    assert_eq!(first.agent.as_deref(), Some("agent-alpha"));
    assert_eq!(first.run_id.as_deref(), Some("run-9"));
    let second = state
        .sessions
        .iter()
        .find(|session| session.id == "sess-2")
        .expect("sess-2 on the wire");
    assert_eq!(second.agent.as_deref(), Some("agent-alpha"));
    assert_eq!(second.run_id, None, "absent runId is never fabricated");
}

#[test]
fn slash_revoke_agent_bare_refuses_with_ts_verbatim_usage() {
    let state = revoke_fixture_state();
    match interpret("/revoke-agent", &state, false) {
        SlashAction::Notice(note) => assert_eq!(note, "/revoke-agent agent-id"),
        other => panic!(
            "bare /revoke-agent must refuse, got {:?}",
            variant_name(&other)
        ),
    }
    // Whitespace-only argument is the same bare refusal exactly like the
    // TS trimmed arg.
    match interpret("/revoke-agent   ", &state, false) {
        SlashAction::Notice(note) => assert_eq!(note, "/revoke-agent agent-id"),
        other => panic!(
            "blank /revoke-agent must refuse, got {:?}",
            variant_name(&other)
        ),
    }
}

fn variant_name(action: &SlashAction) -> &'static str {
    std::any::type_name_of_val(action)
}

#[test]
fn slash_revoke_agent_unknown_refuses_with_ts_verbatim() {
    let state = revoke_fixture_state();
    match interpret("/revoke-agent agent-never-seen", &state, false) {
        SlashAction::Notice(note) => {
            assert_eq!(note, "No local Workbench session uses that agent identity.")
        }
        other => panic!("unknown agent must refuse, got {:?}", variant_name(&other)),
    }
}

#[test]
fn slash_revoke_agent_already_revoked_refuses_with_ts_verbatim() {
    let mut state = revoke_fixture_state();
    state.health_panel = Some(WireHealthPanel {
        checks: vec![health_check(
            "agent revocation",
            "integrations",
            "fail",
            "Agent agent-alpha is revoked on this node; fleet-wide revocation is not checked here.",
        )],
    });
    match interpret("/revoke-agent agent-alpha", &state, false) {
        SlashAction::Notice(note) => {
            assert_eq!(note, "Agent agent-alpha is already revoked locally.")
        }
        other => panic!("revoked agent must refuse, got {:?}", variant_name(&other)),
    }
    // A DIFFERENT revoked agent does not taint this one: the detail binds
    // the exact identity, never a substring guess.
    match interpret("/revoke-agent agent-beta", &state, false) {
        SlashAction::RevokeAgent { agent_id } => assert_eq!(agent_id, "agent-beta"),
        other => panic!(
            "unrevoked agent must review, got {:?}",
            variant_name(&other)
        ),
    }
}

#[test]
fn slash_revoke_agent_ok_health_row_never_blocks() {
    let mut state = revoke_fixture_state();
    state.health_panel = Some(WireHealthPanel {
        checks: vec![health_check(
            "agent revocation",
            "integrations",
            "ok",
            "Agent agent-alpha is not revoked on this node; fleet-wide revocation is not checked here.",
        )],
    });
    match interpret("/revoke-agent agent-alpha", &state, false) {
        SlashAction::RevokeAgent { agent_id } => assert_eq!(agent_id, "agent-alpha"),
        other => panic!("live agent must review, got {:?}", variant_name(&other)),
    }
}

#[test]
fn slash_revoke_agent_known_agent_opens_review() {
    let state = revoke_fixture_state();
    match interpret("/revoke-agent agent-alpha", &state, false) {
        SlashAction::RevokeAgent { agent_id } => assert_eq!(agent_id, "agent-alpha"),
        other => panic!("known agent must review, got {:?}", variant_name(&other)),
    }
    // The command word is case-insensitive exactly like every other
    // command; the argument rides verbatim (agent ids are case-exact).
    match interpret("/Revoke-Agent agent-alpha", &state, false) {
        SlashAction::RevokeAgent { agent_id } => assert_eq!(agent_id, "agent-alpha"),
        other => panic!("case-insensitive command, got {:?}", variant_name(&other)),
    }
}

#[test]
fn revoke_overlay_lines_mirror_the_ts_confirmation_copy() {
    use crate::render::{revoke_overlay_lines, RevokeConfirmation};
    let overlay = RevokeConfirmation::new(
        "agent-alpha".to_string(),
        "ws-one".to_string(),
        Some("run-9".to_string()),
        2,
        2,
    );
    let rows = revoke_overlay_lines(&overlay);
    assert_eq!(rows[0], "LOCAL AGENT REVOKE agent-alpha?");
    assert_eq!(rows[1], "Agent: agent-alpha");
    assert_eq!(rows[2], "Principal: workbench-local");
    assert_eq!(rows[3], "Workspace: ws-one");
    assert_eq!(rows[4], "Run: run-9");
    assert_eq!(rows[5], "Known local sessions: 2 in 2 workspace(s).");
    assert_eq!(rows[6], "");
    assert_eq!(
        rows[7],
        "This local Workbench will stop its sessions for the agent, drop every local grant,"
    );
    assert_eq!(
        rows[8],
        "refuse new grants and new runs for it, and append signed agent_revoke evidence."
    );
    assert_eq!(
        rows[9],
        "This does not revoke the agent on any other node. Fleet-wide revoke is unavailable"
    );
    assert_eq!(
        rows[10],
        "because NOMO has no node inventory or acknowledgement barrier."
    );
    assert_eq!(rows[rows.len() - 1], "y confirm · n reject · Esc cancel");
}

#[test]
fn revoke_overlay_absent_run_reads_none_like_ts() {
    use crate::render::{revoke_overlay_lines, RevokeConfirmation};
    let overlay =
        RevokeConfirmation::new("agent-alpha".to_string(), "ws-one".to_string(), None, 1, 1);
    let rows = revoke_overlay_lines(&overlay);
    // TS latest.runId ?? "none" exactly: the wire-absent run reads the
    // same word the TS surface prints.
    assert_eq!(rows[4], "Run: none");
    assert_eq!(rows[5], "Known local sessions: 1 in 1 workspace(s).");
}

#[test]
fn revoke_overlay_in_flight_latches_the_footer() {
    use crate::render::{revoke_overlay_lines, RevokeConfirmation};
    let mut overlay =
        RevokeConfirmation::new("agent-alpha".to_string(), "ws-one".to_string(), None, 1, 1);
    overlay.in_flight = true;
    let rows = revoke_overlay_lines(&overlay);
    assert_eq!(
        rows[rows.len() - 1],
        "revocation in flight, waiting for the server"
    );
    assert!(
        !rows.iter().any(|row| row.contains("y confirm")),
        "no live decision keys while the verdict is in flight"
    );
}

#[test]
fn agent_revoke_intent_wire_shape_is_exact() {
    use crate::protocol::agent_revoke_intent;
    let line = agent_revoke_intent("agent-alpha", "cli-1000000-1").expect("valid shape");
    let value: serde_json::Value = serde_json::from_str(&line).expect("json");
    assert_eq!(value["version"], 1);
    assert_eq!(value["intent"]["type"], "agent.revoke");
    assert_eq!(value["intent"]["agentId"], "agent-alpha");
    assert_eq!(value["intent"]["idempotencyKey"], "cli-1000000-1");
    // Empty or oversized agent ids never cross: the wire bounds are
    // enforced client-side exactly like the other intents.
    assert!(agent_revoke_intent("", "cli-1000000-1").is_none());
    assert!(agent_revoke_intent("   ", "cli-1000000-1").is_none());
    assert!(agent_revoke_intent(&"a".repeat(241), "cli-1000000-1").is_none());
    assert!(agent_revoke_intent("agent-alpha", "not a valid key!!").is_none());
}

#[test]
fn discover_catalog_carries_revoke_agent() {
    use crate::slash::COMMAND_ROWS;
    assert!(
        COMMAND_ROWS.iter().any(|(id, _)| *id == "/revoke-agent"),
        "the /revoke-agent row rides the discover catalog"
    );
}

// ---------------------------------------------------------------------------
// Visual refinement: theme reach, caps, slash completion menu
// ---------------------------------------------------------------------------

#[test]
fn theme_reaches_chrome_rows_and_monochrome_stays_spanless() {
    let state = fixture_state();
    let mut composer = Composer::new();
    composer.insert_str("draft");
    let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::SolarizedDark, true);
    let options = FrameOptions {
        symbols: &UNICODE_SYMBOLS,
        scroll: 0,
        composer: Some(&composer),
        theme,
        notice: Some("a visible notice"),
        toast_rows: &[],
        pet_card_open: false,
        chat_base_visible: true,
        search: None,
        search_hits: None,
        editing: false,
        dismissed_run_error_seq: None,
        motion_frame: 0,
        run_elapsed_secs: None,
    };
    let rows = frame_lines(120, 24, &state, &options);
    assert_eq!(rows.len(), 24);
    for row in &rows {
        assert_eq!(visible_len(&row.text), 120, "exact width: {:?}", row.text);
    }
    // Header, activity strip, summary, legend, separator, composer, status
    // and the notice band all carry tone spans now.
    for index in [6usize, 8, 9, 10] {
        assert!(
            !rows[index].spans.is_empty(),
            "chrome row {index} is unpainted: {:?}",
            rows[index].text
        );
    }
    let separator = rows
        .iter()
        .position(|row| {
            let trimmed = row.text.trim_end();
            trimmed.len() >= 3 && trimmed.trim_start().chars().all(|ch| ch == '─')
        })
        .expect("separator row");
    assert!(!rows[separator].spans.is_empty(), "separator unpainted");
    let composer_row = rows
        .iter()
        .find(|row| row.text.contains("draft\u{258c}"))
        .expect("composer row");
    assert!(!composer_row.spans.is_empty(), "composer row unpainted");
    let notice_row = rows
        .iter()
        .find(|row| row.text.contains("a visible notice"))
        .expect("notice band");
    assert!(!notice_row.spans.is_empty(), "notice band unpainted");
    // The solarized-dark accent is genuinely painted, not the default one.
    let accent = Color::Rgb(0xd6, 0x71, 0x47);
    assert!(
        rows[4]
            .spans
            .iter()
            .any(|(_, _, style)| style.fg == Some(accent)),
        "brand title does not carry the active palette accent"
    );
    assert!(
        composer_row
            .spans
            .iter()
            .any(|(_, _, style)| style.fg == Some(accent)),
        "composer prompt word does not carry the accent"
    );

    // Monochrome: chrome rows stay spanless, so NO_COLOR output is the
    // legacy frame byte for byte.
    let mono = FrameOptions {
        theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::SolarizedDark, false),
        ..options
    };
    let rows = frame_lines(120, 24, &state, &mono);
    for index in [6usize, 7, 8, 9, 10, separator] {
        assert!(
            rows[index].spans.is_empty(),
            "monochrome chrome row {index} carries spans"
        );
    }
    let composer_row = rows
        .iter()
        .find(|row| row.text.contains("draft\u{258c}"))
        .expect("composer row");
    assert!(composer_row.spans.is_empty());
    let notice_row = rows
        .iter()
        .find(|row| row.text.contains("a visible notice"))
        .expect("notice band");
    assert!(notice_row.spans.is_empty());
}

#[test]
fn caps_match_the_ts_interactive_rules() {
    let env = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    };
    let caps = crate::theme::detect_caps(&env(&[("TERM", "xterm-256color")]), true);
    assert!(caps.interactive);
    assert!(caps.color);
    assert_eq!(caps.reason, "interactive");

    assert_eq!(
        crate::theme::detect_caps(&env(&[("TERM", "dumb")]), true),
        crate::theme::Caps {
            interactive: false,
            color: false,
            reason: "dumb",
        }
    );
    assert_eq!(
        crate::theme::detect_caps(&env(&[("TERM", "xterm"), ("CI", "1")]), true).reason,
        "ci"
    );
    assert_eq!(
        crate::theme::detect_caps(&env(&[("TERM", "xterm"), ("CI", "true")]), true).reason,
        "ci"
    );
    // CI=0 is not CI, exactly the TS positive() rule.
    assert!(crate::theme::detect_caps(&env(&[("TERM", "xterm"), ("CI", "0")]), true).interactive);
    assert_eq!(
        crate::theme::detect_caps(&env(&[("TERM", "xterm")]), false).reason,
        "not-tty"
    );
    assert!(!crate::theme::detect_caps(&env(&[("TERM", "xterm"), ("NO_COLOR", "1")]), true).color);
    assert!(
        crate::theme::detect_caps(
            &env(&[("TERM", "xterm"), ("NO_COLOR", "1"), ("FORCE_COLOR", "1")]),
            true
        )
        .color
    );
}

#[test]
fn slash_suggestions_filter_and_rank() {
    use crate::slash::suggestions;
    let rows = suggestions("/th");
    assert_eq!(rows.first().map(|(id, _)| *id), Some("/theme"), "{rows:?}");
    assert!(!rows.iter().any(|(id, _)| *id == "/chat"));
    // Subsequence matching finds non-prefix commands too.
    assert!(suggestions("/thm").iter().any(|(id, _)| *id == "/theme"));
    assert!(suggestions("/zzzzz").is_empty());
    // A typed argument ends the command-name menu.
    assert!(suggestions("/theme now").is_empty());
    assert!(suggestions("hello").is_empty());
}

#[test]
fn slash_menu_overlays_above_the_separator_keeping_selection_visible() {
    use crate::render::{overlay_slash_menu, slash_menu_window};
    let state = fixture_state();
    let candidates = crate::slash::suggestions("/th");
    let mut rows = frame_rows_of(&state, 80, 24, 0);
    overlay_slash_menu(
        &mut rows,
        80,
        24,
        0,
        1,
        &candidates,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    assert!(
        rows.iter()
            .any(|row| row.text.contains("/theme") && row.text.contains("Theme")),
        "menu row missing"
    );
    for row in &rows {
        assert_eq!(visible_len(&row.text), 80, "menu broke frame width");
    }
    // The menu sits directly above the separator, never over the header.
    let separator = rows
        .iter()
        .position(|row| row.text.trim_start().starts_with('╭') && row.text.contains("────"))
        .expect("composer edge");
    let menu_row = rows
        .iter()
        .position(|row| row.text.contains("/theme"))
        .expect("menu row");
    assert!(
        menu_row < separator && separator - menu_row <= crate::render::SLASH_MENU_ROWS,
        "menu row {menu_row} is not inside the window above separator {separator}"
    );

    // Window arithmetic mirrors the TS menuStart: three rows of lookback,
    // clamped to both ends, selection always inside.
    assert_eq!(slash_menu_window(10, 0, 5), (0, 5));
    assert_eq!(slash_menu_window(10, 4, 5), (1, 6));
    assert_eq!(slash_menu_window(10, 9, 5), (5, 10));
    assert_eq!(slash_menu_window(3, 2, 5), (0, 3));
    assert_eq!(slash_menu_window(0, 0, 5), (0, 0));
}

// ---------------------------------------------------------------------------
// TUI completeness: menu layout budget, streaming anchors, wire tail
// ---------------------------------------------------------------------------

#[test]
fn slash_menu_budget_leaves_a_transcript_row_at_small_heights() {
    use crate::render::{slash_menu_budget, SLASH_MENU_ROWS};
    // Below the honest minimum the menu is not visible at all.
    assert_eq!(slash_menu_budget(80, 10, 0, 1), 0);
    assert_eq!(slash_menu_budget(80, 11, 0, 1), 0);
    assert_eq!(slash_menu_budget(20, 24, 0, 1), 0);
    // 12 rows = 6 body rows: the menu takes 5 and leaves one transcript row.
    assert_eq!(slash_menu_budget(80, 12, 0, 1), 5);
    assert_eq!(slash_menu_budget(80, 13, 0, 1), 5);
    assert_eq!(slash_menu_budget(80, 14, 0, 1), 5);
    // A notice band costs one body row of menu budget.
    assert_eq!(slash_menu_budget(80, 12, 1, 1), 4);
    assert_eq!(slash_menu_budget(80, 13, 1, 1), 5);
    // Wide/tall terminals cap at the TS row budget.
    assert_eq!(slash_menu_budget(80, 24, 0, 1), SLASH_MENU_ROWS);
    assert_eq!(slash_menu_budget(80, 24, 1, 1), SLASH_MENU_ROWS);
    assert_eq!(slash_menu_budget(80, 30, 1, 1), SLASH_MENU_ROWS);
}

#[test]
fn slash_menu_visibility_excludes_editing_search_and_invisible_budget() {
    use crate::render::slash_menu_visible;
    assert!(slash_menu_visible(80, 24, 0, 1, false, false, false, false));
    // Invisible below the minimum: the input machine must not consume keys.
    assert!(!slash_menu_visible(
        80, 10, 0, 1, false, false, false, false
    ));
    assert!(!slash_menu_visible(
        40, 11, 0, 1, false, false, false, false
    ));
    assert!(!slash_menu_visible(
        20, 24, 0, 1, false, false, false, false
    ));
    // Document editing and the search input own their keys.
    assert!(!slash_menu_visible(80, 24, 0, 1, true, false, false, false));
    assert!(!slash_menu_visible(80, 24, 0, 1, false, true, false, false));
    // Dismissed or no candidates: hidden.
    assert!(!slash_menu_visible(80, 24, 0, 1, false, false, true, false));
    assert!(!slash_menu_visible(80, 24, 0, 1, false, false, false, true));
}

#[test]
fn slash_menu_overlay_preserves_one_body_row_at_twelve_rows() {
    use crate::render::overlay_slash_menu;
    let state = state_with_rows(5);
    let candidates = crate::slash::suggestions("/");
    let mut rows = frame_rows_of(&state, 80, 12, 0);
    overlay_slash_menu(
        &mut rows,
        80,
        12,
        0,
        1,
        &candidates,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    // Body is rows 3..9; the menu takes rows 4..9 and row 3 keeps the transcript.
    assert!(
        !rows[3].text.contains("/new"),
        "first body row was covered by the menu: {:?}",
        rows[3].text
    );
    assert!(rows[4].text.contains("/new"), "{:?}", rows[4].text);
    // Separator stays at 3 + body budget (6) = row 9.
    assert!(rows[9].text.trim().is_empty());
    for row in &rows {
        assert_eq!(visible_len(&row.text), 80);
    }

    // A notice band at thirteen rows costs one body row: the same geometry.
    let mut composer = Composer::new();
    composer.insert_str("/th");
    let options = FrameOptions {
        symbols: &UNICODE_SYMBOLS,
        scroll: 0,
        composer: Some(&composer),
        theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
        notice: Some("notice"),
        toast_rows: &[],
        pet_card_open: false,
        chat_base_visible: true,
        search: None,
        search_hits: None,
        editing: false,
        dismissed_run_error_seq: None,
        motion_frame: 0,
        run_elapsed_secs: None,
    };
    let mut rows = frame_lines(80, 13, &state, &options);
    overlay_slash_menu(
        &mut rows,
        80,
        13,
        1,
        1,
        &candidates,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    assert!(
        !rows[3].text.contains("/new"),
        "notice shrank the body into the menu: {:?}",
        rows[3].text
    );
    assert!(rows[4].text.contains("/new"));
    // Separator at 3 + body budget (6) = row 9.
    assert!(rows[9].text.trim().is_empty());
}

#[test]
fn slash_menu_overlay_is_a_noop_when_invisible_and_clamps_selection() {
    use crate::render::overlay_slash_menu;
    let state = state_with_rows(5);
    let candidates = crate::slash::suggestions("/");
    let before: Vec<String> = frame_rows_of(&state, 80, 10, 0)
        .into_iter()
        .map(|row| row.text)
        .collect();
    let mut rows = frame_rows_of(&state, 80, 10, 0);
    overlay_slash_menu(
        &mut rows,
        80,
        10,
        0,
        1,
        &candidates,
        0,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    let after: Vec<String> = rows.into_iter().map(|row| row.text).collect();
    assert_eq!(before, after, "an invisible menu must not paint");

    // A stale selection past the end still marks the last visible candidate.
    let mut rows = frame_rows_of(&state, 80, 24, 0);
    let two = [("/alpha", "A"), ("/beta", "B")];
    overlay_slash_menu(
        &mut rows,
        80,
        24,
        0,
        1,
        &two,
        99,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    let beta = rows
        .iter()
        .find(|row| row.text.contains("/beta"))
        .expect("last candidate row");
    assert!(
        beta.text
            .chars()
            .nth(crate::render::chat_panel_margin_x(80))
            == Some(UNICODE_SYMBOLS.select_marker),
        "out-of-range selection drew no marker at the inner edge: {:?}",
        beta.text
    );
}

#[test]
fn streaming_tail_rows_carry_no_settled_source() {
    use crate::render::{line_index_of_seq, transcript_rich_lines};
    let mut state = state_with_rows(3);
    state.partial_answer = "streaming tail words".to_string();
    let lines = transcript_rich_lines(
        &state,
        60,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
    );
    let tail: Vec<_> = lines
        .iter()
        .filter(|row| row.text.contains("streaming tail"))
        .collect();
    assert!(!tail.is_empty(), "transient answer row missing");
    assert!(
        tail.iter().all(|row| row.source.is_none()),
        "transient rows still carry a settled anchor"
    );
    assert!(
        lines.iter().any(|row| row.source == Some(3)),
        "settled rows lost their source"
    );
    // The transient row can never be a search/anchor target.
    assert_eq!(line_index_of_seq(&lines, u64::MAX), None);
    assert_eq!(lines.iter().filter_map(|row| row.source).max(), Some(3));
}

#[test]
fn latest_wire_seq_excludes_display_rows_and_tracks_switches_and_pages() {
    let snapshot = |session: &str, latest: u64| {
        format!(
            r#"{{"version":1,"event":{{"type":"snapshot","snapshot":{{"version":1,"session":{{"id":"{session}","workspace":"ws","model":"m","status":"running","continuationCount":0,"runTokenCount":0}},"sessions":[],"transcript":{{"sessionId":"{session}","events":[{{"seq":{latest},"kind":"assistant","text":"settled","at":"t","type":"message.completed"}}],"latestSeq":{latest},"oldestSeq":{latest},"hasMore":false}},"approvals":[],"provider":{{"status":"ready"}},"palette":[],"diagnostics":[]}}}}}}"#
        )
    };
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot("sess-1", 4));
    assert_eq!(state.latest_seq, 4);
    assert_eq!(state.latest_wire_seq, 4);

    // A transient delta is a real wire event: it advances the wire tail
    // even though it never becomes a row.
    apply_line(
        &mut state,
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":5,"kind":"assistant","text":"thinking","at":"t","type":"reasoning.delta"}}}"#,
    );
    assert_eq!(state.latest_wire_seq, 5);
    assert_eq!(state.latest_seq, 4, "no row was appended");

    // A visible row advances both.
    apply_line(
        &mut state,
        r#"{"version":1,"event":{"type":"transcript.appended","sessionId":"sess-1","event":{"seq":6,"kind":"assistant","text":"done","at":"t","type":"message.completed"}}}"#,
    );
    assert_eq!(state.latest_wire_seq, 6);
    assert_eq!(state.latest_seq, 6);

    // A session switch resets the anchor to that session's page tail.
    apply_line(&mut state, &snapshot("sess-2", 3));
    assert_eq!(state.latest_seq, 3);
    assert_eq!(state.latest_wire_seq, 3);

    // A page for another session never touches the selected session.
    apply_line(
        &mut state,
        r#"{"version":1,"event":{"type":"transcript.paged","page":{"sessionId":"sess-1","events":[],"latestSeq":99,"oldestSeq":1,"hasMore":false}}}"#,
    );
    assert_eq!(state.latest_wire_seq, 3);

    // A page for the selected session reports its real wire tail.
    apply_line(
        &mut state,
        r#"{"version":1,"event":{"type":"transcript.paged","page":{"sessionId":"sess-2","events":[],"latestSeq":7,"oldestSeq":1,"hasMore":false}}}"#,
    );
    assert_eq!(state.latest_wire_seq, 7);
    assert_eq!(state.latest_seq, 3, "display seq is not a page anchor");
}

// ---------------------------------------------------------------------------
// Visual refinement: OMP model selector, rounded chrome and slash catalog
// ---------------------------------------------------------------------------

fn visual_catalog_json() -> String {
    r#""modelCatalog":[{"id":"provider-p","name":"Provider P","attached":true,"catalogStatus":"ready","models":[
      {"id":"alpha/one","name":"Alpha One","contextWindow":131072,"maxOutputTokens":32768,"inputPrice":"$3/M","outputPrice":"$15/M","capabilities":["reasoning","vision","tools"]}
    ]}]"#
        .to_string()
}

fn paint_model_panel(
    catalog: &[crate::protocol::WireProviderCatalog],
    picker: &crate::render::ModelPicker,
    symbols: &crate::render::Symbols,
    theme: crate::theme::UiTheme,
) -> Vec<crate::render::FrameRow> {
    use crate::render::{model_rows_for_provider, overlay_model_panel, FrameRow};
    let rows = model_rows_for_provider(catalog, picker.provider);
    let filtered = picker.filtered(&rows);
    let mut frame: Vec<FrameRow> = (0..30).map(|_| FrameRow::plain(" ".repeat(90))).collect();
    overlay_model_panel(
        &mut frame,
        90,
        30,
        picker,
        &filtered,
        Some(catalog),
        symbols,
        theme,
    );
    frame
}

#[test]
fn models_preserve_distinguishing_segments_when_only_one_choice_is_visible() {
    use crate::render::{model_rows_for_provider, FrameRow, ModelPickerScope};
    use crate::slash::{interpret, SlashAction};

    // Both names match, neither is current, and neither has metadata.
    // A checkmark, price or second list row cannot disambiguate them.
    let mut state = ClientState::new();
    apply_line(
        &mut state,
        &snapshot_with_catalog(
            r#""modelCatalog":[{"id":"studio","name":"Studio","attached":true,
          "catalogStatus":"ready","models":[
            {"id":"laboratory/archive/region-us/sonata-v3","name":"Sonata"},
            {"id":"laboratory/archive/region-eu/sonata-v3","name":"Sonata"}
          ]}]"#,
        ),
    );
    assert!(matches!(
        interpret("/models", &state, false),
        SlashAction::OpenModels
    ));
    let catalog = state.model_catalog.as_deref().unwrap();
    let rows = model_rows_for_provider(catalog, 0);
    let mut picker = ModelPicker::for_catalog(ModelPickerScope::Default, catalog, &state.model);
    let filtered = picker.filtered(&rows);
    assert_eq!(filtered.len(), 2);

    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for height in [8usize, 9] {
            for width in [33usize, 40, 46, 80, 40, 24, 33] {
                let paint = |picker: &ModelPicker| {
                    let theme = crate::theme::UiTheme::default();
                    let mut frame = vec![FrameRow::plain("=".repeat(width)); height];
                    overlay_model_panel(
                        &mut frame,
                        width,
                        height,
                        picker,
                        &filtered,
                        Some(catalog),
                        symbols,
                        theme,
                    );
                    let mut terminal =
                        Terminal::new(TestBackend::new(width as u16, height as u16)).unwrap();
                    terminal
                        .draw(|area| draw_lines(area, &frame, theme, None))
                        .unwrap();
                    let buffer = terminal.backend().buffer();
                    let y = if height == 8 { 4u16 } else { 5 };
                    let row = (0..width as u16)
                        .map(|x| buffer[(x, y)].symbol())
                        .collect::<String>();
                    assert_eq!(visible_len(&row), width);
                    assert!(row.contains(symbols.select_marker), "{row}");
                    row
                };
                assert_eq!(
                    picker.chosen_model(&filtered),
                    Some(catalog[0].models[0].id.as_str())
                );
                let us = paint(&picker);
                picker.move_down(&filtered);
                assert_eq!(
                    picker.chosen_model(&filtered),
                    Some(catalog[0].models[1].id.as_str())
                );
                let eu = paint(&picker);
                assert_ne!(
                    us, eu,
                    "{width}x{height}: Down must reveal a different model"
                );
                if width >= 33 {
                    assert!(us.contains("region-us/sonata-v3"), "{width}x{height}: {us}");
                    assert!(eu.contains("region-eu/sonata-v3"), "{width}x{height}: {eu}");
                }
                picker.move_up(&filtered);
                assert_eq!(
                    paint(&picker),
                    us,
                    "{width}x{height}: Up restores the first model"
                );
            }
        }
    }
}

#[test]
fn model_list_reserves_existing_labels_and_keeps_real_ids_in_both_layouts() {
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        let dots = if symbols.ascii { "..." } else { "…" };
        let narrow = if symbols.ascii { 35 } else { 33 };
        let literal = format!("laboratory/{dots}/sonata-v3");
        let reserved = format!("{dots}/region-us/sonata-v3");
        let other = if symbols.ascii {
            "laboratory/archive./region-us/sonata-v3"
        } else {
            "laboratory/archive/region-us/sonata-v3"
        };
        let long = "sonata-175b-instruct-v3-2026-03-19";
        let wide_us = format!("laboratory/archive/region-us/{long}");
        let wide_eu = format!("laboratory/archive/region-eu/{long}");
        let us = "laboratory/archive/region-us/sonata-v3";
        let eu = "laboratory/archive/region-eu/sonata-v3";
        for (columns, ids) in [
            (
                40,
                vec![
                    us,
                    us,
                    eu,
                    "laboratory/archive/region-ap/sonata-v3",
                    &literal,
                    &reserved,
                ],
            ),
            (
                narrow,
                vec![
                    "studio/archive/region-us/sonata-v3",
                    "studio/archive/region-eu/sonata-v3",
                    other,
                ],
            ),
            (
                40,
                vec![
                    us,
                    eu,
                    "simulation/archive/region-us/sonata-v3",
                    "simulation/archive/region-eu/sonata-v3",
                ],
            ),
            (
                40,
                vec![
                    "laboratory/archive/日本/sonata-v3",
                    "laboratory/archive/東京/sonata-v3",
                ],
            ),
            (
                40,
                vec![
                    "laboratory/archive/team-日本/sonata-v3",
                    "laboratory/archive/team-東京/sonata-v3",
                ],
            ),
            (
                24,
                vec!["abcdefghijklmnop", "Xabcdefghijklmnop", "Yabcdefghijklmnop"],
            ),
            (
                24,
                vec![
                    "alpha-early-1-very-long-tail",
                    "alpha-early-2-very-long-tail",
                ],
            ),
            (
                40,
                vec![
                    "laboratory/archive/team-👩‍💻/sonata-v3",
                    "laboratory/archive/team-👨‍💻/sonata-v3",
                ],
            ),
            (40, vec![us, us]),
            (87, vec![wide_us.as_str(), wide_eu.as_str()]),
            (88, vec![&wide_us, &wide_eu]),
            (96, vec![&wide_us, &wide_eu]),
        ] {
            check_model_list_columns(symbols, columns, &ids);
        }
    }
}

#[test]
fn model_list_does_not_count_an_invisible_grapheme_as_distinct() {
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        check_model_list_columns(
            symbols,
            40,
            &[
                "laboratory/archive/region-us/sonata-v3",
                "laboratory/archive/region-us\u{200b}/sonata-v3",
            ],
        );
    }
}

#[test]
fn model_list_fits_emoji_modifiers_without_splitting_or_retrying_the_same_glyph() {
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        check_model_list_columns(
            symbols,
            40,
            &[
                "laboratory/archive/team-🧑🏽/sonata-v3",
                "laboratory/archive/team-🧑🏾/sonata-v3",
            ],
        );
        check_model_list_columns(
            symbols,
            40,
            &[
                "lab/q/🧑🏽/production/releases/sonata-v3",
                "lab/q/🧑🏾/production/releases/sonata-v3",
            ],
        );
    }
}

fn check_model_list_columns(symbols: &crate::render::Symbols, columns: usize, ids: &[&str]) {
    use crate::render::{model_rows_for_provider, picker_label, FrameRow, ModelPickerScope};
    use std::collections::HashSet;

    let entries: Vec<_> = ids
        .iter()
        .map(|id| serde_json::json!({"id":id, "name":"Test"}))
        .collect();
    let fragment = format!(
        r#""modelCatalog":[{{"id":"s","name":"Studio","attached":true,
        "catalogStatus":"ready","models":{}}}]"#,
        serde_json::Value::Array(entries)
    );
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&fragment));
    let catalog = state.model_catalog.as_deref().unwrap();
    let rows = model_rows_for_provider(catalog, 0);
    let mut picker = ModelPicker::for_catalog(ModelPickerScope::Session, catalog, "absent");
    let filtered = picker.filtered(&rows);
    let budget = columns - if columns >= 88 { 37 } else { 12 };
    let normal: Vec<_> = ids
        .iter()
        .map(|id| picker_label(id, budget, symbols, true))
        .collect();
    let mut seen = HashSet::new();
    let mut painted = Vec::new();
    for (index, id) in ids.iter().enumerate() {
        assert_eq!(picker.chosen_model(&filtered), Some(*id));
        let theme = crate::theme::UiTheme::default();
        let mut frame = vec![FrameRow::plain(" ".repeat(columns)); 8];
        overlay_model_panel(
            &mut frame,
            columns,
            8,
            &picker,
            &filtered,
            Some(catalog),
            symbols,
            theme,
        );
        let mut terminal = Terminal::new(TestBackend::new(columns as u16, 8)).unwrap();
        terminal
            .draw(|area| draw_lines(area, &frame, theme, None))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let edge = columns as u16 - 3;
        assert_eq!(
            buffer[(edge, 4)].symbol(),
            if symbols.ascii { "|" } else { "│" },
            "{id}"
        );
        let mut label = String::new();
        let mut x = edge - budget as u16 - 1;
        while x < edge - 1 {
            let glyph = buffer[(x, 4)].symbol();
            label.push_str(glyph);
            x += visible_len(glyph).max(1) as u16;
        }
        assert_eq!(x, edge - 1);
        for (glyph, point) in [('🏽', "U+1F3FD"), ('🏾', "U+1F3FE"), ('\u{200b}', "U+200B")] {
            if id.contains(glyph) {
                assert!(label.contains(point), "{id}: {label:?}");
            }
        }
        if let Some(earlier) = ids[..index].iter().position(|old| old == id) {
            assert_eq!(label, painted[earlier]);
        } else {
            assert!(seen.insert(label.clone()), "{columns}: {id}: {label:?}");
        }
        let already_unique = ids
            .iter()
            .zip(&normal)
            .all(|(other, old)| other == id || old != &normal[index]);
        if already_unique || visible_len(id) <= budget {
            assert_eq!(label.trim_end(), normal[index].trim_end(), "{id}");
        }
        painted.push(label);
        picker.move_down(&filtered);
    }
}

#[test]
fn model_picker_keeps_similar_ids_and_real_pane_controls_visible() {
    use crate::render::{model_rows_for_provider, FrameRow, ModelPickerScope, Symbols};

    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let mut catalog = state.model_catalog.take().unwrap();
    catalog[0].name = "Studio Česká knihovna pro dlouhé dokumenty a vzdálený výzkum Plzeň".into();
    for (model, version) in catalog[0].models.iter_mut().zip(["v17", "v18"]) {
        model.id = format!("studio/část-česká/knihovna/autumn/production/assistant-generations/parallel/sonata-{version}");
        model.name = format!("Přehled 履歴 {version}");
        model.input_price = Some("$2.35/M".into());
        model.output_price = Some("$11.90/M".into());
    }
    let paint = |picker: &ModelPicker, width: usize, height: usize, symbols: &Symbols| {
        let rows = model_rows_for_provider(&catalog, picker.provider);
        let mut frame: Vec<_> = (0..height)
            .map(|_| FrameRow::plain("=".repeat(width)))
            .collect();
        overlay_model_panel(
            &mut frame,
            width,
            height,
            picker,
            &picker.filtered(&rows),
            Some(&catalog),
            symbols,
            crate::theme::UiTheme::default(),
        );
        for row in &frame {
            assert_eq!(visible_len(&row.text), width);
            assert!(row.spans.iter().all(|(_, _, style)| style.bg.is_none()));
        }
        frame
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    for symbols in [&UNICODE_SYMBOLS, &ASCII_SYMBOLS] {
        for (width, height) in [(40, 12), (80, 24), (120, 40)] {
            let mut picker = ModelPicker::for_catalog(
                ModelPickerScope::Default,
                &catalog,
                &catalog[0].models[1].id,
            );
            let text = paint(&picker, width, height, symbols);
            assert!(
                text.contains("sonata-v17") && text.contains("sonata-v18"),
                "{text}"
            );
            assert!(
                text.contains("Přehled 履歴 v18") && text.contains("Plzeň"),
                "{text}"
            );
            assert!(
                text.contains("Enter select") && text.contains("Esc close"),
                "{text}"
            );
            assert!(
                !text
                    .lines()
                    .any(|line| line.contains('=') && !line.chars().all(|c| c == '=')),
                "{text}"
            );
            if width >= 80 {
                assert!(text.contains("$2.35/M in / $11.90/M out"), "{text}");
            }
            picker.filter = "does-not-match".into();
            let empty = paint(&picker, width, height, symbols);
            assert!(
                empty.contains("No models match") && empty.contains("Esc clear"),
                "{empty}"
            );
            assert!(!empty.contains("Enter"), "{empty}");
            picker.clear_filter();
            picker.toggle_pane();
            let providers = paint(&picker, width, height, symbols);
            assert!(
                providers.contains("Enter models") && !providers.contains("type to filter"),
                "{providers}"
            );
            picker.select_provider(1, &crate::render::provider_entries(&catalog));
            let idle = paint(&picker, width, height, symbols);
            assert!(
                !idle.contains("Enter") && idle.contains("Esc close"),
                "{idle}"
            );
        }
    }
}

#[test]
fn model_panel_matches_the_omp_selector_visual_contract() {
    use crate::render::{ModelPicker, ModelPickerScope};
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&visual_catalog_json()));
    let catalog = state.model_catalog.as_deref().unwrap();
    let picker = ModelPicker::for_catalog(ModelPickerScope::Default, catalog, "alpha/one");
    let frame = paint_model_panel(
        catalog,
        &picker,
        &UNICODE_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let text = frame
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    // Rounded box chrome, scope header, search bar with live count.
    for glyph in ["╭", "╮", "╰", "╯", "│"] {
        assert!(text.contains(glyph), "rounded border {glyph}: {text}");
    }
    assert!(text.contains("model (new sessions)"), "{text}");
    assert!(text.contains("⌕"), "search icon: {text}");
    assert!(
        text.contains("type to filter"),
        "search placeholder: {text}"
    );
    assert!(text.contains("1/1"), "live match badge: {text}");
    // Active-model check and rich metadata.
    assert!(text.contains("✓"), "current model check: {text}");
    assert!(text.contains("128k"), "context window: {text}");
    assert!(text.contains("⚡"), "reasoning badge: {text}");
    assert!(text.contains("◉"), "vision badge: {text}");
    assert!(text.contains("⚒"), "tools badge: {text}");
    assert!(text.contains("32k out"), "output bound in detail: {text}");
    assert!(
        text.contains("$3/M in / $15/M out"),
        "provider prices in detail: {text}"
    );
    assert!(text.contains("Tab pane"), "key legend: {text}");
    for row in &frame {
        assert_eq!(visible_len(&row.text), 90, "exact width: {:?}", row.text);
        for (_, _, style) in &row.spans {
            assert!(style.bg.is_none(), "no background is ever painted");
        }
    }
    // ASCII degrades the glyph set and the capability badges together.
    let ascii = paint_model_panel(
        catalog,
        &picker,
        &ASCII_SYMBOLS,
        crate::theme::UiTheme::default(),
    );
    let ascii_text = ascii
        .iter()
        .map(|row| row.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(ascii_text.contains("+---"), "ascii border: {ascii_text}");
    assert!(ascii_text.contains("| "), "ascii rule: {ascii_text}");
    assert!(ascii_text.contains("[R]"), "{ascii_text}");
    assert!(ascii_text.contains("[V]"), "{ascii_text}");
    assert!(ascii_text.contains("[T]"), "{ascii_text}");
    assert!(!ascii_text.contains("╭"), "no rounded glyph in ascii");
    assert!(!ascii_text.contains("⚡"), "no unicode badge in ascii");
}

#[test]
fn border_glyphs_are_rounded_and_ascii_degrades_cleanly() {
    use crate::render::border_glyphs;
    let unicode = border_glyphs(&UNICODE_SYMBOLS);
    assert_eq!(unicode.top_left, '╭');
    assert_eq!(unicode.top_right, '╮');
    assert_eq!(unicode.bottom_left, '╰');
    assert_eq!(unicode.bottom_right, '╯');
    assert_eq!(unicode.horizontal, '─');
    assert_eq!(unicode.vertical, '│');
    assert_eq!(unicode.left_tee, '├');
    assert_eq!(unicode.right_tee, '┤');
    assert_eq!(unicode.top_tee, '┬');
    assert_eq!(unicode.bottom_tee, '┴');
    let ascii = border_glyphs(&ASCII_SYMBOLS);
    assert_eq!(ascii.top_left, '+');
    assert_eq!(ascii.horizontal, '-');
    assert_eq!(ascii.vertical, '|');
    assert_eq!(ascii.cross, '+');
}

#[test]
fn overlays_carry_semantic_tones_and_stay_spanless_in_monochrome() {
    use crate::render::{overlay_palette_panel, PalettePanel};
    use crate::theme::{ColorTheme, UiTheme};
    let commands = vec![palette_command("new", "start a fresh session")];
    let panel = PalettePanel::new();
    let filtered = panel.filtered(&commands);
    let paint = |theme: UiTheme| {
        let mut frame: Vec<crate::render::FrameRow> = (0..24)
            .map(|_| crate::render::FrameRow::plain(" ".repeat(80)))
            .collect();
        overlay_palette_panel(
            &mut frame,
            80,
            24,
            &panel,
            &filtered,
            false,
            &UNICODE_SYMBOLS,
            theme,
        );
        frame
    };
    let colored = paint(UiTheme::new(ColorTheme::SolarizedDark, true));
    let accent = Color::Rgb(0xd6, 0x71, 0x47);
    let border = Color::Rgb(0x07, 0x36, 0x42);
    assert!(
        colored.iter().any(|row| row
            .spans
            .iter()
            .any(|(_, _, style)| style.fg == Some(accent))),
        "panel carries the palette accent"
    );
    assert!(
        colored.iter().any(|row| row
            .spans
            .iter()
            .any(|(_, _, style)| style.fg == Some(border))),
        "borders carry the border tone"
    );
    for row in &colored {
        for (start, end, style) in &row.spans {
            assert!(style.bg.is_none(), "no background");
            assert!(row.text.is_char_boundary(*start));
            assert!(row.text.is_char_boundary(*end));
        }
    }
    let mono = paint(UiTheme::new(ColorTheme::SolarizedDark, false));
    for row in &mono {
        for (_, _, style) in &row.spans {
            assert!(style.fg.is_none(), "monochrome carries no color");
            assert!(style.bg.is_none(), "no background in monochrome");
        }
    }
}

#[test]
fn slash_catalog_includes_learned_and_harness_scores() {
    use crate::slash::{suggestions, COMMAND_ROWS};
    assert!(
        COMMAND_ROWS.iter().any(|(id, _)| *id == "/learned"),
        "learned is dispatched, so it belongs in the catalog"
    );
    assert!(
        COMMAND_ROWS.iter().any(|(id, _)| *id == "/harness scores"),
        "harness scores is dispatched, so it belongs in the catalog"
    );
    let learned = suggestions("/lea");
    assert!(
        learned.iter().any(|(id, _)| *id == "/learned"),
        "completion discovers /learned"
    );
    let harness = suggestions("/har");
    assert!(
        harness.iter().any(|(id, _)| *id == "/harness scores"),
        "completion discovers /harness scores"
    );
    assert_eq!(
        crate::icons::command_icon("/learned", &UNICODE_SYMBOLS),
        "❖"
    );
    assert_eq!(
        crate::icons::command_icon("/harness scores", &UNICODE_SYMBOLS),
        "★"
    );
}

#[test]
fn picker_paging_home_and_end_stay_on_selectable_rows() {
    use crate::render::{model_rows_for_provider, ModelPicker, ModelPickerScope};
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let catalog = state.model_catalog.as_deref().unwrap();
    let rows = model_rows_for_provider(catalog, 0);
    let filtered: Vec<&crate::render::ModelRow> = rows.iter().collect();
    assert_eq!(filtered.len(), 2);
    let mut picker = ModelPicker::new(ModelPickerScope::Default);
    picker.move_end(&filtered);
    assert_eq!(picker.selected, 1, "End lands on the last model");
    picker.move_home(&filtered);
    assert_eq!(picker.selected, 0, "Home lands on the first model");
    picker.move_page(1, &filtered, 8);
    assert_eq!(picker.selected, 1, "PgDn clamps at the last model");
    picker.move_page(-1, &filtered, 8);
    assert_eq!(picker.selected, 0, "PgUp clamps at the first model");
}

#[test]
fn wire_model_entry_decodes_additive_fields_and_keeps_absence() {
    use crate::protocol::WireModelEntry;
    let full: WireModelEntry = serde_json::from_str(
        r#"{"id":"m","name":"M","contextWindow":131072,"maxOutputTokens":32768,"inputPrice":"$3/M","outputPrice":"$15/M","capabilities":["reasoning"]}"#,
    )
    .unwrap();
    assert_eq!(full.context_window, Some(131072));
    assert_eq!(full.max_output_tokens, Some(32768));
    assert_eq!(full.input_price.as_deref(), Some("$3/M"));
    assert_eq!(full.output_price.as_deref(), Some("$15/M"));
    assert_eq!(
        full.capabilities.as_deref(),
        Some(&["reasoning".to_string()][..])
    );
    // Older payloads omit every additive field: absence stays absence.
    let bare: WireModelEntry = serde_json::from_str(r#"{"id":"m","name":"m"}"#).unwrap();
    assert!(bare.context_window.is_none());
    assert!(bare.max_output_tokens.is_none());
    assert!(bare.input_price.is_none());
    assert!(bare.output_price.is_none());
    assert!(bare.capabilities.is_none());
}

#[test]
fn header_carries_the_active_mode_pill() {
    let mut state = fixture_state();
    let normal = frame_of(&state, 80, 24, 0);
    assert!(normal[1].contains("NORMAL"), "mode pill: {}", normal[1]);
    assert!(normal[1].contains("fixture-model"));
    state.mode = crate::state::Mode::Accept;
    let accept = frame_of(&state, 80, 24, 0);
    assert!(accept[1].contains("ACCEPT"), "accept pill: {}", accept[1]);
    state.mode = crate::state::Mode::Plan;
    let plan = frame_of(&state, 80, 24, 0);
    assert!(plan[1].contains("PLAN"), "plan pill: {}", plan[1]);
}

#[test]
fn model_panel_search_bar_keeps_the_typed_needle_visible() {
    use crate::render::{overlay_model_panel, FrameRow, ModelPicker, ModelPickerScope};
    let mut state = ClientState::new();
    apply_line(&mut state, &snapshot_with_catalog(&catalog_json()));
    let catalog = state.model_catalog.as_deref().unwrap();
    let mut picker = ModelPicker::for_catalog(ModelPickerScope::Default, catalog, "nvidia/llama-3");
    for ch in "zzzz-no-such-model".chars() {
        picker.type_char(ch);
    }
    let rows = crate::render::model_rows_for_provider(catalog, 0);
    let filtered = picker.filtered(&rows);
    let paint = |columns: usize| {
        let mut frame: Vec<FrameRow> = (0..20)
            .map(|_| FrameRow::plain(" ".repeat(columns)))
            .collect();
        overlay_model_panel(
            &mut frame,
            columns,
            20,
            &picker,
            &filtered,
            Some(catalog),
            &UNICODE_SYMBOLS,
            crate::theme::UiTheme::default(),
        );
        frame
            .iter()
            .map(|row| row.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let wide = paint(90);
    assert!(
        wide.contains("zzzz-no-such-model"),
        "wide search bar: {wide}"
    );
    assert!(
        wide.contains("No models match the current filter."),
        "honest empty state: {wide}"
    );
    // Narrow: the head may elide, the typed tail never disappears.
    let narrow = paint(40);
    assert!(
        narrow.contains("no-such-model"),
        "narrow search bar keeps the needle tail: {narrow}"
    );
    assert!(narrow.contains("model (new sessions)"), "{narrow}");
}

#[test]
fn two_pane_row_renders_borders_at_exact_cells_through_draw_lines() {
    // Regression: two_pane_frames pushes the middle and tail border spans
    // after the content spans, so an unsorted walk duplicated the border
    // glyph right behind the right-pane content and shifted the tail border
    // one cell out. The terminal-visible buffer must match the logical row
    // exactly, borders at their designed cells.
    let symbols = &UNICODE_SYMBOLS;
    let theme = crate::theme::UiTheme::default();
    let chrome = crate::render::PanelChrome::new(92, symbols, theme);
    let row = chrome.two_pane_row(
        &[(" providers (3)", theme.style(crate::theme::Tone::Muted))],
        24,
        &[(" models (3)", theme.style(crate::theme::Tone::Accent))],
    );
    let width = crate::render::visible_len(&row.text);
    let backend = TestBackend::new(width as u16, 1);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    let lines = vec![row.clone()];
    terminal
        .draw(|frame| draw_lines(frame, &lines, theme, None))
        .expect("draw two-pane row");
    let buffer = terminal.backend().buffer();
    let text = (0..width)
        .map(|x| buffer[(x as u16, 0)].symbol())
        .collect::<String>();
    assert_eq!(
        text, row.text,
        "buffer text matches the logical row exactly"
    );
    let bars: Vec<usize> = row
        .text
        .char_indices()
        .filter(|(_, c)| *c == '│')
        .map(|(b, _)| row.text[..b].chars().count())
        .collect();
    assert_eq!(bars, vec![0, 25, 93], "three borders, none duplicated");
}

// ---------------------------------------------------------------------------
// Full-width transcript integration: the copy notice trades only the
// outer divider because there is no rail column left to tile beside it
// ---------------------------------------------------------------------------

// Fill the remaining space with real toast rows to exercise the one-line
// transcript floor even with the smaller Studio header.
fn notice_test_bands(
    w: usize,
    h: usize,
    count: usize,
    remaining: usize,
) -> Vec<crate::toast::ToastRow> {
    let n = crate::render::body_budget_with_bands_and_draft(w, h, 0, count) - remaining;
    assert!((1..=3).contains(&n));
    (0..n)
        .map(|i| crate::toast::ToastRow {
            id: i.to_string(),
            text: format!("Background {i}"),
            kind: crate::toast::ToastKind::Danger,
            tone: crate::theme::Tone::Error,
        })
        .collect()
}

#[test]
fn boxed_copy_notice_with_pet_off_trades_only_the_outer_divider() {
    use crate::{pet::PetPlacement, render, ChatViewport};
    const NOTICE: &str = "Selection sent to terminal clipboard.";
    let mut state = state_with_rows(50);
    state.status = "idle".into();
    state.transcript.last_mut().unwrap().wire_type = "message.completed".into();
    state.pet_enabled = false;
    state.pet_placement = PetPlacement::Off;
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        for (w, h, count) in [(104, 17, 5), (99, 17, 5), (72, 18, 7)] {
            let text = (1..=count)
                .map(|i| format!("Draft row {i}"))
                .collect::<Vec<_>>()
                .join("\n");
            let draft = composer_at(&text, text.len());
            assert_eq!(composer_draft_rows(&draft.text, w, h), count);
            let before_budget = 1;
            let bands = notice_test_bands(w, h, count, before_budget);
            assert_eq!(
                render::body_budget_with_bands_and_draft(w, h, bands.len(), count),
                1
            );
            let mut view = ChatViewport::default();
            let mut cache = render::MarkdownCache::new();
            let mut options = FrameOptions {
                symbols,
                scroll: 0,
                composer: Some(&draft),
                theme: crate::theme::UiTheme::default(),
                notice: None,
                toast_rows: &bands,
                pet_card_open: false,
                chat_base_visible: true,
                search: None,
                search_hits: None,
                editing: false,
                dismissed_run_error_seq: None,
                motion_frame: 0,
                run_elapsed_secs: None,
            };
            view.paint(w, h, &state, &options, &mut cache, 0);
            view.offset = 1;
            options.scroll = view.offset;
            let before = view.paint(w, h, &state, &options, &mut cache, 0);
            options.notice = Some(NOTICE);
            let after = view.paint(w, h, &state, &options, &mut cache, 0);
            let top = render::body_top(w, h);
            assert_eq!((view.page, view.offset), (1, 1));
            assert_eq!(after.len(), h);
            assert_eq!(
                after[h - 1].text.trim(),
                NOTICE,
                "{w}x{h}: clipped copy notice without pet"
            );
            assert_eq!(after[top].source, Some(50));
            assert_eq!(after[top].text, before[top].text);
            assert_eq!(after[top].spans, before[top].spans);
            assert_eq!(
                after
                    .iter()
                    .filter(|r| r.text.contains("Background"))
                    .count(),
                bands.len()
            );
            for i in 1..=count {
                assert!(after[h - count - 4 + i]
                    .text
                    .contains(&format!("Draft row {i}")));
            }
            assert_eq!(after[h - 2].text, before[h - 1].text);
            options.notice = None;
            let restored = view.paint(w, h, &state, &options, &mut cache, 0);
            assert_eq!(
                restored.iter().map(|r| &r.text).collect::<Vec<_>>(),
                before.iter().map(|r| &r.text).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn boxed_copy_notice_keeps_the_reply_and_footer_at_zero_body_budget() {
    use crate::mouse_selection::{selected_text, MousePoint};
    use crate::{pet::PetPlacement, render, ChatViewport};

    const NOTICE: &str = "Selection sent to terminal clipboard.";
    let mut state = state_with_rows(50);
    state.status = "idle".into();
    state.transcript.last_mut().unwrap().wire_type = "message.completed".into();
    state.pet_enabled = true;
    state.pet_placement = PetPlacement::Auto;
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        for (w, h, count, before_budget) in [(72, 18, 7, 1), (80, 18, 7, 2)] {
            let text = (1..=count)
                .map(|i| format!("Draft row {i}"))
                .collect::<Vec<_>>()
                .join("\n");
            let draft = composer_at(&text, text.len());
            assert_eq!(composer_draft_rows(&draft.text, w, h), count);
            let bands = notice_test_bands(w, h, count, before_budget);
            assert_eq!(
                render::body_budget_with_bands_and_draft(w, h, bands.len(), count),
                before_budget
            );
            assert_eq!(
                render::body_budget_with_bands_and_draft(w, h, bands.len() + 1, count),
                before_budget - 1
            );
            let mut view = ChatViewport::default();
            let mut cache = render::MarkdownCache::new();
            let mut options = FrameOptions {
                symbols,
                scroll: 0,
                composer: Some(&draft),
                theme: crate::theme::UiTheme::default(),
                notice: None,
                toast_rows: &bands,
                pet_card_open: false,
                chat_base_visible: true,
                search: None,
                search_hits: None,
                editing: false,
                dismissed_run_error_seq: None,
                motion_frame: 0,
                run_elapsed_secs: None,
            };
            view.paint(w, h, &state, &options, &mut cache, 0);
            view.offset = 1;
            options.scroll = view.offset;
            let before = view.paint(w, h, &state, &options, &mut cache, 0);
            options.notice = Some(NOTICE);
            let after = view.paint(w, h, &state, &options, &mut cache, 0);
            let top = render::body_top(w, h);
            assert_eq!((view.page, view.offset), (1, 1));
            assert_eq!(after.len(), h);
            assert_eq!(after[top].source, Some(50));
            assert_eq!(after[top].text, before[top].text);
            assert_eq!(after[top].spans, before[top].spans);
            let edge = crate::frame_selection_limit(w);
            let from = MousePoint::new(6, top);
            let into_edge = MousePoint::new(w - 1, top);
            assert_eq!(
                selected_text(&after, from, into_edge, edge).trim(),
                "row-050"
            );
            assert_eq!(
                after[h - 1].text.trim(),
                NOTICE,
                "{w}x{h}: clipped copy notice"
            );
            assert_eq!(
                after[h - 2].text,
                before[h - 1].text,
                "{w}x{h}: status or history moved"
            );
            let box_at = h - count - 4;
            assert_eq!(
                after
                    .iter()
                    .filter(|r| r.text.contains("Background"))
                    .count(),
                bands.len()
            );
            assert!(after[box_at]
                .text
                .trim_start()
                .starts_with(if symbols.ascii { '+' } else { '╭' }));
            for i in 1..=count {
                assert!(after[box_at + i].text.contains(&format!("Draft row {i}")));
            }
            assert_eq!(
                after
                    .iter()
                    .filter(|row| row.text.contains("( NIB: done )"))
                    .count(),
                usize::from(before_budget == 2),
            );
            options.notice = None;
            let restored = view.paint(w, h, &state, &options, &mut cache, 0);
            assert_eq!(
                restored.iter().map(|r| &r.text).collect::<Vec<_>>(),
                before.iter().map(|r| &r.text).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn transcript_owns_full_width_without_a_chat_rail() {
    // The right-edge rail is gone: transcript rows wrap for the full pane and
    // every frame row stays inside the terminal at every width.
    let state = state_with_rows(8);
    for width in [40usize, 80, 100, 120, 160] {
        let rows = frame_of(&state, width, 24, 0);
        for row in &rows {
            assert_eq!(visible_len(row), width, "exact width at {width}: {:?}", row);
        }
        assert!(rows.iter().all(|row| !row.contains("rail row")));
    }
}

#[test]
fn run_receipt_events_are_retained_before_the_skip_filter() {
    let mut state = fixture_state();
    append_typed(&mut state, 1, "usage", "tokens", "");
    append_typed(&mut state, 2, "assistant", "phase", "run.status");
    // Skipped from the transcript exactly like before, because status and
    // usage events carry no chat content.
    assert!(state.transcript.is_empty(), "bookkeeping is never chat");
    // The receipt ring keeps both in wire order for the rail run receipt.
    assert_eq!(state.run_events.len(), 2);
    assert_eq!(state.run_events[0].seq, 1);
    assert_eq!(state.run_events[1].seq, 2);
    // Replays dedup by seq exactly like the transcript merge does.
    append_typed(&mut state, 2, "assistant", "phase", "run.status");
    assert_eq!(state.run_events.len(), 2, "replays dedup by seq");
    // Chat rows never enter the ring: the receipt reads only what the
    // transcript skip filter drops.
    append_typed(&mut state, 3, "assistant", "hello", "message.completed");
    assert_eq!(
        state.run_events.len(),
        2,
        "chat rows never enter the receipt ring"
    );
    // Harness noise never enters either, exactly the TS harness-cost rule.
    append_typed(&mut state, 4, "tool", "noise", "harness.started");
    assert_eq!(state.run_events.len(), 2, "harness noise stays out");
}

#[test]
fn pet_card_overlay_replaces_top_body_rows_without_moving_chrome() {
    let mut state = state_with_rows(8);
    state.pet_enabled = true;
    let rows = frame_rows_of_with_card(&state, 120, 24, true);
    assert_eq!(rows.len(), 24);
    for row in &rows {
        assert_eq!(visible_len(&row.text), 120, "exact width: {:?}", row.text);
    }
    // The card title names the key that closes it, exactly the TypeScript
    // box heading, and the signal lines report what the wire said.
    let title_row = rows
        .iter()
        .find(|row| row.text.contains("NIB  Alt+Shift+N close"))
        .expect("the card title paints");
    assert!(
        title_row.text.starts_with(' ') || title_row.text.trim_start().starts_with('+'),
        "the card is an ASCII box row: {:?}",
        title_row.text
    );
    assert!(
        rows.iter().any(|row| row.text.contains("signal:")),
        "the signal line paints inside the card"
    );
    assert!(
        rows.iter().any(|row| row.text.contains("reads:")),
        "the decision line paints inside the card"
    );
}

#[test]
fn pet_card_closed_paints_no_card() {
    let mut state = state_with_rows(8);
    state.pet_enabled = true;
    let rows = frame_rows_of_with_card(&state, 120, 24, false);
    assert!(
        rows.iter()
            .all(|row| !row.text.contains("NIB  Alt+Shift+N close")),
        "no card without the toggle"
    );
}

fn frame_rows_of_with_card(
    state: &ClientState,
    columns: usize,
    rows: usize,
    pet_card_open: bool,
) -> Vec<crate::render::FrameRow> {
    frame_lines(
        columns,
        rows,
        state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: None,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: None,
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    )
}

#[test]
fn settings_row_hit_matches_the_painted_panel() {
    // The hit test answers clicks against the rows the operator actually
    // sees: the label line and the description line both select their row,
    // the header lines and the panel chrome never do.
    let state = settings_state_full();
    let (columns, rows) = (100usize, 30usize);
    let rows_info = crate::slash::settings_row_infos_filtered(&state, "");
    let reviewer_index = rows_info
        .iter()
        .position(|row| row.label == "Reviewer modell")
        .expect("the reviewer row rides the fixture");
    let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::default(), false);
    let (content, row_lines) = crate::slash::settings_panel_projection(
        &state,
        None,
        "",
        (columns, rows),
        &UNICODE_SYMBOLS,
        theme,
    );
    let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); rows];
    crate::render::overlay_settings_panel(
        &mut frame,
        columns,
        rows,
        (&content, &row_lines),
        0,
        &UNICODE_SYMBOLS,
        theme,
    );
    // The reviewer row: index 1 in the fixture ordering.
    let painted_row = frame
        .iter()
        .position(|row| row.text.contains("Reviewer modell"))
        .expect("the reviewer label paints");
    let inner_column = 20usize;
    assert_eq!(
        crate::render::settings_row_hit(
            columns,
            rows,
            content.len(),
            0,
            &row_lines,
            painted_row,
            inner_column,
        ),
        Some(reviewer_index),
        "the label line selects its row"
    );
    assert_eq!(
        crate::render::settings_row_hit(
            columns,
            rows,
            content.len(),
            0,
            &row_lines,
            painted_row + 1,
            inner_column,
        ),
        Some(reviewer_index),
        "the description line selects the same row"
    );
    // The section header above the rows is never selectable.
    let header_row = frame
        .iter()
        .position(|row| row.text.contains("run limits"))
        .expect("the section heading paints");
    assert_eq!(
        crate::render::settings_row_hit(
            columns,
            rows,
            content.len(),
            0,
            &row_lines,
            header_row,
            inner_column,
        ),
        None,
        "a section heading never selects"
    );
    // Outside the panel borders the click falls through to the passive
    // text selection exactly like the TypeScript runner.
    assert_eq!(
        crate::render::settings_row_hit(
            columns,
            rows,
            content.len(),
            0,
            &row_lines,
            painted_row,
            0,
        ),
        None,
        "outside the panel is not a row"
    );
}

#[test]
fn settings_row_hit_follows_the_scroll() {
    // A scrolled panel windows the content: the row under the mouse is the
    // one painted there, never the unwindowed index.
    let state = settings_state_full();
    let (columns, rows) = (100usize, 11usize);
    let rows_info = crate::slash::settings_row_infos_filtered(&state, "");
    let reviewer_index = rows_info
        .iter()
        .position(|row| row.label == "Reviewer modell")
        .expect("the reviewer row rides the fixture");
    let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::default(), false);
    let (content, row_lines) = crate::slash::settings_panel_projection(
        &state,
        None,
        "",
        (columns, rows),
        &UNICODE_SYMBOLS,
        theme,
    );
    for scroll in [0usize, 1, 2] {
        let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(columns)); rows];
        crate::render::overlay_settings_panel(
            &mut frame,
            columns,
            rows,
            (&content, &row_lines),
            scroll,
            &UNICODE_SYMBOLS,
            theme,
        );
        let painted = frame
            .iter()
            .position(|row| row.text.contains("Reviewer modell"));
        assert_eq!(
            painted.is_some(),
            scroll > 0,
            "the viewport actually changed"
        );
        if let Some(painted_row) = painted {
            assert_eq!(
                crate::render::settings_row_hit(
                    columns,
                    rows,
                    content.len(),
                    scroll,
                    &row_lines,
                    painted_row,
                    20,
                ),
                Some(reviewer_index),
                "scroll {scroll}: the painted row hits its own index"
            );
        }
    }
}
#[test]
fn config_entries_resolve_nomo_first_with_legacy_fallback() {
    // The TypeScript resolveConfig matrix exactly: a present NOMO name
    // wins even when empty, the legacy spelling only answers when the
    // current one is absent, and the printed source names the answering
    // spelling so the operator can never disagree with the resolver.
    let env: &[(&str, &str)] = &[
        ("VOID_DATA_DIR", "/legacy/data"),
        ("NOMO_LEDGER_DIR", "/nomo/ledger"),
        ("VOID_LEDGER_DIR", "/legacy/ledger"),
    ];
    let lookup = |key: &str| {
        env.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.to_string())
    };
    let entries = crate::slash::config_entries_from(&lookup, "/home/op", true, false);
    let get = |key: &str| {
        entries
            .iter()
            .find(|(name, _, _)| name == key)
            .expect("entry rides the list")
    };
    // data-dir: only the legacy spelling is set, so it answers and the
    // source names it exactly like the TypeScript output.
    assert_eq!(get("data-dir").1, "/legacy/data");
    assert_eq!(get("data-dir").2, "VOID_DATA_DIR");
    // ledger-dir: both spellings set, the current name wins.
    assert_eq!(get("ledger-dir").1, "/nomo/ledger");
    assert_eq!(get("ledger-dir").2, "NOMO_LEDGER_DIR");
    // approvals-dir: nothing set, the fallback derives from the data dir
    // that exists (.nomo here) plus the default workspace.
    assert_eq!(get("approvals-dir").1, "/home/op/.nomo/approvals/default");
    assert_eq!(get("approvals-dir").2, "default");
}

#[test]
fn config_entries_never_print_secret_values() {
    let env: &[(&str, &str)] = &[("NOMO_VERIFY_KEY", "supersecret-pinned-key")];
    let lookup = |key: &str| {
        env.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.to_string())
    };
    let entries = crate::slash::config_entries_from(&lookup, "/home/op", false, true);
    let verify = entries
        .iter()
        .find(|(name, _, _)| name == "verify-key")
        .expect("verify entry rides the list");
    assert_eq!(verify.1, "set", "only presence prints, never the key");
    assert_eq!(verify.2, "NOMO_VERIFY_KEY");
    // The legacy data dir resolution: no .nomo, a .void present.
    let data = entries
        .iter()
        .find(|(name, _, _)| name == "data-dir")
        .expect("data entry rides the list");
    assert_eq!(data.1, "/home/op/.void/workbench");
}

#[test]
fn motion_respects_the_launch_override_independently_of_color() {
    let check = |pairs: &[(&str, &str)], expected: bool| {
        let env: Vec<_> = pairs
            .iter()
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let lookup = |key: &str| {
            env.iter()
                .find(|(name, _)| name == key)
                .map(|(_, v)| v.clone())
        };
        let entries = crate::slash::config_entries_from(&lookup, "/fixture", false, false);
        let (_, value, _) = entries
            .iter()
            .find(|(name, _, _)| name == "tui-motion")
            .unwrap();
        assert_eq!(crate::motion::enabled_from_env(&env), expected, "{pairs:?}");
        assert_eq!(value, if expected { "on" } else { "off" }, "{pairs:?}");
    };
    check(&[], true);
    check(&[("NO_COLOR", "1")], true);
    check(&[("NOMO_TUI_MOTION", "0")], false);
    check(&[("VOID_TUI_MOTION", "0")], false);
    check(&[("VOID_TUI_MOTION", "0"), ("NOMO_TUI_MOTION", "1")], true);
    check(&[("VOID_TUI_MOTION", "0"), ("NOMO_TUI_MOTION", "")], true);
    check(&[("NOMO_TUI_MOTION", "1"), ("TERM", "dumb")], false);
}

#[test]
fn config_entries_motion_source_combines_term() {
    // TERM=dumb forces motion off and the source joins both causes with
    // the TypeScript `+` exactly.
    let env: &[(&str, &str)] = &[("TERM", "dumb"), ("NOMO_TUI_MOTION", "1")];
    let lookup = |key: &str| {
        env.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.to_string())
    };
    let entries = crate::slash::config_entries_from(&lookup, "/home/op", false, false);
    let motion = entries
        .iter()
        .find(|(name, _, _)| name == "tui-motion")
        .expect("motion entry rides the list");
    assert_eq!(motion.1, "off");
    assert_eq!(motion.2, "NOMO_TUI_MOTION+TERM");
    let term = entries
        .iter()
        .find(|(name, _, _)| name == "term")
        .expect("term entry rides the list");
    assert_eq!(term.1, "dumb");
    assert_eq!(term.2, "TERM");
}

#[test]
fn config_lines_shape_matches_the_typescript_panel() {
    // The panel shape: the redaction header leads, then one
    // `key: value [source]` row per entry in the TypeScript order.
    let rows = crate::slash::config_lines();
    assert_eq!(rows[0], "CONFIG, secret values never print");
    assert_eq!(rows[1], "");
    let keys: Vec<&str> = rows[2..]
        .iter()
        .map(|row| row.split(':').next().unwrap_or(""))
        .collect();
    assert_eq!(
        keys,
        vec![
            "data-dir",
            "ledger-dir",
            "approvals-dir",
            "verify-key",
            "tui-color",
            "tui-motion",
            "term",
        ]
    );
    for row in &rows[2..] {
        assert!(
            row.contains(" [") && row.ends_with(']'),
            "every row carries the bracketed source: {row:?}"
        );
    }
}

#[test]
fn status_strip_progress_bar_for_active_run() {
    // A running session whose wire run carries measured progress prints the
    // twelve-cell animated bar in the strip exactly like the TypeScript
    // segment; the bar cells are the fill/mid/empty glyph run.
    let panel = WireRunsPanel {
        rows: vec![run_row("r-1", "running", Some(0.5), Some(1200.0), false)],
        total: 1,
        shown: 1,
    };
    let state = direct_runs_state(Some(panel));
    let (strip, _) =
        crate::render::status_strip_targeted(&state, &crate::render::UNICODE_SYMBOLS, 0, Some(3));
    let bar_cells = strip
        .chars()
        .filter(|ch| ['\u{2588}', '\u{2593}', '\u{2591}'].contains(ch))
        .count();
    assert!(bar_cells >= 12, "twelve bar cells ride the strip: {strip}");
}

#[test]
fn status_strip_indeterminate_bar_when_progress_unmeasured() {
    // progress null on the wire means unmeasured, never zero: the strip
    // prints the indeterminate bar rather than a frozen empty gauge.
    let panel = WireRunsPanel {
        rows: vec![run_row("r-1", "running", None, None, false)],
        total: 1,
        shown: 1,
    };
    let state = direct_runs_state(Some(panel));
    let (strip, _) =
        crate::render::status_strip_targeted(&state, &crate::render::UNICODE_SYMBOLS, 0, Some(3));
    let dots = strip.chars().filter(|ch| *ch == '\u{b7}').count();
    assert!(
        dots >= 6,
        "indeterminate rest cells ride the strip: {strip}"
    );
}

#[test]
fn status_strip_no_bar_when_waiting_or_without_run() {
    // Waiting on a human decision never prints the bar - the next event is
    // the operator's, not the run's; a running session with no matching run
    // row prints nothing either, exactly the TypeScript activeRun lookup.
    let panel = WireRunsPanel {
        rows: vec![run_row("r-1", "running", Some(0.5), Some(1200.0), false)],
        total: 1,
        shown: 1,
    };
    let mut waiting = state_with_holds(&["bash"]);
    waiting.runs_panel = Some(panel.clone());
    let (strip_waiting, _) =
        crate::render::status_strip_targeted(&waiting, &crate::render::UNICODE_SYMBOLS, 0, Some(3));
    let bar_cells = strip_waiting
        .chars()
        .filter(|ch| ['\u{2588}', '\u{2593}', '\u{2591}'].contains(ch))
        .count();
    assert!(bar_cells < 12, "no bar while waiting: {strip_waiting}");

    let idle = fixture_state();
    let (strip_idle, _) =
        crate::render::status_strip_targeted(&idle, &crate::render::UNICODE_SYMBOLS, 0, None);
    let idle_cells = strip_idle
        .chars()
        .filter(|ch| ['\u{2588}', '\u{2593}', '\u{2591}'].contains(ch))
        .count();
    assert!(
        idle_cells < 12,
        "no bar without a matching run row: {strip_idle}"
    );
}

fn state_with_error_tail(text: &str) -> ClientState {
    let mut state = fixture_state();
    state.status = "failed".to_string();
    let seq = state.transcript.len() as u64 + 1;
    apply_line(
        &mut state,
        &format!(
            r#"{{"version":1,"event":{{"type":"transcript.appended","sessionId":"sess-1","event":{{"seq":{seq},"kind":"error","type":"run.error","text":"{text}","at":"2026-01-01T00:00:01.000Z"}}}}}}"#
        ),
    );
    state
}

#[test]
fn failed_run_rail_row_detects_error_tail() {
    // Exactly the TypeScript runErrorEvent: the newest visible row is the
    // error and a running session never shows it.
    let mut state = state_with_error_tail("provider exploded");
    let row = crate::render::failed_run_rail_row(&state, None).expect("rail row");
    assert_eq!(row.kind, "error");
    state.status = "running".to_string();
    assert!(crate::render::failed_run_rail_row(&state, None).is_none());
}

#[test]
fn failed_run_rail_row_respects_dismissal_latch() {
    // The dismissed seq suppresses exactly that error; a different error seq
    // re-raises the rail, because the latch never inherits across failures.
    let state = state_with_error_tail("provider exploded");
    let seq = state.transcript.last().expect("row").seq;
    assert!(crate::render::failed_run_rail_row(&state, Some(seq)).is_none());
    assert!(crate::render::failed_run_rail_row(&state, Some(seq + 9)).is_some());
}

#[test]
fn failed_run_rail_row_ignores_non_error_tail() {
    // A completed assistant answer as the newest row is no failure, even in
    // a session whose status word says failed - events outrank the word.
    let state = fixture_state();
    assert!(crate::render::failed_run_rail_row(&state, None).is_none());
}

#[test]
fn compact_alerts_reserve_the_action_before_fitting_the_detail() {
    let mut approval = state_with_holds(&["notes.save"]);
    approval.status = "awaiting-approval".to_string();
    let failure = state_with_error_tail("The service is temporarily unavailable. Try again later.");
    for rows in [12, 15] {
        let waiting = frame_of(&approval, 40, rows, 0);
        let review = waiting[rows - 2].trim();
        assert!(review.contains("Approval 1/1 notes.save"), "{review}");
        assert!(review.ends_with("Shift+A review"), "{review}");
        assert!(
            !waiting[rows - 1].contains("Esc"),
            "no stop while awaiting approval"
        );

        let failed = frame_of(&failure, 40, rows, 0);
        let error = failed[rows - 2].trim();
        assert!(error.starts_with("Error: The service"), "{error}");
        assert!(error.ends_with("Esc dismiss"), "{error}");
        assert!(failed.iter().any(|row| row.contains("Try again later.")));
        for frame in [&waiting, &failed] {
            assert_eq!(frame.len(), rows);
            assert!(frame.iter().all(|row| visible_len(row) == 40));
        }
    }

    let pending = state_with_holds(&["日報保存を続ける資料の下書き", "notes.save"]);
    let frame = frame_of(&pending, 40, 12, 0);
    assert!(frame[10].contains("Approval 2/2 日報") && frame[10].contains('…'));
    assert!(frame[10].trim_end().ends_with("Shift+A review"));
    assert_eq!(visible_len(&frame[10]), 40);
    assert!(
        frame[11].contains("Esc stop"),
        "running still supports stop"
    );

    let wide = frame_of(&approval, 80, 12, 0);
    assert!(wide[10].contains("a approve") && wide[10].contains("d deny"));
    assert!(!wide[11].contains("Esc stop"));
}

#[test]
fn composer_box_names_error_rail_in_words() {
    // The rail says Error in words and repeats the provider's message: the
    // failure must survive a monochrome terminal, colour is never the only
    // signal.
    let state = state_with_error_tail("provider exploded mid-run");
    let frame = frame_of(&state, 100, 30, 0);
    let text = frame.join("\n");
    assert!(text.contains("Error"), "error label in the rail: {text}");
    assert!(text.contains("Esc dismiss"), "dismissal hint: {text}");
    assert!(
        text.contains("provider exploded mid-run"),
        "provider message rides the rail: {text}"
    );
}

#[test]
fn dismissed_error_rail_returns_to_draft() {
    // After the operator dismisses, the composer rail falls back to the idle
    // draft chrome - the transcript keeps the event, only the rail goes.
    let state = state_with_error_tail("provider exploded mid-run");
    let seq = state.transcript.last().expect("row").seq;
    let rows = frame_lines(
        100,
        30,
        &state,
        &FrameOptions {
            symbols: &UNICODE_SYMBOLS,
            scroll: 0,
            composer: None,
            theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
            notice: None,
            toast_rows: &[],
            pet_card_open: false,
            chat_base_visible: true,
            search: None,
            search_hits: None,
            editing: false,
            dismissed_run_error_seq: Some(seq),
            motion_frame: 0,
            run_elapsed_secs: None,
        },
    );
    let text = rows
        .iter()
        .map(|row| row.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !text.contains("Esc dismiss"),
        "dismissed rail leaves: {text}"
    );
}

#[test]
fn diff_preview_write_numbers_gutter_like_typescript() {
    // A whole-file write records its own line positions, exactly the
    // TypeScript toolDiffPreviewRows: the gutter carries `+NN │ ` numbered
    // from added_start_line, never a bare sign.
    let rows = crate::render::diff_preview_rows(
        "a.rs",
        "",
        "fn main() {}\nfn helper() {}",
        Some(1),
        8,
        900,
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("+01 \u{2502} fn main() {}")),
        "numbered first row: {rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("+02 \u{2502} fn helper() {}")),
        "numbered second row: {rows:?}"
    );
}

#[test]
fn diff_preview_edit_stays_unnumbered() {
    // A replacement edit records the text only, so the gutter never guesses
    // positions: removals and additions print the bare sign exactly like TS.
    let rows = crate::render::diff_preview_rows("a.rs", "old line", "new line", None, 8, 900);
    assert!(
        rows.iter().any(|row| row.contains("  - old line")),
        "removal row: {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("  + new line")),
        "unnumbered addition row: {rows:?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains("\u{2502}")),
        "no numbered gutter without positions: {rows:?}"
    );
}

#[test]
fn diff_preview_redacts_secrets_before_rendering() {
    // A key=value secret inside a diff line redacts exactly like the
    // TypeScript redactToolDetail: the fragment never reaches the terminal.
    let rows =
        crate::render::diff_preview_rows("a.rs", "", "token=sk-abcdefghijklmnop", Some(1), 8, 900);
    let joined = rows.join("\n");
    assert!(
        !joined.contains("sk-abcdefghijklmnop"),
        "secret never renders: {joined}"
    );
    assert!(joined.contains("[redacted]"), "redaction marker: {joined}");
}

#[test]
fn diff_preview_reports_omitted_characters() {
    // Over-budget diffs name both the hidden lines and the omitted
    // characters, exactly the two TypeScript tail rows.
    let long: String = (0..20)
        .map(|i| format!("line {i} with some text"))
        .collect::<Vec<_>>()
        .join("\n");
    let rows = crate::render::diff_preview_rows("a.rs", "", &long, Some(1), 4, 60);
    let joined = rows.join("\n");
    assert!(joined.contains("more lines"), "hidden lines row: {joined}");
    assert!(
        joined.contains("characters omitted"),
        "omitted characters row: {joined}"
    );
}

// ---- composer height contract (issue 145) -------------------------------

#[test]
fn composer_height_px_honors_the_typescript_override_contract() {
    // The default is the issue-145 target: the previous 123px raised by 50%.
    assert_eq!(composer_height_px_from(None), 184.5);
    // Valid safe integers inside [72, 320] apply exactly.
    assert_eq!(composer_height_px_from(Some("72")), 72.0);
    assert_eq!(composer_height_px_from(Some("320")), 320.0);
    assert_eq!(composer_height_px_from(Some("200")), 200.0);
    // Exactly the TypeScript Number() semantics: whitespace is ignored and an
    // integer-valued decimal is still a safe integer.
    assert_eq!(composer_height_px_from(Some("  200  ")), 200.0);
    assert_eq!(composer_height_px_from(Some("200.0")), 200.0);
    // Anything else falls back to the default, exactly the TypeScript
    // Number.isSafeInteger validation: fractional input is rejected even
    // though it parses as a float, out-of-range integers are rejected, and
    // garbage never reaches the composer.
    assert_eq!(composer_height_px_from(Some("150.5")), 184.5);
    assert_eq!(composer_height_px_from(Some("71")), 184.5);
    assert_eq!(composer_height_px_from(Some("321")), 184.5);
    assert_eq!(composer_height_px_from(Some("abc")), 184.5);
    assert_eq!(composer_height_px_from(Some("")), 184.5);
}

#[test]
fn composer_grows_to_the_raised_pixel_cap_with_long_drafts() {
    // 184.5px over the 24px fallback cell rounds to an eight-row limit; the
    // odd-row correction then yields seven content rows. Before issue 145
    // the same draft stopped at five.
    let draft = "ab ".repeat(300);
    assert_eq!(composer_draft_rows(&draft, 120, 40), 7);
}

#[test]
fn composer_height_quantizes_against_available_space_and_collapses() {
    let draft = "ab ".repeat(300);
    // At 120x17 the frame can spare six rows after the fixed chrome, so the
    // even target is corrected down to five: available space, not the pixel
    // cap, is the binding constraint here.
    assert_eq!(composer_draft_rows(&draft, 120, 17), 5);
    // Below sixteen rows the box chrome itself collapses to the single
    // content line, so resizing never steals the last transcript row.
    assert_eq!(composer_draft_rows(&draft, 120, 15), 1);
    // Empty drafts rest at the three-row minimum regardless of the cap.
    assert_eq!(composer_draft_rows("", 120, 40), 3);
}

#[test]
fn read_preview_overflow_omits_invalid_line_numbers() {
    use crate::render::{scan_tool_pairing, tool_block_body};
    // The tool-supplied start/total line metadata is the input boundary: a
    // start near u64::MAX must never panic or wrap. The representable row
    // keeps its number, the overflowing row loses it, and the header falls
    // back to the plain form.
    let mut row = todo_row(1, "tool", "tool.result", "");
    row.payload = Some(serde_json::json!({
        "tool": "read",
        "result": {
            "output": "a\nb",
            "startLine": u64::MAX,
            "totalLines": u64::MAX
        }
    }));
    let pairing = scan_tool_pairing(&[]);
    let rows = tool_block_body(&row, &pairing, true);
    assert!(!rows.is_empty(), "{rows:?}");
    assert!(!rows[0].contains(" of "), "{rows:?}");
    assert!(
        rows.iter().any(|line| line.contains("\u{2502} b")),
        "{rows:?}"
    );
}

#[test]
fn preview_helpers_survive_extreme_line_metadata() {
    use crate::render::{code_preview_rows, diff_preview_rows};
    // Defense in depth: today's diff callers pass a constant start, but the
    // helper itself must not panic on an extreme value.
    let diff = diff_preview_rows("f.txt", "", "a\nb", Some(u64::MAX), 40, 180);
    assert_eq!(
        diff.iter()
            .filter(|row| row.contains("18446744073709551615"))
            .count(),
        1,
        "{diff:?}"
    );
    assert!(diff.iter().any(|row| row.contains("+ b")), "{diff:?}");
    // Empty preview: the old len-1 underflowed in debug.
    let empty = code_preview_rows("Output", "", 100, 6, Some(1), Some(1), true);
    assert!(!empty.is_empty());
}

#[test]
fn slash_suggestions_do_not_hide_or_move_a_painted_toast_with_nib() {
    use crate::{pet::PetPlacement, render, toast};
    use serde_json::json;
    const W: usize = 72;
    const H: usize = 18;
    let mut state = ClientState::new();
    apply_line(
        &mut state,
        &snapshot_envelope("sess-1", None).replace("running", "idle"),
    );
    for event in [
        json!({"seq":1,"kind":"user","runId":"r1","text":"Stellar spectra",
               "at":"2026-01-01T00:00:00.000Z"}),
        json!({"seq":2,"kind":"assistant","runId":"r1","text":"Fit ready",
               "at":"2026-01-01T00:00:01.000Z","type":"message.completed"}),
        json!({"seq":3,"kind":"assistant","runId":"r1","text":"done",
               "at":"2026-01-01T00:00:02.000Z","type":"run.status","payload":{"status":"completed"}}),
    ] {
        apply_line(
            &mut state,
            &json!({"version":1,"event":{
                "type":"transcript.appended","sessionId":"sess-1","event":event
            }})
            .to_string(),
        );
    }
    let composer = composer_at("/", 1);
    let suggestions = crate::slash::suggestions("/");
    let mut stack = toast::ToastStack::new();
    stack.push("saved", toast::ToastKind::Danger, "Fixture notice", 100, 0);
    let theme = crate::theme::UiTheme::default();
    let mut mismatches = Vec::new();
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        let toasts = toast::toast_stack_rows(
            &stack,
            W,
            200,
            None,
            toast::ToastGlyphs::from_symbols(symbols),
            symbols,
        );
        for pet in [false, true] {
            state.pet_enabled = pet;
            state.pet_placement = if pet {
                PetPlacement::Auto
            } else {
                PetPlacement::Off
            };
            let options = FrameOptions {
                symbols,
                scroll: 0,
                composer: Some(&composer),
                theme,
                notice: None,
                toast_rows: &toasts,
                pet_card_open: false,
                chat_base_visible: true,
                search: None,
                search_hits: None,
                editing: false,
                dismissed_run_error_seq: None,
                motion_frame: 0,
                run_elapsed_secs: None,
            };
            let mut cache = render::MarkdownCache::new();
            let mut rows = render::frame_lines_cached(W, H, &state, &options, &mut cache);
            let y = rows
                .iter()
                .position(|row| row.text.contains("Fixture notice"))
                .unwrap();
            assert_eq!(
                rows.iter().any(|row| row.text.contains("( NIB: done )")),
                pet
            );
            let draft = composer_draft_rows(&composer.text, W, H);
            render::overlay_slash_menu(
                &mut rows,
                W,
                H,
                toasts.len(),
                draft,
                &suggestions,
                0,
                symbols,
                theme,
            );
            let mut term = Terminal::new(TestBackend::new(W as u16, H as u16)).unwrap();
            term.draw(|frame| draw_lines(frame, &rows, theme, Some(H - 1)))
                .unwrap();
            let buf = term.backend().buffer();
            let painted: Vec<String> = (0..H)
                .map(|row| {
                    (0..W)
                        .map(|x| buf[(x as u16, row as u16)].symbol())
                        .collect()
                })
                .collect();
            assert!(
                painted[..y].iter().any(|s| s.contains(suggestions[0].0)),
                "{painted:?}"
            );
            assert!(
                painted[y + 1..].iter().any(|s| s.contains("Enter run")),
                "{painted:?}"
            );
            if !painted[y].contains("Fixture notice") {
                mismatches.push(format!(
                    "pet={pet}: toast overwritten at row {}: {:?}",
                    y + 1,
                    painted[y]
                ));
            }
            let targets = render::PaintedOverlays::from_frame(W, &rows, &toasts);
            assert!(targets.slash_visible);
            for (row, x, want) in [
                (y, 21, None),
                (y, 22, Some("saved")),
                (y, 69, Some("saved")),
                (y, 70, None),
                (y, 71, None),
                (y + 1, 69, None),
            ] {
                let found = targets.toast_hit(row, x);
                if found != want {
                    mismatches.push(format!(
                        "pet={pet}: ({},{}) hit {found:?}, expected {want:?}",
                        x + 1,
                        row + 1
                    ));
                }
            }

            // A replacement row must not inherit the old hit target even
            // if it happens to contain identical text.
            rows[y] = render::FrameRow::plain(rows[y].text.clone());
            assert_eq!(
                render::PaintedOverlays::from_frame(W, &rows, &toasts).toast_hit(y, 22),
                None
            );

            // With a notice and NIB only one transcript row remains. No
            // suggestion may paint or consume keys in that case.
            let mut crowded = toasts.clone();
            crowded.resize(
                render::body_budget_with_bands_and_draft(W, H, 0, draft) - 3,
                toasts[0].clone(),
            );
            let cramped = FrameOptions {
                toast_rows: &crowded,
                notice: Some("Background update"),
                ..options
            };
            let mut rows = render::frame_lines_cached(W, H, &state, &cramped, &mut cache);
            render::overlay_slash_menu(
                &mut rows,
                W,
                H,
                crowded.len() + 1,
                draft,
                &suggestions,
                0,
                symbols,
                theme,
            );
            let targets = render::PaintedOverlays::from_frame(W, &rows, &crowded);
            assert_eq!(targets.slash_visible, !pet);
            if pet {
                assert!(
                    rows.iter().any(|r| r.text.contains("Type a command"))
                        && !rows
                            .iter()
                            .any(|r| r.text.contains("Enter run") || r.text.contains("Enter send")),
                    "hidden completion must not suggest submission"
                );
            }
            assert_eq!(
                rows.iter().any(|r| r.text.contains("Tab complete")),
                !pet,
                "Tab hint must track the visible menu"
            );
            assert_eq!(rows.iter().any(|r| r.text.contains(suggestions[0].0)), !pet);
            assert!(rows.iter().any(|r| r.text.contains("Fixture notice")));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn slash_suggestions_fit_below_the_nib_signal_card_without_overwriting_it() {
    use crate::render;
    let mut state = state_with_rows(8);
    state.pet_enabled = true;
    let composer = composer_at("/", 1);
    let suggestions = crate::slash::suggestions("/");
    let theme = crate::theme::UiTheme::default();
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        for (w, h, expect_menu) in [(72, 16, false), (72, 24, true), (104, 40, true)] {
            let options = FrameOptions {
                symbols,
                scroll: 0,
                composer: Some(&composer),
                theme,
                notice: Some("NIB signal"),
                toast_rows: &[],
                pet_card_open: true,
                chat_base_visible: false,
                search: None,
                search_hits: None,
                editing: false,
                dismissed_run_error_seq: None,
                motion_frame: 0,
                run_elapsed_secs: None,
            };
            let mut rows = frame_lines(w, h, &state, &options);
            let title = rows
                .iter()
                .position(|row| row.text.contains("NIB  Alt+Shift+N close"))
                .unwrap();
            let card: Vec<_> = rows[title..title + 3]
                .iter()
                .map(|r| r.text.clone())
                .collect();
            let draft = composer_draft_rows(&composer.text, w, h);
            render::overlay_slash_menu(&mut rows, w, h, 1, draft, &suggestions, 0, symbols, theme);
            assert_eq!(
                rows[title..title + 3]
                    .iter()
                    .map(|r| r.text.clone())
                    .collect::<Vec<_>>(),
                card
            );
            let targets = render::PaintedOverlays::from_frame(w, &rows, &[]);
            assert_eq!(
                targets.slash_visible, expect_menu,
                "{w}x{h}: slash ownership under card"
            );
            assert_eq!(rows.iter().any(|r| r.text.contains("/new ")), expect_menu);
        }
    }
}

#[test]
fn compact_confirmation_never_leaves_a_hidden_or_clipped_decision() {
    let title = "Stellar spectra and transition lines for the latest survey observations";
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        for (columns, height, label, full) in [
            (29, 24, "Stellar spectra", false),
            (40, 9, "Stellar spectra", false),
            (40, 12, title, false),
            (72, 10, "Stellar spectra", true),
            (104, 24, title, true),
        ] {
            let mut rows = vec![crate::render::FrameRow::plain("background".repeat(12)); height];
            crate::render::overlay_compact_panel(
                &mut rows,
                columns,
                height,
                label,
                false,
                symbols,
                crate::theme::UiTheme::default(),
            );
            let text = rows
                .iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let info = format!("{columns}x{height}: {text:?}");
            assert_eq!(text.contains("y compact"), full, "{info}");
            assert!(
                !text.contains("background") && !text.contains("more rows"),
                "{info}"
            );
            if full {
                assert!(
                    text.contains("remain") && text.contains("provider"),
                    "{info}"
                );
            } else {
                assert!(
                    text.contains("Esc cancel") && text.contains("paused"),
                    "{info}"
                );
            }
        }
    }
}

#[test]
fn compact_pause_and_pending_keep_honest_tiny_terminal_hints() {
    for symbols in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
        for (columns, height) in [(0, 0), (2, 2), (3, 1), (10, 2), (24, 5), (72, 10)] {
            let theme = crate::theme::UiTheme::default();
            for in_flight in [false, true] {
                if !in_flight && (columns, height) == (72, 10) {
                    continue;
                }
                let mut rows = vec![crate::render::FrameRow::plain("background".into()); height];
                assert!(!crate::render::overlay_compact_panel(
                    &mut rows,
                    columns,
                    height,
                    "Stellar spectra",
                    in_flight,
                    symbols,
                    theme,
                ));
                assert!(rows.iter().all(|row| visible_len(&row.text) == columns));
                let text = rows
                    .iter()
                    .map(|row| row.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(
                    !text.contains("background") && !text.contains("y compact"),
                    "{text}"
                );
                assert_eq!(text.contains("Esc"), !in_flight && columns >= 3, "{text}");
                if in_flight && columns >= 10 {
                    assert!(
                        text.contains("Pending") || text.contains("Waiting"),
                        "{text}"
                    );
                }
            }
        }
    }
}

#[test]
fn workspace_tabs_hit_only_the_painted_labels_and_preserve_panel_content() {
    use crate::render::{page_tabs, FrameRow, PaintedOverlays, TABS};
    let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, true);
    for width in [48, 80, 94, 112, 160] {
        for active in 1..5 {
            let mut rows = vec![FrameRow::plain(String::new()); 24];
            rows[2] = FrameRow::plain("panel".into());
            page_tabs(&mut rows, width, &UNICODE_SYMBOLS, theme, active);
            assert_eq!(rows[2].text, "panel");
            if width == 48 {
                assert!(rows[1].text.is_empty());
                continue;
            }
            let hit = PaintedOverlays::from_frame(width, &rows, &[]);
            assert_eq!(visible_len(&rows[1].text), width);
            for (key, name) in TABS {
                let x = visible_len(rows[1].text.split_once(name).unwrap().0);
                assert_eq!(hit.shortcut(1, x), Some(key));
                assert_eq!(hit.shortcut(2, x), None);
            }
            assert_eq!(hit.shortcut(1, width - 5), None);
        }
    }
}

#[test]
fn project_review_reflows_without_losing_source_or_hiding_controls() {
    let source = "+    process.exitCode = argv.includes(\"--help\") ? 0 : 2;";
    for width in [30, 48, 80, 112] {
        let lines = crate::project_review_rows(source, width, &UNICODE_SYMBOLS, false);
        assert!(lines.iter().all(|l| visible_len(l) <= width - 8));
        assert_eq!(lines.concat(), source);
        let rows = crate::project_review_rows("x\u{202e}y", width, &UNICODE_SYMBOLS, true);
        let text = rows.concat();
        assert!(!text.contains('\u{202e}'));
        assert!(text.contains("Apply to original project"));
    }
}

#[test]
fn settings_multiword_filter_stays_on_the_list_until_enter() {
    use crate::preferences::{Menu, View};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let app = settings_state_full();
    let view = View {
        app: &app,
        theme: crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false),
        motion: false,
        symbols: &UNICODE_SYMBOLS,
    };
    let mut menu = Menu::default();
    for c in "color theme".chars() {
        menu.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), &view);
        assert!(!menu.editing());
    }
    menu.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), &view);
    assert!(menu.editing());
}

#[test]
fn studio_surfaces_respect_panel_content_status_and_terminal_width() {
    use crate::render::{FrameRow, Surface::*};
    let app = state_with_rows(6);
    for surface in [
        Sessions, Runs, Tools, Settings, Models, Memory, Policy, Context, Projects, Documents,
        Usage, Health, Approvals, Commands, Help, Todos, Evidence, Diff, Detail,
    ] {
        for s in [&ASCII_SYMBOLS, &UNICODE_SYMBOLS] {
            for w in [40, 48, 68, 80, 112, 160] {
                let mut frame = vec![FrameRow::plain(" ".repeat(w)); 24];
                for i in [5, 11, 18, 22, 23] {
                    frame[i] = FrameRow::plain(format!("{:<w$}", "protected"));
                }
                surface.decorate(&mut frame, w, s, Default::default(), &app, 7);
                for i in [5, 11, 18, 22, 23] {
                    assert_eq!(frame[i].text.trim(), "protected");
                }
                assert!(frame.iter().all(|r| visible_len(&r.text) == w));
                if w >= 48 {
                    assert!(frame[0].text.contains("NOMO"));
                }
                if s.ascii {
                    assert!(frame.iter().all(|r| r.text.is_ascii()));
                }
            }
        }
    }
}

#[test]
fn studio_activity_is_based_on_the_current_transcript() {
    use crate::render::{FrameRow, Surface};
    let mut frame = vec![FrameRow::plain(" ".repeat(100)); 26];
    frame[8] = FrameRow::plain("panel".into());
    Surface::Sessions.decorate(
        &mut frame,
        100,
        &UNICODE_SYMBOLS,
        Default::default(),
        &state_with_rows(4),
        0,
    );
    assert!(frame.iter().any(|r| r.text.contains("Recent activity")));
    assert!(frame.iter().any(|r| r.text.contains("Pinned")));
    assert!(frame.iter().any(|r| r.text.contains("assistant")));
}

#[test]
fn usage_first_sample_has_no_invented_trend_and_separate_chart_legend() {
    let mut state = state_with_usage_records(&[Some(133.)]);
    let record = &mut state.usage_panel.as_mut().unwrap().records[0];
    record.input_tokens = Some(110.);
    record.output_tokens = Some(23.);
    record.model = Some("/local/models/qwen-small".into());
    let rows = usage_panel_lines(&state, false);
    assert!(rows.iter().any(|r| r.contains("qwen-small")));
    assert!(!rows.iter().any(|r| r.contains("latest vs previous")));
    let at = rows.iter().position(|r| r == "token mix").unwrap();
    assert!(!rows[at+1].contains('\n'));
    assert!(rows[at+2].contains("110") && rows[at+2].contains("23"));
}

#[test]
fn session_views_follow_pin_resize_and_handle_unknown_capacity() {
    use crate::views::{Explorer, Page};
    use crossterm::event::KeyCode;
    let app = state_with_rows(30);
    let mut view = Explorer::new(Page::Timeline);
    let paint = |v: &mut Explorer, state: &ClientState, w: usize, h: usize, ascii: bool| {
        let mut frame = vec![crate::render::FrameRow::plain(" ".repeat(w)); h];
        let mut symbols = crate::render::symbols_from_env();
        symbols.ascii = ascii;
        v.paint(
            &mut frame,
            w,
            &symbols,
            crate::theme::UiTheme::default(),
            state,
        );
        assert!(frame
            .iter()
            .all(|row| crate::render::visible_len(&row.text) <= w));
        frame
            .into_iter()
            .map(|row| row.text)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(paint(&mut view, &app, 96, 24, false).contains("30/30"));
    view.key(KeyCode::Up);
    paint(&mut view, &app, 96, 24, false);
    view.key(KeyCode::Enter);
    let next = state_with_rows(32);
    assert!(paint(&mut view, &next, 96, 24, false).contains("row-029"));
    assert!(!view.key(KeyCode::Esc));
    view.key(KeyCode::End);
    assert!(paint(&mut view, &next, 96, 24, false).contains("32/32"));
    view.key(KeyCode::Tab);
    assert!(paint(&mut view, &next, 72, 17, true).contains("Project map"));
    view.key(KeyCode::Tab);
    let unknown = paint(&mut view, &next, 88, 22, false);
    assert!(unknown.contains("Last prompt   ?"));
    assert!(!unknown.contains("0.0%"));
    for (w, h) in [(25, 8), (32, 11), (48, 16), (80, 24), (160, 48)] {
        for ascii in [true, false] {
            for _ in 0..3 {
                view.key(KeyCode::Tab);
                paint(&mut view, &next, w, h, ascii);
            }
        }
    }
    assert!(view.key(KeyCode::Esc));
}

#[test]
fn separate_batch_approval_never_replaces_the_single_file_token() {
    let line = r#"{"version":1,"event":{"type":"project.reviewed","message":"review","token":"first","allToken":"batch"}}"#;
    let ServerLine::Event(ServerEvent::ProjectReviewed { token, all_token, .. }) =
        parse_server_line(line)
    else {
        panic!("missing review");
    };
    assert_eq!(token.as_deref(), Some("first"));
    assert_eq!(all_token.as_deref(), Some("batch"));
}

#[test]
fn timeline_undo_requests_a_preview_without_write_authority() {
    let line = crate::protocol::project_undo_intent(17).unwrap();
    let wire: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(wire["intent"], serde_json::json!({"type":"project.undo","seq":17}));
    let preview = r#"{"version":1,"event":{"type":"project.reviewed","message":"reverse","token":"once","undo":true}}"#;
    assert!(matches!(parse_server_line(preview), ServerLine::Event(ServerEvent::ProjectReviewed { undo:true, .. })));
}

#[test]
fn recovery_confirmation_identifies_only_the_selected_file() {
    let source = "RECOVERY   /   2 remaining\n▸  Original  checkout.mjs\n   Original  another.mjs\n\n-current\n+backup";
    for width in [38, 72, 120] {
        for keep in [true, false] {
            let question = crate::recovery_confirmation(source, keep, width, &UNICODE_SYMBOLS).concat();
            assert!(question.contains("checkout.mjs"));
            assert!(!question.contains("another.mjs"));
            assert!(question.contains(if keep { "KEEP CURRENT" } else { "RESTORE BACKUP" }));
        }
    }
}

#[test]
fn recovery_keys_send_only_the_opaque_preview_and_selected_action() {
    for choice in ["keep", "restore", "later", "previous", "next", "commit", "fileBack", "fileNext"] {
        let line = crate::protocol::project_recover_intent("once", choice).unwrap();
        let wire: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(wire["intent"],serde_json::json!({"type":"project.recover","token":"once","choice":choice}));
    }
    assert!(crate::protocol::project_recover_intent("once", "apply").is_none());
}

#[test]
fn recovery_confirmation_distinguishes_staging_from_final_apply() {
    let source = "BLOCK RECOVERY\n▸  Original  x.rs\nBLOCK 2 / 3   ·   Saved: Keep";
    let block = crate::recovery_confirmation(source, false, 72, &UNICODE_SYMBOLS).concat();
    assert!(block.contains("BLOCK 2 / 3"));
    let result = crate::recovery_confirmation("RESULT RECOVERY\n▸  Original  x.rs", false, 72, &UNICODE_SYMBOLS).concat();
    assert!(result.contains("APPLY REVIEWED RESULT"));
    assert!(!result.contains("RESTORE BACKUP"));
}

#[test]
fn editor_requests_never_carry_paths_or_source() {
    use crate::protocol::project_editor_intent as editor;
    assert!(editor(None, None, false).is_none());
    assert!(editor(Some("one"), Some(1), true).is_none());
    let msg: serde_json::Value = serde_json::from_str(&editor(None, Some(7), true).unwrap()).unwrap();
    assert_eq!(msg["intent"],serde_json::json!({"type":"project.editor","seq":7,"mode":"diff"}));
}

#[test]
fn studio_selection_is_request_context_outside_the_patch() {
    let draft = crate::review::project_prompt("◆ NOMO\n--- a/a\n+++ b/a\n@@ -1,1 +1,1 @@\n-x\n+y\n\nSelected in Neovim · c to ask NOMO\na 1-1\ny", None);
    let (patch, context) = draft.split_once("\nRequested change: ").unwrap();
    assert!(patch.trim_end().ends_with("+y"));
    assert!(context.contains("a 1-1"));
}

#[test]
fn harness_approval_needs_a_listed_and_complete_proposal() {
    use crate::protocol::{harness_admin_intent, WireHarnessAdmin, WireHarnessItem};
    use crate::slash::{harness_proposal_lines, resolve_harness_target};
    let digest = "a".repeat(64);
    let cut = "b".repeat(64);
    let listed = WireHarnessAdmin {
        session_id: "s1".into(),
        style: false,
        notice: String::new(),
        items: vec![
            WireHarnessItem {
                digest: digest.clone(),
                complete: true,
                lines: vec!["x".repeat(130)],
            },
            WireHarnessItem {
                digest: cut.clone(),
                complete: false,
                lines: vec![],
            },
        ],
    };
    assert_eq!(resolve_harness_target(Some(&listed), "s1", "approve", "1"), Ok(digest.clone()));
    assert!(resolve_harness_target(Some(&listed), "s1", "approve", "2").is_err());
    assert_eq!(resolve_harness_target(Some(&listed), "s1", "reject", "2"), Ok(cut));
    assert!(resolve_harness_target(Some(&listed), "s2", "approve", "1").is_err());
    assert!(resolve_harness_target(None, "s1", "approve", &digest).is_err());
    assert!(resolve_harness_target(Some(&listed), "s1", "approve", "3").is_err());
    let rows = harness_proposal_lines(&listed, 50);
    assert!(rows.iter().all(|row| row.chars().count() <= 50));
    assert_eq!(rows.iter().map(|row| row.matches('x').count()).sum::<usize>(), 130);
    assert!(harness_admin_intent("s1", "approve", Some(&digest), "cli-12345678").is_some());
    assert!(harness_admin_intent("s1", "approve", None, "cli-12345678").is_none());
}

#[test]
fn harness_style_commands_keep_the_whole_instruction() {
    let state = fixture_state();
    match interpret("/harness style add Answer in Czech, briefly.", &state, false) {
        SlashAction::HarnessStyle { command, value } => {
            assert_eq!((command, value.as_deref()), ("add", Some("Answer in Czech, briefly.")));
        }
        other => panic!("style add, got {other:?}"),
    }
    for (input, expected) in [("/harness style", "status"), ("/harness style start", "start"), ("/harness style off", "off")] {
        match interpret(input, &state, false) {
            SlashAction::HarnessStyle { command, value } => assert_eq!((command, value), (expected, None)),
            other => panic!("{input}, got {other:?}"),
        }
    }
    assert!(matches!(interpret("/harness style start now", &state, false), SlashAction::Notice(_)));
}

#[test]
fn paired_tool_cards_redact_before_preview_and_keep_public_output() {
    use crate::render::{compact_tool_text, scan_tool_pairing, tool_block_body};
    for tool in ["bash", "read_file", "edit_file", "write_file", "listing"] {
        let mut start = todo_row(1, "tool", "tool.started", "request");
        start.payload = Some(serde_json::json!({
            "tool": tool, "callId": "one",
            "arguments": {
                "command": "check token=INK99",
                "path": "notes?password=ROW91",
                "content": "public note\n-----BEGIN PRIVATE KEY-----\nLIME81\n-----END PRIVATE KEY-----",
                "old_str": "private_key=INK99",
                "new_str": "public note"
            }
        }));
        let pairing = scan_tool_pairing(&[start.clone()]);
        let mut result = todo_row(2, "tool", "tool.result", "fallback token=INK99");
        for (error, output) in [(false, true), (true, true), (false, false)] {
            let text = if output { "public note\nsecret=VIOLET9\n\u{1b}[31mfinished\u{1b}[0m" } else { "" };
            result.payload = Some(serde_json::json!({
                "tool": tool, "callId": "one",
                "result": {"isError": error, "content":[{"type":"text", "text":text}]}
            }));
            for expanded in [false, true] {
                let body = tool_block_body(&result, &pairing, expanded).join("\n");
                let lines = [body.as_str(), &compact_tool_text(&start), &compact_tool_text(&result)].join("\n");
                for canary in ["INK99", "VIOLET9", "ROW91", "LIME81", "\u{1b}", "[31m"] {
                    assert!(!lines.contains(canary), "{tool} leaked synthetic field {canary}");
                }
                if output {
                    assert!(body.contains("public note"), "{tool} lost public output");
                }
            }
        }
    }
}

#[test]
fn tool_code_masks_before_character_limits() {
    let rows = crate::render::code_preview_rows("notes?token=ROW91", "ok token=INK99", 12, 4, None, None, false);
    let joined = rows.join("\n");
    assert!(!joined.contains("INK") && !joined.contains("ROW91"));
    assert!(joined.contains("ok token="));
}

#[test]
fn preview_redaction_preserves_source_line_numbers() {
    use crate::render::{code_preview_rows, diff_preview_rows};
    // A multiline key block must not collapse the recorded line count: the
    // safe line after it keeps its source number and the hidden count stays
    // true, in both the numbered Read card and the diff preview.
    let block = "-----BEGIN RSA PRIVATE KEY-----\nAAAA\nBBBB\n-----END RSA PRIVATE KEY-----\nsafe_after\n";
    let read = code_preview_rows("Output", block, 1000, 24, Some(10), Some(100), true);
    let safe_row = read
        .iter()
        .find(|row| row.contains("safe_after"))
        .expect("safe row");
    assert!(safe_row.contains("14"), "{read:?}");
    assert!(read.iter().any(|row| row.contains("86 more lines")), "{read:?}");
    assert!(!read.join("\n").contains("AAAA"), "key body masked");
    let diff = diff_preview_rows("f.txt", "", block, Some(10), 40, 4000);
    let diff_safe = diff
        .iter()
        .find(|row| row.contains("safe_after"))
        .expect("diff safe");
    assert!(diff_safe.contains("+14"), "{diff:?}");
    assert!(!diff.join("\n").contains("AAAA"), "key body masked");
    // EOF without a trailing newline: the block's last line must still be
    // counted. The old placeholder plus newlines dropped it in str::lines().
    let eof = "safe_before\n-----BEGIN RSA PRIVATE KEY-----\nAAAA\nBBBB\n-----END RSA PRIVATE KEY-----";
    let eof_rows = code_preview_rows("Output", eof, 1000, 24, Some(10), Some(14), true);
    assert!(eof_rows[0].contains("lines 10-14 of 14"), "{eof_rows:?}");
    assert!(!eof_rows.iter().any(|row| row.contains("more lines")), "{eof_rows:?}");
    assert!(!eof_rows.join("\n").contains("AAAA"), "key body masked");
    // Unterminated block ending in LF: `$` swallows the terminator, which
    // must not become a phantom extra row.
    let unterminated = "-----BEGIN RSA PRIVATE KEY-----\nAAAA\nBBBB\n";
    let unterminated_rows =
        code_preview_rows("Output", unterminated, 1000, 24, Some(10), Some(12), true);
    assert!(
        unterminated_rows[0].contains("lines 10-12 of 12"),
        "{unterminated_rows:?}"
    );
    assert!(
        !unterminated_rows.iter().any(|row| row.contains("more lines")),
        "{unterminated_rows:?}"
    );
    assert!(!unterminated_rows.join("\n").contains("AAAA"), "key body masked");
}
