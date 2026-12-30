#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The window has one local session or one SSH connection. The RPC dispatch
//! itself runs off the UI thread. All science and pagination live in crates/.
mod recents;
mod remote;
#[cfg(target_os = "linux")]
mod renderer;

use anyhow::{Context as _, Result, ensure};
use remote::Remote;
use serde_json::{Value, json};
use sophy_service::{
    channels::Channels,
    session::{PROTOCOL, REQUEST_BYTES},
};
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use tauri::Manager;

enum Engine {
    Local(Box<Channels>),
    Ssh(Remote),
}

fn field<'a>(request: &'a Value, key: &str) -> Result<&'a str> {
    request
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("expected {key}"))
}

fn save_project(path: &Path, project: &Value) -> Result<Value> {
    ensure!(project.is_object(), "expected a project object");
    let bytes =
        serde_json::to_vec(&json!({"format":"sophy-project","version":1,"project":project}))?;
    ensure!(
        bytes.len() <= REQUEST_BYTES,
        "project metadata is too large"
    );
    ensure!(
        !path.extension().is_some_and(|x| x == "gz"),
        "save projects in JSON format"
    );
    sophy_model::atomic(path, |out| Ok(out.write_all(&bytes)?))?;
    Ok(json!({"saved":true}))
}

fn open_project(path: &Path) -> Result<Value> {
    ensure!(path.is_file(), "select a project file");
    let mut bytes = Vec::new();
    File::open(path)?
        .take(REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= REQUEST_BYTES,
        "project metadata is too large"
    );
    let mut v: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        v["format"] == "sophy-project" && v["version"] == 1 && v["project"].is_object(),
        "expected a Sophy v1 project"
    );
    Ok(v["project"].take())
}

impl Engine {
    fn local() -> Result<Self> {
        Ok(Self::Local(Box::new(Channels::new()?)))
    }

    fn dispatch(&mut self, request: Value) -> Result<Value> {
        ensure!(
            serde_json::to_vec(&request)?.len() <= REQUEST_BYTES,
            "request too large"
        );
        match field(&request, "op")? {
            "save_project" => {
                save_project(Path::new(field(&request, "path")?), &request["project"])
            }
            "open_project" => open_project(Path::new(field(&request, "path")?)),
            "connect" => {
                let mut channel =
                    Remote::connect(field(&request, "host")?, field(&request, "executable")?)?;
                let info = channel.call(&json!({"op":"catalog"}))?;
                ensure!(
                    info["protocol"] == PROTOCOL && info["version"] == env!("CARGO_PKG_VERSION"),
                    "the remote Sophy version must match this desktop application"
                );
                *self = Self::Ssh(channel);
                Ok(info)
            }
            "disconnect" => {
                *self = Self::local()?;
                Ok(sophy_service::session::catalog())
            }
            _ => match self {
                Self::Local(local) => local.call(request),
                Self::Ssh(channel) => channel.call(&request),
            },
        }
    }
}
type Bridge = Arc<Mutex<Option<Engine>>>;

#[tauri::command]
async fn rpc(
    app: tauri::AppHandle,
    state: tauri::State<'_, Bridge>,
    request: Value,
) -> Result<Value, String> {
    let engine = state.inner().clone();
    let profile = app.path().app_local_data_dir();
    tauri::async_runtime::spawn_blocking(move || {
        if request["op"]
            .as_str()
            .is_some_and(|s| s.starts_with("recent_"))
        {
            // A recent project may live on a disconnected volume. Its
            // availability must never hold the active worker or SSH mutex.
            static REGISTRY: Mutex<()> = Mutex::new(());
            let _history = REGISTRY
                .lock()
                .map_err(|_| "history unavailable".to_owned())?;
            let dir = profile.map_err(|e| e.to_string())?;
            return recents::handle(&dir, &request).map_err(|e| format!("{e:#}"));
        }
        let mut guard = engine
            .lock()
            .map_err(|_| "session needs to be restarted".to_owned())?;
        let active = guard
            .as_mut()
            .ok_or_else(|| "window is closing".to_owned())?;
        active.dispatch(request).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

// PageLoadEvent::Finished can precede React's first frame by several hundred
// milliseconds. Keep the window hidden until its contents are ready. This
// signal must not queue behind a scientific task or a network file lookup.
#[tauri::command]
fn frontend_ready(signal: tauri::State<'_, mpsc::SyncSender<()>>) {
    let _ = signal.try_send(());
}

// A portable update may replace an EXE at the same path. Ask Explorer to
// refresh just that item, without clearing the user's system icon cache.
#[cfg(windows)]
fn refresh_file_icon() {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{
        SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHChangeNotify,
    };

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // SHCNF_PATHW is limited to MAX_PATH, including the terminator.
    if path.len() <= 260 {
        // SAFETY: path is a live NUL-terminated UTF-16 buffer. UPDATEITEM
        // uses one path and requires a null second item.
        unsafe {
            SHChangeNotify(
                SHCNE_UPDATEITEM,
                SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
                Some(path.as_ptr().cast()),
                None,
            )
        }
    }
}

fn main() -> Result<()> {
    #[cfg(target_os = "linux")]
    renderer::configure();
    let bridge: Bridge = Arc::new(Mutex::new(Some(Engine::local()?)));
    let (signal, ready) = mpsc::sync_channel::<()>(1);
    let app = tauri::Builder::default()
        .manage(bridge)
        .manage(signal)
        .setup(move |app| {
            let main = app
                .get_webview_window("main")
                .context("missing main window")?;
            std::thread::Builder::new()
                .name("sophy-launch".into())
                .spawn(move || {
                    // Fail open even if the frontend fails to initialise. Once
                    // shown, never raise the window on a late signal or reload.
                    let _ = ready.recv_timeout(Duration::from_secs(5));
                    if let Err(error) = main.show() {
                        eprintln!("Could not show Sophy window: {error}");
                    }
                    #[cfg(windows)]
                    refresh_file_icon();
                })?;
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![rpc, frontend_ready])
        .build(tauri::generate_context!())?;
    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            // Drop SSH pipes or join the local worker before process exit.
            let engine = app.state::<Bridge>();
            let _ = engine.lock().unwrap_or_else(|p| p.into_inner()).take();
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_are_versioned_and_cannot_overwrite_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("session.json");
        let project = json!({"columns":["Δ"], "theme":"dark"});
        let mut app = Engine::local()?;
        let save = json!({"op":"save_project","project":project,"path":path});
        assert_eq!(app.dispatch(save.clone())?["saved"], true);
        assert!(app.dispatch(save).is_err());
        assert_eq!(
            app.dispatch(json!({"op":"open_project","path":path}))?,
            project
        );
        std::fs::write(
            &path,
            br#"{"format":"sophy-project","version":2,"project":{}}"#,
        )?;
        assert!(open_project(&path).is_err());
        assert!(
            app.dispatch(json!({"op":"connect","host":"-V","executable":"sophy"}))
                .is_err()
        );
        assert_eq!(app.dispatch(json!({"op":"catalog"}))?["protocol"], PROTOCOL);
        Ok(())
    }
}
