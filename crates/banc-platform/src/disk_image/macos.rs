use std::path::Path;
use std::process::{Command, Stdio};

const HDIUTIL: &str = "/usr/bin/hdiutil";

fn run(command: &mut Command) -> std::io::Result<()> {
    let done = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if done.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("hdiutil: {done}")))
    }
}

pub(super) fn attach(image: &Path, at: &Path) -> std::io::Result<()> {
    let mut command = Command::new(HDIUTIL);
    command
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen"])
        .arg("-mountpoint")
        .arg(at)
        .arg(image);
    run(&mut command)
}

pub(super) fn detach(at: &Path) -> std::io::Result<()> {
    let detach = |force: &[&str]| {
        let mut command = Command::new(HDIUTIL);
        run(command.arg("detach").arg(at).args(force))
    };
    detach(&[]).or_else(|_| detach(&["-force"]))
}

#[cfg(test)]
mod tests {
    use super::super::Mounted;
    use super::*;

    #[test]
    fn an_image_is_shown_then_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let (source, at) = (tmp.path().join("source"), tmp.path().join("at"));
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(&at).unwrap();
        std::fs::write(source.join("a.pkg"), b"x").unwrap();
        let image = tmp.path().join("a.dmg");
        let mut create = Command::new(HDIUTIL);
        create
            .args(["create", "-srcfolder"])
            .arg(&source)
            .arg(&image);
        run(&mut create).unwrap();

        let mounted = Mounted::open(&image, &at).unwrap();
        assert!(mounted.path().join("a.pkg").exists());
        drop(mounted);
        assert!(!at.join("a.pkg").exists());
        assert!(Mounted::open(&source, &at).is_err());
    }
}
