//! `banc report`: one file to send for help. It holds names of machines, of
//! projects and of files, but nothing that opens a door.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context;
use banc_platform::machine;

use crate::args::Options;
use crate::doctor::{self, Facts};
use crate::out::{self, Exit};
use crate::{logs, resolve, service, status};

const LINES: usize = 1000;
/// No word is that long, but every key, token and password of Banc is.
const LONG: usize = 32;
/// Groups of a recovery code, and their length.
const GROUP: usize = 5;
const GROUPS: usize = 4;

pub fn run(
    options: &Options,
    output: Option<PathBuf>,
    log_dir: Option<&Path>,
) -> anyhow::Result<Exit> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
    let output = output.unwrap_or_else(|| {
        let name = file_name(&machine::hostname());
        format!("banc-report-{name}-{}.txt", banc_backup::dates::format(now)).into()
    });
    let text = redact(&write(options, log_dir, now)?);
    // Never over another file.
    let mut file = std::fs::File::create_new(&output)
        .with_context(|| format!("creating {}", output.display()))?;
    std::io::Write::write_all(&mut file, text.as_bytes())
        .with_context(|| format!("writing {}", output.display()))?;
    let path = std::path::absolute(&output).unwrap_or(output);
    if options.json {
        out::json(&serde_json::json!({ "file": path }))?;
    } else {
        out::line(&format!(
            "{}\nIt holds names of machines, projects and files, but no key and no password. Read it before you send it.",
            path.display()
        ))?;
    }
    Ok(Exit::Good)
}

fn file_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn write(options: &Options, log_dir: Option<&Path>, now: i64) -> anyhow::Result<String> {
    let mut parts = vec![format!(
        "Banc {} on {}, {} {}, {}",
        banc_proto::VERSION,
        machine::hostname(),
        machine::os_version(),
        machine::ARCH,
        out::date(now)
    )];
    let mut add = |title: &str, text: String| parts.push(format!("==== {title}\n{text}"));
    let status = service::status(options);
    add(
        "status",
        match &status {
            Some(status) => status::text(status, machine::resolve_state()),
            None => service::silence(options),
        },
    );
    let facts = Facts::gather(options, log_dir)?;
    add("doctor", doctor::text(&doctor::checks(&facts)));
    if let Some(status) = &status {
        add("status, in full", serde_json::to_string_pretty(status)?);
    }
    let check = resolve::last_check().and_then(|file| Ok(std::fs::read_to_string(file)?));
    add(
        "bridge-check",
        check.unwrap_or_else(|_| "not made on this machine by this user".to_owned()),
    );
    let (lines, problems) = logs::last(log_dir, LINES);
    let mut text: Vec<_> = problems
        .iter()
        .map(|problem| format!("cannot read {problem}"))
        .collect();
    text.extend(lines.iter().map(logs::text));
    add("logs", text.join("\n"));
    Ok(parts.join("\n\n") + "\n")
}

const REMOVED: &str = "[removed]";

/// Takes out whatever looks like a secret. In doubt it goes: a report without
/// a name is of more use than a key that travels.
fn redact(text: &str) -> String {
    let lines = text.lines().map(|line| {
        let line = without_links(line);
        let line = without_accounts(&line);
        let line = without_named_secrets(&line);
        without_groups(&without_long_words(&line))
    });
    let mut text = lines.collect::<Vec<_>>().join("\n");
    text.push('\n');
    text
}

fn is_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>')
}

/// What holds an invitation: `banc://` links, and what follows `#` in the
/// address of a page.
fn without_links(line: &str) -> String {
    without_fragments(&without_own_links(line))
}

fn without_fragments(line: &str) -> String {
    let mut done = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        done.push_str(before);
        let (address, next) = after.split_at(after.find(is_end).unwrap_or(after.len()));
        match address.split_once('#') {
            Some((page, _)) => {
                done.push_str(page);
                done.push('#');
                done.push_str(REMOVED);
            }
            None => done.push_str(address),
        }
        rest = next;
    }
    done + rest
}

fn without_own_links(line: &str) -> String {
    let mut done = String::new();
    let mut rest = line;
    while let Some(at) = find_word(rest, "banc://") {
        done.push_str(&rest[..at]);
        done.push_str("banc://");
        done.push_str(REMOVED);
        let after = &rest[at + "banc://".len()..];
        rest = &after[after.find(is_end).unwrap_or(after.len())..];
    }
    done + rest
}

/// `user:password@` in an address.
fn without_accounts(line: &str) -> String {
    let mut done = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        done.push_str(before);
        let end = after.find(|c| is_end(c) || c == '/').unwrap_or(after.len());
        if let Some(host) = after[..end].rfind('@') {
            done.push_str(REMOVED);
            rest = &after[host..];
        } else {
            rest = after;
        }
    }
    done + rest
}

/// Without a difference of case. ASCII only, so the position is the same in
/// both texts.
fn find_word(text: &str, word: &str) -> Option<usize> {
    text.to_ascii_lowercase().find(word)
}

/// `password=...`, `"token": "..."`, `Authorization: Bearer ...`.
fn without_named_secrets(line: &str) -> String {
    const NAMES: [&str; 6] = [
        // Before the header that holds it.
        "bearer",
        "password",
        "passwd",
        "secret",
        "token",
        "authorization",
    ];
    let mut line = line.to_owned();
    for name in NAMES {
        let mut from = 0;
        while let Some(at) = find_word(&line[from..], name) {
            let after = from + at + name.len();
            let rest = &line[after..];
            let gap = rest
                .find(|c: char| !matches!(c, '"' | '\'' | '=' | ':' | ' '))
                .unwrap_or(rest.len());
            let is_value = rest[..gap].contains(['=', ':']) || name == "bearer" && gap > 0;
            let value = after + gap;
            let end = line[value..]
                .find(|c: char| is_end(c) || c == ',')
                .map_or(line.len(), |end| value + end);
            if is_value && end > value && !line[value..].starts_with(REMOVED) {
                line.replace_range(value..end, REMOVED);
                from = value + REMOVED.len();
            } else {
                from = after;
            }
        }
    }
    line
}

/// Keys, tokens and hashes. The start stays, to tell two of them apart.
fn without_long_words(line: &str) -> String {
    let mut done = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, done: &mut String| {
        // An invitation key is two words of base32 around a dash.
        if word.split('-').any(|part| part.len() >= LONG) || is_code(word) {
            let start: String = word.chars().take(6).collect();
            done.push_str(&start);
            done.push_str("...");
        } else {
            done.push_str(word);
        }
        word.clear();
    };
    for c in line.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '=') {
            word.push(c);
        } else {
            flush(&mut word, &mut done);
            done.push(c);
        }
    }
    flush(&mut word, &mut done);
    done
}

/// A recovery code written with dashes.
fn is_code(word: &str) -> bool {
    let groups: Vec<_> = word.split('-').collect();
    groups.len() >= GROUPS && groups.iter().all(|group| is_group(group))
}

fn is_group(word: &str) -> bool {
    word.len() == GROUP
        && word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// A recovery code written with spaces.
fn without_groups(line: &str) -> String {
    let words: Vec<&str> = line.split(' ').collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let run = words[at..].iter().take_while(|word| is_group(word)).count();
        if run >= GROUPS {
            kept.push(REMOVED);
        } else {
            kept.extend(&words[at..at + run.max(1)]);
        }
        at += run.max(1);
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use banc_proto::invite::{Invite, InviteToken};
    use banc_proto::keys::{Fingerprint, SecretKey};

    use super::*;

    #[test]
    fn nothing_that_opens_a_door_stays() {
        let key = SecretKey::from_bytes(&[7; 32]);
        let invite = Invite {
            server: "https://banc.example.com".to_owned(),
            token: InviteToken::from_bytes([9; 32]),
            fingerprint: Fingerprint::of(&key.public()),
        };
        let hex: String = key
            .to_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let password = "q7Rk2-long_enough+pass=word9xZq4T0mm";
        let code = "K7QXM-2VTRA-9HJWE-C4DNP-81GZS-6YBKF";
        let secrets = [
            invite.link(),
            format!("joined with {}!", invite.link().to_uppercase()),
            invite.page_link("https://example.github.io/Banc/"),
            format!(
                "<{}>",
                invite
                    .page_link("https://example.github.io/Banc/")
                    .to_uppercase()
            ),
            // As a mail service rewrites it.
            invite
                .page_link("https://mail.example.com/?to=https://example.github.io/Banc/")
                .replace(['#', '=', '&'], "%26"),
            invite.key(),
            hex.clone(),
            format!("key ({hex})"),
            format!("postgres://banc:{password}@127.0.0.2:5432/banc"),
            "postgres://banc:short@host/banc".to_owned(),
            "password=hunter2, next".to_owned(),
            "{\"password\": \"hunter2\", \"a\": 1}".to_owned(),
            "Setup-Token: hunter2".to_owned(),
            "Authorization: Bearer hunter2".to_owned(),
            code.to_owned(),
            code.replace('-', " "),
        ];
        for secret in secrets {
            let text = redact(&format!("2026-12-24T10:00:00Z  INFO x: {secret}\n"));
            for part in [
                &invite.token.to_string()[..12],
                &invite.token.to_string().to_uppercase()[..12],
                &hex[..12],
                &password[..10],
                "short",
                "hunter2",
                "2VTRA",
            ] {
                assert!(!text.contains(part), "{part} in {text}");
            }
            assert!(text.starts_with("2026-12-24T10:00:00Z  INFO x: "), "{text}");
        }
    }

    #[test]
    fn what_helps_stays() {
        for line in [
            "service 2026-12-24T10:00:00.000000Z  INFO banc_agent::project::sync: 3 files of \"Film été\"",
            "ok    Team        connected to https://banc.example.com, 23 ms",
            "  \"connection\": \"connected\", \"code\": \"volume_missing\"",
            "/Volumes/Banc/Film/Rushes/D03/CamA/Carte01/A001_C002_0101AB.mov",
            "tokens and passwords are never written here",
            "SMALL WORDS OF FIVES",
            "Windows 11 (10.0.26100)",
            "item #3 of https://banc.example.com/a and #4",
        ] {
            assert_eq!(redact(line), format!("{line}\n"));
        }
        let hash = banc_proto::hash::Hash::of(b"a").to_string();
        assert_eq!(
            redact(&format!("file {hash} is here")),
            format!("file {}... is here\n", &hash[..6])
        );
    }

    #[test]
    fn the_name_of_the_file() {
        assert_eq!(file_name("mac-de-léa.local"), "mac-de-l-a-local");
    }
}
