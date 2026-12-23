//! The disk of the Banc volume, asked once. The page only repeats an
//! identifier that the agent listed, and the agent checks it again.

use std::path::PathBuf;

use banc_proto::local::{Creation, Disk, Request, Response, VolumeState};
use serde::Serialize;

use crate::agent::ask;
use crate::error::{CommandError, CommandResult};

#[derive(Debug, Serialize)]
pub struct DiskList {
    volume: VolumeState,
    disks: Vec<Disk>,
    preferred: Option<String>,
}

#[tauri::command]
pub async fn volume_disks() -> CommandResult<DiskList> {
    list(ask(&Request::Disks).await?)
}

#[tauri::command]
pub async fn volume_prepare(disk: String) -> CommandResult<()> {
    let request = Request::PrepareVolume {
        disk: Some(disk),
        create: Creation::Preferred,
    };
    prepared(ask(&request).await?).map(|_| ())
}

fn list(response: Response) -> CommandResult<DiskList> {
    match response {
        Response::Disks {
            volume,
            disks,
            preferred,
        } => Ok(DiskList {
            volume,
            disks,
            preferred,
        }),
        other => Err(failure(other)),
    }
}

fn prepared(response: Response) -> CommandResult<PathBuf> {
    match response {
        Response::Volume { path } => Ok(path),
        other => Err(failure(other)),
    }
}

fn failure(response: Response) -> CommandError {
    match response {
        Response::Error { code, message } => CommandError::new(&code, message),
        _ => CommandError::new("internal", "unexpected answer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_keeps_its_code() {
        let refused = || Response::Error {
            code: "volume_unknown_disk".to_owned(),
            message: "x".to_owned(),
        };
        assert_eq!(prepared(refused()).unwrap_err().code, "volume_unknown_disk");
        assert_eq!(list(refused()).unwrap_err().code, "volume_unknown_disk");
        let odd = list(Response::RevisionKept).unwrap_err();
        assert_eq!(odd.code, "internal");
    }
}
