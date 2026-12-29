//! WebKit on software-only X11 can spend several frames compositing the
//! whole window for a change to a single table row. Use the native 2D path
//! there. Leave hardware displays, Wayland and user overrides untouched.
use std::{env, ffi::OsString, fs, os::unix::process::CommandExt, path::Path, process::Command};

const DISABLE: &str = "WEBKIT_DISABLE_COMPOSITING_MODE";
const FORCE: &str = "WEBKIT_FORCE_COMPOSITING_MODE";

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

fn use_software(get: impl Fn(&str) -> Option<OsString>, drm: &Path) -> bool {
    let x11 = match get("GDK_BACKEND") {
        Some(backend) => backend == "x11",
        None => get("DISPLAY").is_some() && get("WAYLAND_DISPLAY").is_none(),
    };
    x11 && get(DISABLE).is_none()
        && get(FORCE).is_none()
        && (matches!(
            get("LIBGL_ALWAYS_SOFTWARE")
                .as_deref()
                .and_then(|s| s.to_str()),
            Some("1" | "true")
        ) || software_only(drm))
}

fn restore_process_name() {
    // Linux sets comm to the final component of the *exec path* ("exe")
    // even with the original argv[0]. Keep the application identifiable in
    // process monitors without reopening a possibly replaced file by name.
    const COMM: &str = "/proc/self/comm";
    if env::var_os(DISABLE).is_some_and(|v| v == "1")
        && fs::read(COMM).is_ok_and(|s| s == b"exe\n")
        && let Ok(path) = env::current_exe()
        && let Some(name) = path.file_name()
    {
        // The kernel applies TASK_COMM_LEN. A restricted procfs is fine.
        let _ = fs::write(COMM, name.as_encoded_bytes());
    }
}

pub fn configure() {
    if !use_software(|key| env::var_os(key), Path::new("/sys/class/drm")) {
        restore_process_name();
        return;
    }
    // Changing acceleration on an already loading WebKitGTK view can lose
    // wheel events across the entire page. Select the backend before WebKit
    // starts. exec keeps the PID and arguments, without mutating the live
    // process environment or leaving a launcher. DISABLE prevents re-entry.
    let mut args = env::args_os();
    let mut app = Command::new("/proc/self/exe");
    if let Some(name) = args.next() {
        app.arg0(name);
    }
    let error = app.args(args).env(DISABLE, "1").exec();
    // Restricted environments may not mount procfs. Use WebKit defaults there.
    eprintln!("Sophy could not select software rendering ({error}). Using the system renderer.");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unconfigured_software_x11_selects_the_2d_path() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let choose = |vars: &[(&str, &str)]| {
            use_software(
                |key| vars.iter().find(|v| v.0 == key).map(|v| v.1.into()),
                dir.path(),
            )
        };
        let x = ("DISPLAY", ":1");
        let wayland = ("WAYLAND_DISPLAY", "wayland-0");
        assert!(choose(&[x]));
        assert!(!choose(&[]));
        assert!(!choose(&[x, wayland]));
        assert!(!choose(&[x, ("GDK_BACKEND", "wayland")]));
        assert!(choose(&[x, wayland, ("GDK_BACKEND", "x11")]));
        for key in [DISABLE, FORCE] {
            for value in ["", "0", "1"] {
                assert!(!choose(&[x, (key, value)]));
            }
        }
        fs::create_dir(dir.path().join("renderD128"))?;
        assert!(!choose(&[x]));
        assert!(choose(&[x, ("LIBGL_ALWAYS_SOFTWARE", "true")]));
        Ok(())
    }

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
