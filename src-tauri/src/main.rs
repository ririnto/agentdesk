#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use agentdesk_core::{Desk, Error, Request, Snapshot};
use std::sync::{Arc, Mutex};
use tauri::{Manager, State};

type Host = Arc<Mutex<Desk>>;

#[tauri::command]
async fn workspace(request: Request, host: State<'_, Host>) -> Result<Snapshot, Error> {
    let host = Arc::clone(host.inner());
    tauri::async_runtime::spawn_blocking(move || {
        host.lock()
            .map_err(|_| Error::StorageUnavailable)?
            .dispatch(request)
    })
    .await
    .map_err(|_| Error::StorageUnavailable)?
}

fn main() {
    if agentdesk_core::mcp::relay_if_requested().unwrap_or(true) {
        return;
    }
    let context = tauri::generate_context!();
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = {
        let windows = &context.config().app.windows;
        builder.activate_ignoring_other_apps(windows.iter().any(|window| window.focus))
    };
    builder
        .setup(|app| {
            let path = app.path().app_data_dir()?;
            let locale = sys_locale::get_locale().unwrap_or_default();
            let desk = Desk::load(&path, &locale).map_err(|error| {
                std::io::Error::other(format!("load AgentDesk workspace: {error:?}"))
            })?;
            app.manage(Arc::new(Mutex::new(desk)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![workspace])
        .run(context)
        .expect("run AgentDesk desktop");
}
