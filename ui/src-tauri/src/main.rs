//! Banc window. Started when the user opens Banc or clicks a `banc://`
//! link, and ended when the window closes.
//!
//! It holds no state of its own besides the admin key: everything about the
//! workstation is asked to the agent.

// Without a console window on Windows (ignored elsewhere).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod admin;
mod agent;
mod clips;
mod consolidation;
mod drop;
mod erase;
mod error;
mod existing;
mod history;
mod ingest;
mod invitation;
mod library;
mod links;
mod open;
mod preferences;
mod project;
mod render_queue;
mod renders;
mod report;
mod rushes;
mod server;
mod versions;
mod volume;

use banc_platform::logging::{capture, LogConfig};
use banc_platform::paths::{self, Scope};
use banc_proto::diagnostics::Component;
use tauri::Manager;

fn main() {
    // Before an update can move this program.
    let _ = banc_platform::process::program();
    let (tx, rx) = capture::channel();
    let _guard = paths::log_dir(Scope::User).ok().and_then(|dir| {
        capture::init(&LogConfig::new(dir, "banc-app"), Component::Window, tx).ok()
    });
    let result = tauri::Builder::default()
        // A second launch (a link clicked while the window is open) hands
        // its link over and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(clips::SCHEME, clips::serve)
        .manage(admin::PendingKey::default())
        .manage(admin::PendingManifest::default())
        .manage(erase::PendingErasure::default())
        .manage(links::Links::default())
        .manage(invitation::Invitations::default())
        .setup(move |app| {
            tauri::async_runtime::spawn(capture::forward(rx, agent::endpoint()));
            tracing::info!(name: "window_opened", "window opened");
            links::watch(app);
            agent::start_session();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            language,
            save_language,
            error::interface_error,
            agent::agent_status,
            agent::enroll,
            agent::confirm_manual,
            agent::check_update,
            agent::install_update,
            agent::install_resolve,
            agent::open_resolve_installer,
            agent::agent_installed,
            agent::reopen,
            agent::app_version,
            agent::install_agent,
            agent::hostname,
            agent::read_link,
            admin::admin_key_status,
            admin::admin_key_generate,
            admin::admin_key_confirm,
            admin::admin_key_restore,
            admin::admin_key_register,
            admin::manifest_prepare,
            admin::manifest_publish,
            admin::manifest_cancel,
            erase::erase_list,
            erase::erase_prepare,
            erase::erase_confirm,
            erase::erase_cancel,
            links::pending_erase,
            links::pending_publish,
            drop::drop_choose,
            drop::drop_plan,
            drop::drop_copy,
            drop::drop_look,
            drop::drop_forget,
            ingest::ingest_choose,
            ingest::ingest_auto,
            ingest::ingest_send,
            ingest::ingest_move,
            ingest::ingest_copy,
            ingest::ingest_check,
            clips::project_clips,
            clips::clip_show,
            clips::clip_note,
            report::report_print,
            report::report_save,
            ingest::ingest_cards,
            consolidation::consolidation,
            consolidation::consolidation_answer,
            consolidation::consolidation_replace,
            consolidation::consolidation_resume,
            existing::existing_choose,
            existing::existing_project,
            library::library_step,
            library::library_values,
            invitation::pending_link,
            invitation::copied_invitation,
            invitation::keep_invitation,
            invitation::forget_invitation,
            preferences::resolve_settings,
            preferences::resolve_settings_confirm,
            open::project_open,
            history::project_files,
            history::project_history,
            history::project_retire,
            history::project_restore,
            renders::project_renders,
            render_queue::render_choice,
            render_queue::render_ask,
            render_queue::render_jobs,
            render_queue::render_machines,
            render_queue::render_cancel,
            render_queue::render_consent,
            project::project_list,
            project::project_refile,
            project::project_presence,
            project::project_templates,
            project::project_create,
            project::project_sync,
            project::project_hand_over,
            project::project_originals,
            project::timeline_review,
            project::timeline_review_add,
            project::timeline_review_remove,
            project::project_fetch,
            project::project_states,
            rushes::project_rushes,
            project::project_media,
            project::project_keep,
            project::project_free_look,
            project::project_free,
            project::volume_space,
            volume::volume_disks,
            volume::volume_prepare,
            versions::project_versions,
            versions::project_version_publish,
            versions::project_version_restore,
        ])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        tracing::error!(name: "stopped_on_error", "window stopped: {error}");
    }
}

#[tauri::command]
fn language() -> &'static str {
    banc_platform::language::current().code
}

#[tauri::command]
async fn save_language(language: String) -> Result<(), ()> {
    let selected = banc_proto::language::Language::known(&language).ok_or(())?;
    banc_platform::language::save(selected)
        .await
        .map_err(|_| ())
}
