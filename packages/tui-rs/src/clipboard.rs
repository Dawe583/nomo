//! Clipboard copy surface, mirroring the TypeScript contract exactly
//! (packages/cli/src/tui/clipboard.ts + workspace-runner.ts copyWorkspaceText).
//!
//! The ladder: OS clipboard commands first, OSC52 terminal fallback second.
//! The terminal write proves the control sequence was sent, never that the
//! terminal accepted it into its clipboard - the notice wording keeps that
//! distinction, exactly like TS.
//!
//! Copying runs on a detached thread so the UI loop never blocks; the
//! outcome arrives through an mpsc channel the event loop polls. The OSC52
//! write itself happens on the UI thread between frames, so the sequence
//! can never interleave with frame bytes on /dev/tty.
//!
//! Rapid repeated gestures spawn parallel copy threads deliberately: each
//! carries its own text snapshot, the channel serializes outcome delivery,
//! and the UI thread serializes every OSC52 write. For the system clipboard
//! the newest accepted write wins, matching the TypeScript loose queue
//! whose own comment says the newest gesture wins.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// TS OSC52_CLIPBOARD_MAX_BYTES exactly: oversize copies fail honestly,
/// never truncate text the operator asked to copy.
pub const OSC52_CLIPBOARD_MAX_BYTES: usize = 64 * 1024;

/// What one copy attempt resolved to. The OSC52 variant carries the exact
/// sequence bytes; the UI thread writes them itself so terminal writes stay
/// serialized with frame rendering.
pub enum CopyOutcome {
    /// An OS clipboard command accepted the text.
    System,
    /// Every OS command failed; the sequence is ready for the UI thread to
    /// write. Never constructed for oversize text - that is `TooLarge`.
    Osc52(String),
    /// OS clipboard unavailable and the copy exceeds the OSC52 budget.
    TooLarge,
    /// OS clipboard unavailable for a copy that would fit the OSC52 budget,
    /// but nothing wrote it (kept for completeness of the TS ladder shape:
    /// in this client the UI thread write itself is infallible modulo a dead
    /// terminal, which ends the session anyway).
    Unavailable,
}

/// The exact TS notice strings, one place so tests pin them.
pub const NOTICE_SYSTEM: &str = "Prompt copied to clipboard.";
pub const NOTICE_TERMINAL: &str = "Prompt sent to terminal clipboard.";
pub const NOTICE_EMPTY: &str = "There is no prompt to copy.";
pub const NOTICE_TOO_LARGE: &str =
    "Clipboard is unavailable and the copy is too large for the terminal clipboard fallback.";
pub const NOTICE_UNAVAILABLE: &str = "Clipboard is unavailable. Use your terminal's copy controls.";

/// Base64 alphabet encoding, standard RFC 4648 with padding. Implemented
/// in-crate: the crate carries no base64 dependency and the input alphabet
/// contract is testable in ten lines.
pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18) as usize & 0x3f] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 0x3f] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(triple >> 6) as usize & 0x3f] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[triple as usize & 0x3f] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Build one terminal clipboard control sequence, mirroring the TS
/// osc52ClipboardSequence exactly: empty or oversize input is undefined,
/// here `None`; the payload is base64 UTF-8 inside `\x1b]52;c;...\x1b\\`.
pub fn osc52_sequence(value: &str) -> Option<String> {
    if value.is_empty() || value.len() > OSC52_CLIPBOARD_MAX_BYTES {
        return None;
    }
    Some(format!(
        "\x1b]52;c;{}\x1b\\",
        base64_encode(value.as_bytes())
    ))
}

/// The platform command ladder, mirroring the TS COMMANDS table exactly.
/// Returned as (program, args) pairs in attempt order.
pub fn platform_commands(platform: &str) -> &'static [(&'static str, &'static [&'static str])] {
    match platform {
        "macos" | "darwin" => &[("pbcopy", &["-Prefer", "txt"])],
        "windows" | "win32" => &[("clip.exe", &[])],
        // linux and every other unix: the TS linux ladder exactly.
        _ => &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ],
    }
}

/// One spawn attempt, mirroring the TS tryCopy: no shell, stdin carries the
/// text, 2-second timeout, any error or nonzero exit is a miss. The spawn is
/// given en_US.UTF-8 on macOS exactly like TS.
///
/// Honest limit, documented rather than hidden: the pipe write happens on
/// the calling (detached copy) thread. A command that spawns successfully
/// but never reads stdin can keep this thread blocked past the timeout for
/// copies larger than the pipe buffer; the UI is unaffected either way and
/// the thread is reaped when the process exits. Every ladder command reads
/// stdin to EOF by contract, so the window is a crash-immediately process.
fn try_copy(command: &str, args: &[&str], value: &str) -> bool {
    let mut command_builder = Command::new(command);
    command_builder
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if cfg!(target_os = "macos") {
        command_builder
            .env("LANG", "en_US.UTF-8")
            .env("LC_ALL", "en_US.UTF-8");
    }
    let mut child = match command_builder.spawn() {
        Ok(child) => child,
        Err(_) => return false,
    };
    let deadline = Instant::now() + Duration::from_millis(2000);
    if let Some(mut stdin) = child.stdin.take() {
        // Write then drop: dropping closes the pipe, which is what every
        // ladder command waits for before exiting. A write error (child
        // already gone) is a miss, same as TS's stdin error handler.
        if stdin.write_all(value.as_bytes()).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        drop(stdin);
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// The copy decision, injectable command runner for tests. `runner` receives
/// (program, args, value) and reports whether the copy landed. This is the
/// seam the unit tests drive; production passes `try_copy`.
pub fn copy_with_runner(
    value: &str,
    platform: &str,
    runner: &dyn Fn(&str, &[&str], &str) -> bool,
) -> CopyOutcome {
    for (command, args) in platform_commands(platform) {
        if runner(command, args, value) {
            return CopyOutcome::System;
        }
    }
    if value.len() > OSC52_CLIPBOARD_MAX_BYTES {
        return CopyOutcome::TooLarge;
    }
    match osc52_sequence(value) {
        Some(sequence) => CopyOutcome::Osc52(sequence),
        None => CopyOutcome::Unavailable,
    }
}

/// The production copy: platform ladder with real spawns, on whichever
/// thread the caller detached. Never call this on the UI thread.
pub fn copy_detached(value: String) -> CopyOutcome {
    copy_with_runner(&value, std::env::consts::OS, &|command, args, text| {
        try_copy(command, args, text)
    })
}
