//! Windows per-user login auto-start helper (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`).
//!
//! Uses `reg.exe` with `CREATE_NO_WINDOW` so no console flashes and zero `unsafe` code is required.

use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const RUN_KEY_PATH: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "AirRelay";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn reg_command() -> Command {
    let mut cmd = Command::new("reg");
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Returns `true` if AirRelay is currently registered in the current user's Windows Run key.
pub fn is_launch_at_startup_enabled() -> bool {
    reg_command()
        .args(["query", RUN_KEY_PATH, "/v", VALUE_NAME])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// Enables or disables per-user Windows login auto-start for the current executable.
pub fn set_launch_at_startup(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|err| format!("无法获取当前程序路径：{err}"))?;
        let quoted = format!("\"{}\"", exe.display());
        let output = reg_command()
            .args([
                "add",
                RUN_KEY_PATH,
                "/v",
                VALUE_NAME,
                "/t",
                "REG_SZ",
                "/d",
                &quoted,
                "/f",
            ])
            .output()
            .map_err(|err| format!("写入开机自启注册表失败：{err}"))?;
        if !output.status.success() {
            return Err("写入开机自启注册表被系统拒绝".into());
        }
    } else {
        let output = reg_command()
            .args(["delete", RUN_KEY_PATH, "/v", VALUE_NAME, "/f"])
            .output()
            .map_err(|err| format!("移除开机自启注册表失败：{err}"))?;
        // Ignore "not found" when already disabled.
        if !output.status.success() && is_launch_at_startup_enabled() {
            return Err("移除开机自启项失败".into());
        }
    }
    Ok(())
}
