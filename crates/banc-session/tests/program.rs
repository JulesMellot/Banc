#![cfg(test)]
//! The program as a computer starts it.

use std::process::{Command, Stdio};

const PROGRAM: &str = env!("CARGO_BIN_EXE_banc-session");

/// Its answers are read through a pipe, by the window and by `banc`.
#[test]
fn answers_through_a_pipe() {
    let output = Command::new(PROGRAM)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with("banc-session "), "{text:?}");

    let output = Command::new(PROGRAM)
        .arg("--unknown")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!output.stderr.is_empty());
}

/// Windows opens a console at login for a program of the console subsystem.
/// Only its programs have this header: there is nothing to see elsewhere.
#[test]
fn opens_no_console_on_windows() {
    const DESKTOP: u16 = 2;
    let program = std::fs::read(PROGRAM).unwrap();
    if !program.starts_with(b"MZ") {
        return;
    }
    let word = |at: usize| u16::from_le_bytes([program[at], program[at + 1]]);
    let header = usize::from(word(0x3c)) | usize::from(word(0x3e)) << 16;
    assert_eq!(&program[header..header + 4], b"PE\0\0");
    // After the signature and the file header, at a fixed place of the
    // optional header.
    assert_eq!(word(header + 24 + 68), DESKTOP);
}
