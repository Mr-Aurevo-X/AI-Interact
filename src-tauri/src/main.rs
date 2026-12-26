#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod code;
mod commands;
mod control;
mod coord;
mod coord_pick;
mod ctxwatch;
mod diag;
mod handover;
mod inspect;
mod mascot;
mod memcopy;
mod my_rules;
mod live;
mod nav;
mod projects;
mod resume;
mod notif;
mod tools;
mod tray;
mod undo;
mod web;

use std::sync::Arc;
use tauri::Manager;
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::ShortcutState;

#[cfg(not(test))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
    let launch = cli::parse_launch(&args).expect("checked by cli::run");
    let mut builder = tauri::Builder::default();
    // One app per data folder: a second launch hands its arguments to the running app and exits.
    // An instance on its own data folder (`AIINTERACT_DATA`, tests and development) stays separate.
    if std::env::var_os("AIINTERACT_DATA").is_none_or(|v| v.is_empty()) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            on_second_launch(app, &argv);
        }));
    }
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(nav::guard())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        tray::on_shortcut(app, shortcut);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![tray::COMPACT_ARG])))
        .setup(move |app| {
            mascot::set_ui_dir(app.path().resource_dir().ok().as_deref());
            let paths = live::Paths::from_env().with_resource_dir(app.path().resource_dir().ok().as_deref());
            let (core, needs_backfill) = live::Core::open(paths)?;
            let live = live::Live::new(core, Arc::new(commands::TauriEmit(app.handle().clone())));
            app.manage(live.clone());
            app.manage(coord::Coord::new(live.clone()));
            app.manage(projects::Projects::new(live.clone()));
            app.manage(web::WebState::default());
            app.manage(launch.clone());
            live::start_all(&live, needs_backfill);
            undo::start(&live);
            tray::setup(app.handle(), &launch)?;
            if launch.browser {
                if let Err(e) = web::serve_and_open(app.handle(), launch.port, !launch.no_open) {
                    // No browser page to show: fall back to the window rather than an invisible app.
                    live::log(&e);
                    tray::show_mode(app.handle(), tray::Mode::Full);
                }
            }
            Ok(())
        })
        .on_page_load(|page, load| {
            if load.event() == tauri::webview::PageLoadEvent::Started {
                notif::allow(page, load.url());
            }
        })
        .on_window_event(tray::on_window_event)
        .invoke_handler(tauri::generate_handler![
            commands::get_graph,
            commands::get_health,
            commands::get_memory,
            commands::run_backfill,
            commands::hooks_status,
            commands::hooks_info,
            commands::hooks_install,
            commands::hooks_uninstall,
            commands::open_in_editor,
            commands::get_settings,
            commands::get_faces,
            handover::get_handover,
            commands::open_session,
            commands::open_session_folder,
            commands::set_notify_on_wait,
            commands::set_notify_on_context,
            commands::set_danger_alert,
            commands::seen_danger,
            commands::set_hidden_projects,
            commands::set_code_roots,
            commands::set_mascot,
            commands::set_face,
            commands::set_face_tile,
            commands::clear_face_tiles,
            commands::set_default_face,
            commands::set_corner_mode,
            commands::set_visual_style,
            commands::get_tools,
            commands::set_tools,
            commands::import_tools,
            commands::run_tool,
            commands::stop_tool,
            commands::delete_report,
            commands::clear_reports,
            commands::get_report,
            commands::open_finding,
            commands::set_context_limit,
            commands::get_mascot,
            commands::list_mascots,
            commands::switch_mode,
            commands::brain_online,
            commands::app_version,
            commands::search,
            commands::get_tree,
            commands::get_code_scan,
            commands::get_coordination,
            commands::set_coordination,
            commands::mark_coordination_alerts,
            coord::folders::read_coordination_doc,
            coord::folders::show_coordination_doc,
            coord::papers::write_coordination_resume,
            coord::papers::list_coordination_papers,
            coord::papers::tidy_coordination_papers,
            coord_pick::choose_project_folder,
            commands::get_projects,
            commands::set_projects,
            commands::run_projects,
            commands::stop_projects,
            inspect::memory_history,
            inspect::claude_md_check,
            inspect::recall,
            inspect::memory_weight,
            memcopy::copy_memory,
            memcopy::list_usb,
            memcopy::open_memory_copy,
            undo::get_undo,
            undo::set_undo,
            undo::clear_undo,
            undo::undo_files,
            undo::undo_put_back,
            undo::undo_revert,
            resume::get_resume,
            resume::resume_done,
            resume::clear_resume,
            resume::set_resume_memory,
            resume::open_resume_folder,
            resume::open_resume_session,
            my_rules::get_rules,
            my_rules::set_rules,
        ])
        .build(tauri::generate_context!())
        .expect("error while running AI-Interact")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(p) = app.try_state::<projects::Projects>() {
                    p.quit();
                }
            }
        });
}

/// A second launch: `--browser` makes this app serve (if not yet) and open the browser page;
/// anything else shows the current window.
fn on_second_launch(app: &tauri::AppHandle, argv: &[String]) {
    let args = argv.get(1..).unwrap_or_default();
    match cli::parse_launch(args) {
        Ok(l) if l.browser => {
            if let Err(e) = web::serve_and_open(app, l.port, !l.no_open) {
                live::log(&e);
                tray::show_mode(app, tray::current_mode(app));
            }
        }
        _ => tray::show_mode(app, tray::current_mode(app)),
    }
}
