use std::path::PathBuf;

use super::{required, Env, PathError, ResolveDirs, ResolveScripting, Scope};

pub(super) fn log_dir(scope: Scope, env: Env<'_>) -> Result<PathBuf, PathError> {
    let name = match scope {
        Scope::System => "PROGRAMDATA",
        Scope::User => "LOCALAPPDATA",
    };
    Ok(required(env, name)?.join("Banc").join("logs"))
}

pub(super) const AGENT_SOCKET: &str = r"\\.\pipe\banc-agent";

pub(super) fn state_dir(scope: Scope, env: Env<'_>) -> Result<PathBuf, PathError> {
    let name = match scope {
        Scope::System => "PROGRAMDATA",
        Scope::User => "LOCALAPPDATA",
    };
    Ok(required(env, name)?.join("Banc"))
}

pub(super) fn resolve_dirs(env: Env<'_>) -> Result<ResolveDirs, PathError> {
    let resolve = required(env, "PROGRAMDATA")?
        .join("Blackmagic Design")
        .join("DaVinci Resolve");
    Ok(ResolveDirs {
        ofx: required(env, "CommonProgramFiles")?
            .join("OFX")
            .join("Plugins"),
        lut: resolve.join("Support").join("LUT"),
        fusion_templates: resolve.join("Fusion").join("Templates"),
        scripts: resolve.join("Fusion").join("Scripts"),
    })
}

pub(super) fn resolve_scripting(env: Env<'_>) -> Result<ResolveScripting, PathError> {
    Ok(ResolveScripting {
        api: required(env, "PROGRAMDATA")?
            .join("Blackmagic Design")
            .join("DaVinci Resolve")
            .join("Support")
            .join("Developer")
            .join("Scripting"),
        library: required(env, "ProgramFiles")?
            .join("Blackmagic Design")
            .join("DaVinci Resolve")
            .join("fusionscript.dll"),
    })
}

pub(super) fn resolve_preferences(env: Env<'_>) -> Result<Option<PathBuf>, PathError> {
    let folder = required(env, "APPDATA")?
        .join("Blackmagic Design")
        .join("DaVinci Resolve")
        .join("Preferences");
    Ok(Some(folder))
}

#[cfg(test)]
mod tests {
    use super::super::fake_env;
    use super::*;

    #[test]
    fn service_logs() {
        let env = fake_env(&[("PROGRAMDATA", r"C:\ProgramData")]);
        let dir = log_dir(Scope::System, &env).unwrap();
        assert_eq!(dir, PathBuf::from(r"C:\ProgramData\Banc\logs"));
    }

    #[test]
    fn session_logs() {
        let env = fake_env(&[("LOCALAPPDATA", r"C:\Users\lea\AppData\Local")]);
        let dir = log_dir(Scope::User, &env).unwrap();
        assert_eq!(dir, PathBuf::from(r"C:\Users\lea\AppData\Local\Banc\logs"));
    }

    #[test]
    fn state_folders() {
        let env = fake_env(&[("PROGRAMDATA", r"C:\ProgramData")]);
        assert_eq!(
            state_dir(Scope::System, &env).unwrap(),
            PathBuf::from(r"C:\ProgramData\Banc")
        );
        assert_eq!(super::AGENT_SOCKET, r"\\.\pipe\banc-agent");
    }

    #[test]
    fn resolve_scripting_files() {
        let env = fake_env(&[
            ("PROGRAMDATA", r"C:\ProgramData"),
            ("ProgramFiles", r"C:\Program Files"),
        ]);
        let scripting = resolve_scripting(&env).unwrap();
        assert_eq!(
            scripting.api,
            PathBuf::from(
                r"C:\ProgramData\Blackmagic Design\DaVinci Resolve\Support\Developer\Scripting"
            )
        );
        assert_eq!(
            scripting.library,
            PathBuf::from(r"C:\Program Files\Blackmagic Design\DaVinci Resolve\fusionscript.dll")
        );
    }

    #[test]
    fn resolve_preferences_folder() {
        let env = fake_env(&[("APPDATA", r"C:\Users\lea\AppData\Roaming")]);
        assert_eq!(
            resolve_preferences(&env).unwrap(),
            Some(PathBuf::from(
                r"C:\Users\lea\AppData\Roaming\Blackmagic Design\DaVinci Resolve\Preferences"
            ))
        );
    }

    #[test]
    fn resolve_folders() {
        let env = fake_env(&[
            ("PROGRAMDATA", r"C:\ProgramData"),
            ("CommonProgramFiles", r"C:\Program Files\Common Files"),
        ]);
        let dirs = resolve_dirs(&env).unwrap();
        assert_eq!(
            dirs.ofx,
            PathBuf::from(r"C:\Program Files\Common Files\OFX\Plugins")
        );
        assert_eq!(
            dirs.lut,
            PathBuf::from(r"C:\ProgramData\Blackmagic Design\DaVinci Resolve\Support\LUT")
        );
    }

    #[test]
    fn logs_without_variable() {
        let err = log_dir(Scope::User, &fake_env(&[])).unwrap_err();
        assert_eq!(err, PathError::MissingEnv("LOCALAPPDATA"));
    }
}
