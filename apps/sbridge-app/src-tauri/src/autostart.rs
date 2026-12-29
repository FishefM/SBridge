#[cfg(target_os = "linux")]
use std::path::PathBuf;

pub fn get_autostart_status() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "SBridge",
            ])
            .creation_flags(0x08000000)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(target_os = "linux")]
    {
        let systemd_enabled = std::process::Command::new("systemctl")
            .args(["--user", "is-enabled", "sbridge.service"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if systemd_enabled {
            return true;
        }
        linux_autostart_desktop_path()
            .map(|p| p.exists())
            .unwrap_or(false)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        false
    }
}

pub fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let value = format!("\"{}\" --minimized", exe.display());
            let out = std::process::Command::new("reg")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "SBridge",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &value,
                    "/f",
                ])
                .creation_flags(0x08000000)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        } else {
            let _ = std::process::Command::new("reg")
                .args([
                    "delete",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "SBridge",
                    "/f",
                ])
                .creation_flags(0x08000000)
                .output();
        }
        Ok(get_autostart_status())
    }
    #[cfg(target_os = "linux")]
    {
        let desktop_path = linux_autostart_desktop_path()
            .ok_or_else(|| "No se pudo determinar ~/.config/autostart".to_string())?;
        if enabled {
            let service_exists = std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".config/systemd/user/sbridge.service").exists())
                .unwrap_or(false);
            if service_exists {
                let _ = std::process::Command::new("systemctl")
                    .args(["--user", "enable", "sbridge.service"])
                    .output();
            } else {
                if let Some(parent) = desktop_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let content = format!(
                    "[Desktop Entry]\nType=Application\nName=SBridge\nExec=\"{}\" --minimized\nX-GNOME-Autostart-enabled=true\n",
                    exe.display()
                );
                std::fs::write(&desktop_path, content).map_err(|e| e.to_string())?;
            }
        } else {
            let _ = std::process::Command::new("systemctl")
                .args(["--user", "disable", "sbridge.service"])
                .output();
            if desktop_path.exists() {
                let _ = std::fs::remove_file(&desktop_path);
            }
        }
        Ok(get_autostart_status())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = enabled;
        Ok(false)
    }
}

#[cfg(target_os = "linux")]
fn linux_autostart_desktop_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/autostart/sbridge-app.desktop"))
}
