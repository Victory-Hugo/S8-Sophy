//! WebKit on software-only X11 can spend several frames compositing the
//! whole window for a change to a single table row. Use the native 2D path
//! there. Leave hardware displays, Wayland and user overrides untouched.
use std::{env, fs, path::Path};
use tauri::Manager;
use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};

fn software_only(drm: &Path) -> bool {
    let Ok(nodes) = fs::read_dir(drm) else {
        return false;
    };
    for node in nodes {
        let Ok(node) = node else { return false };
        if !node.file_name().to_string_lossy().starts_with("renderD") {
            continue;
        }
        let Ok(info) = fs::read_to_string(node.path().join("device/uevent")) else {
            return false;
        };
        if !info.lines().any(|line| line == "DRIVER=faux_driver") {
            return false;
        }
    }
    true
}

pub fn configure(app: &tauri::App) -> tauri::Result<()> {
    let x11 = match env::var("GDK_BACKEND") {
        Ok(backend) => backend == "x11",
        Err(_) => env::var_os("DISPLAY").is_some() && env::var_os("WAYLAND_DISPLAY").is_none(),
    };
    if !x11
        || env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_some()
        || env::var_os("WEBKIT_FORCE_COMPOSITING_MODE").is_some()
        || (!matches!(
            env::var("LIBGL_ALWAYS_SOFTWARE").as_deref(),
            Ok("1" | "true")
        ) && !software_only(Path::new("/sys/class/drm")))
    {
        return Ok(());
    }
    if let Some(view) = app.get_webview_window("main") {
        view.with_webview(|handle| {
            if let Some(settings) = handle.inner().settings() {
                settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_mixed_render_nodes_keep_platform_defaults() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(!software_only(&root.join("absent")));
        assert!(software_only(root));
        let add = |name: &str, driver: &str| {
            let device = root.join(name).join("device");
            fs::create_dir_all(&device)?;
            fs::write(device.join("uevent"), format!("DRIVER={driver}\n"))
        };
        add("renderD128", "faux_driver")?;
        assert!(software_only(root));
        add("renderD129", "i915")?;
        assert!(!software_only(root));
        Ok(())
    }
}
