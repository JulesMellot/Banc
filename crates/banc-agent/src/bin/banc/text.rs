//! What the codes of the other programs mean, for a person at a terminal.
//! The window says the same in French, in `fr.json`.

/// Why Resolve was not used, with `detail` where the text needs it. Both
/// `open` and `versions` give these reasons.
pub fn blocked(reason: &str, detail: &[String]) -> String {
    let with = detail.join(", ");
    match reason {
        "error" => return error(detail.first().map_or("unknown", String::as_str), ""),
        "resolve_missing" => "DaVinci Resolve is not installed on this machine.",
        "resolve_version" => return format!("This machine does not have the version of Resolve of the team, {with}. Install it from the Banc window."),
        "switchover_closing" => "The team is changing its version of Resolve, and the library is closing. Quit Resolve if you are still in it.",
        "switchover_saving" => "The team is changing its version of Resolve. Banc backs up the library first, and nobody can use it meanwhile.",
        "switchover_turn" => return format!("\"{with}\" is upgrading the library of the team. Only one machine can do it at a time. Try again when it is done."),
        "packages" => return format!("Software of the team is missing here: {with}. Quit Resolve so that Banc installs it. `banc status` says if one waits for you."),
        "files_missing" => return format!("Files of the project have not arrived yet: {with}. Try again in a moment."),
        "project_offloaded" => return "This machine keeps nothing of this project. `banc keep <project> proxies` or `everything` brings it back, then open it.".to_owned(),
        "files_freed" => return format!("Proxies or media of this project were deleted here to free some space: {with}. Add --fetch-freed to fetch them again, or --leave-freed to open without them."),
        "no_library" => "The team has no shared library, or this machine does not know it yet. Tell the admin.",
        "library_not_declared" => "Resolve does not know the library of the team yet. Follow the steps in the Banc window, then try again.",
        "library_unrecognized" => "Resolve knows a library named \"banc\" without saying where it is. Open the one of the team in the project manager, then try again.",
        "library_not_selected" => "Resolve is not on the library of the team. Open \"banc\" in the project manager, then try again.",
        "project_open" => "Another project is open in Resolve. Close it, or add --close-project to `banc open`: Banc saves it, then closes it.",
        "project_not_saved" => "Resolve did not save the open project, so Banc left it alone. Save it in Resolve, then try again.",
        "resolve_not_started" => "Resolve did not start. It needs the session of a person, with a screen: over SSH, start it there first.",
        "resolve_closed" => "Resolve closed before the end. Try again.",
        "resolve_busy" => "Resolve does not answer. A dialog may be waiting there: close it, then try again.",
        "scripting_disabled" => "Resolve does not answer Banc. If only the project manager is on the screen, open a project, then try again. Otherwise, in Preferences > System > General, \"External scripting using\" must be \"Local\": change it, then restart Resolve.",
        "settings_pending" => "Banc still has to complete the settings of Resolve. Quit Resolve, wait a few seconds, then try again.",
        "python_missing" => "Python 3 is missing: Banc needs it to talk to Resolve.",
        "bridge_failed" => "Banc could not talk to Resolve. Restart Resolve, then try again. `banc logs` says more.",
        "being_created" => return format!("{with} is creating this project in Resolve. Try again in a few minutes."),
        "not_loaded" => return format!("Resolve did not open \"{with}\". It may be open on another machine: `banc who`."),
        "in_use" => return format!("Resolve did not open this project, which {with} already uses. If Resolve shows a message, choose Cancel. Collaboration may be off: that person can turn on File > Multiple User Collaboration, then try again."),
        "not_found" => return format!("\"{with}\" is not in the library of the team. If it was renamed, open it in Resolve, then try again. If it was deleted, the admin can allow a new one."),
        "not_shared" => "The project is created in Resolve, but the server could not record it. Try again: Banc takes the same project.",
        "already_opening" => "Banc is already opening a project in Resolve.",
        "version_not_received" => "Banc could not get this version. The machine or the NAS that has it may be off. Try again later.",
        "version_damaged" => "The file received is not the one of this version. Banc did not give it to Resolve. Try again.",
        "not_imported" => "Resolve refused this version of the project. It may come from a newer version of Resolve.",
        "not_synchronized" => "This project is not on this machine yet. Open it once with `banc open`.",
        "never_opened" => "This machine does not know yet which project of Resolve this one is. Open it once with `banc open`.",
        "resolve_needed" => "Resolve must be open on the library of the team. Open it, then try again.",
        "versions_busy" => "Banc is already working on the versions of this project. Try again in a moment.",
        "bad_comment" => "This comment is too long: 500 characters at most.",
        "restored_open" => "The project open in Resolve is an old version brought back, not the project of the team. Close it, then try again.",
        "version_not_found" => return format!("Banc found no project \"{with}\" in the library, or several. Open the right one in Resolve, then try again."),
        "not_exported" => "Resolve did not export the project. Check the free space on the disk, then try again.",
        "version_unknown" => "This version is not on the server any more.",
        "too_many_copies" => "This version was brought back several times already. Delete in Resolve the copies that are of no use.",
        "rushes_busy" => "Banc is already working on the rushes of this project. Try again in a moment.",
        "bins_held" => return format!("Someone else holds these bins: {with}. Banc tries again while the project is open."),
        "settling" => "Some files just came, and may still change. Banc brings them in a few minutes later.",
        "colleague_imports" => return format!("{with} is adding files to this project in Resolve. Try again in a few minutes."),
        "originals_refused" => "Resolve did not let Banc give the clips their originals. Someone else may hold these bins. Banc tries again while the project is open.",
        "on_proxies" => return format!("Clips of this timeline are still on their proxies: {with}. Wait until Banc gave them their originals: `banc proxies <project>`."),
        "interrupted" => "The import was cut. Try again.",
        "other_project" => "This project is not the one open in Resolve. Open it, then try again.",
        "resolve_dialog" => "Resolve seems to wait for an answer to a message. Look at Resolve and answer it, then try again.",
        "resolve_rendering" => "Resolve is rendering, and Banc leaves it alone. Try again when it is done.",
        "maybe_imported" => "Resolve did not answer in time. Look in the library whether the project is there before trying again.",
        "no_export" => "No export of this timeline has comments. `banc review` lists the others: choose one with --export.",
        "other_timeline" => "Another timeline is open in Resolve now. Nothing was changed. Try again.",
        "no_timeline" => "No timeline is open in Resolve. Open the one you want, then try again.",
        "other_rate" => "The export and this timeline do not have the same number of frames per second: Banc cannot place the comments.",
        "unknown_rate" => "Resolve does not say how many frames per second this timeline has. Nothing was added.",
        "start_needed" => "The file of the export does not say where it begins in the timeline. Add --start timeline if it begins with it, or --start with the time code of its first picture.",
        "bad_start" => "This is not a time code of this timeline. Write it like 01:00:00:00.",
        "timeline_held" => "Resolve took no marker. Someone else may hold this timeline: ask them, or try again later.",
        "timeline_undone" => "Something else moved in the timeline while Banc added the drawings. Banc took everything away again: the timeline is as before.",
        "timeline_changed" => "The timeline is not as before, and Banc could not put it back. Undo in Resolve, or bring back a version, before you go on.",
        "existing_no_file" => return format!("The file \"{with}\" cannot be read. Check its path."),
        "existing_damaged" => return format!("The file \"{with}\" is damaged. Export the project from Resolve again."),
        "existing_newer" => return format!("This project comes from Resolve {with}, newer than the one here. Nothing was created."),
        "existing_name_taken" => return format!("The team already has a project named \"{with}\". Choose another name."),
        "existing_taken" => return format!("Another project of Resolve is already linked to \"{with}\". Banc left both alone."),
        "existing_other_file" => return format!("This project is already being brought in from \"{with}\". Go on with it: `banc import <project>`, without a file."),
        "existing_other_name" => return format!("Resolve named the project \"{with}\" by itself, so Banc cannot be sure of it. Delete it in Resolve, then try again."),
        "existing_not_imported" => return format!("Resolve did not accept \"{with}\". Export the project again, then try again."),
        "existing_unknown" => "This project was not begun without Banc, or not on this machine. Give the .drp file to bring one in.",
        "existing_running" => "Banc is already bringing in the files of this project. Try again when it is done.",
        "existing_closed" => "The project is not open in Resolve any more. Open it, then go on with `banc import <project>`.",
        _ => return if with.is_empty() { reason.to_owned() } else { format!("{reason}: {with}") },
    }
    .to_owned()
}

/// An error of the programs or of the server, with what to do about the ones
/// that a person can meet. The others keep the `message` they came with.
pub fn error(code: &str, message: &str) -> String {
    let text = match code {
        "agent_unreachable" => "Banc's service does not answer. See `banc doctor`.",
        "server_unreachable" => "The server does not answer. See `banc doctor`.",
        "not_enrolled" => "This machine is not in a team yet. See `banc enroll`.",
        "already_enrolled" => "This machine is already in a team.",
        "invalid_invite" => "This link or this key is not a valid invitation. Put quotes around a link: the terminal reads its & otherwise.",
        "invite_used" => "This invitation was already used. Ask for a new one.",
        "invite_expired" => "This invitation has expired. Ask for a new one.",
        "invite_revoked" => "This invitation was cancelled. Ask for a new one.",
        "invite_obsolete" => "The admin key changed since this invitation. Ask for a new one.",
        "admin_key_mismatch" => "This server is not the one of the invitation. Banc did not join it. Tell the admin.",
        "project_unknown" => "The team has no project of this name. See `banc projects`.",
        "project_name_taken" => "A project already has this name.",
        "project_syncing" => "Banc is already updating this project, or freeing space in it. Try again in a moment.",
        "project_in_resolve" => "This project is open in Resolve on this machine. Close it, wait for a minute, then try again.",
        "resolve_unknown" => "Resolve is open, and Banc does not know on which project. Quit Resolve, then try again.",
        "project_no_space" | "ingest_no_space" | "existing_no_space" => "There is not enough space on the disk of the projects. Nothing was copied.",
        "project_archived" => "This project is archived: nothing can change in it any more. An admin can open it again.",
        "project_offloaded" => "This machine keeps nothing of this project. `banc keep <project> proxies` or `everything` brings it back.",
        "drop_changed" => "The files changed since the plan was shown. Nothing was copied. Try again.",
        "drop_nothing" => "No copy was cut in this project: there is nothing to go on with.",
        "drop_too_many" => "There are too many files for one time. Add fewer folders at once.",
        "ingest_empty" => "There is no file to copy there.",
        "ingest_running" => "Files are already being copied into this project.",
        "ingest_place" => "This day or this camera cannot be: a day from 1 to 999, a camera of 1 to 8 letters or digits.",
        "ingest_published" => "The team already has files of this card: it stays where it is.",
        "ingest_unknown" => "No card was copied on this machine into this folder. `banc cards <project>` names them.",
        "ingest_source" if message.is_empty() => "The source cannot be read.",
        "volume_missing" => "The disk of the projects is not there. Plug it in, then try again.",
        _ if message.is_empty() => return format!("error `{code}`"),
        _ => return format!("{message} ({code})"),
    };
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new reason of the window needs a text here too.
    #[test]
    fn every_reason_of_the_window_has_a_text() {
        let json = include_str!("../../../../../ui/src/lib/i18n/fr.json");
        let all: std::collections::BTreeMap<String, String> = serde_json::from_str(json).unwrap();
        let reasons: Vec<_> = all
            .keys()
            .filter_map(|key| {
                key.strip_prefix("open.blocked.")
                    .or_else(|| key.strip_prefix("versions.blocked."))
                    .or_else(|| key.strip_prefix("timeline.blocked."))
            })
            .collect();
        assert!(reasons.len() > 40, "{reasons:?}");
        for reason in reasons {
            let text = blocked(reason, &["DETAIL".to_owned()]);
            assert!(!text.starts_with(reason), "{reason} has no text");
            assert!(text.is_ascii(), "{reason}");
        }
    }

    #[test]
    fn the_detail_is_never_lost() {
        let detail = ["A001.mov".to_owned(), "B.wav".to_owned()];
        assert!(blocked("files_missing", &detail).contains("A001.mov, B.wav"));
        assert_eq!(blocked("invented", &detail), "invented: A001.mov, B.wav");
        assert_eq!(blocked("invented", &[]), "invented");
        let code = ["project_unknown".to_owned()];
        assert_eq!(blocked("error", &code), error("project_unknown", "x"));
    }

    #[test]
    fn an_unknown_error_keeps_its_message() {
        assert_eq!(error("odd", "disk on fire"), "disk on fire (odd)");
        assert_eq!(error("odd", ""), "error `odd`");
    }
}
