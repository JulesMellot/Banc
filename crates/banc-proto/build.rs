//! Compile only the short catalogues that native notifications need.
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = Path::new("../../ui/src/lib/i18n");
    writeln!(
        std::io::stdout(),
        "cargo:rerun-if-changed={}",
        dir.display()
    )?;
    let languages: BTreeMap<String, serde_json::Value> =
        serde_json::from_slice(&std::fs::read(dir.join("languages.json"))?)?;
    let out = std::env::var("OUT_DIR")?;
    let mut file = std::fs::File::create(Path::new(&out).join("languages.rs"))?;
    writeln!(file, "pub static LANGUAGES: &[Language] = &[")?;
    for (code, rules) in languages {
        let messages: BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(dir.join(format!("{code}.json")))?)?;
        let zero = rules["singularZero"]
            .as_bool()
            .ok_or("missing plural rule")?;
        writeln!(
            file,
            "Language {{code:{code:?}, singular_zero:{zero}, texts:&["
        )?;
        for (key, text) in messages {
            if [
                "tray.",
                "notice.",
                "queue.failed",
                "connection.",
                "error.agent_unreachable",
            ]
            .iter()
            .any(|prefix| key.starts_with(prefix))
            {
                writeln!(file, "({key:?},{text:?}),")?;
            }
        }
        writeln!(file, "]}},")?;
    }
    writeln!(file, "];")?;
    Ok(())
}
