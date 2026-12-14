#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    if let Some(root) = std::env::var_os("APPDIR") {
        // linuxdeploy replaces the system search path even when no plugins were bundled.
        let bundled = std::path::Path::new(&root).join("usr/lib/gstreamer-1.0");
        let system = "/usr/lib/gstreamer-1.0";
        if !bundled.is_dir() && std::path::Path::new(system).is_dir()
            && std::env::var_os("GST_PLUGIN_PATH_1_0").is_none()
            && std::env::var_os("GST_PLUGIN_PATH").is_none()
        {
            // SAFETY: single-threaded entry point, before Tauri starts GTK or any workers.
            unsafe { std::env::set_var("GST_PLUGIN_PATH_1_0", system) };
        }
    }
    chatwoot_desktop_lib::run();
}
