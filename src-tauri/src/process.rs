use tokio::process::Command;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Configures a background subprocess with its own process group (Unix) or `CREATE_NO_WINDOW` (Windows)
/// so cancelling a job can terminate the entire process tree cleanly without flashing consoles.
pub fn configure_background_command(cmd: &mut Command) {
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Terminates a spawned subprocess and all of its children (e.g., `yt-dlp` + `ffmpeg` helpers).
pub async fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }

    #[cfg(unix)]
    {
        let pgid = -(pid as i32);
        // SAFETY: `kill(pgid, sig)` sends a signal to process group `pid`; no pointers dereferenced.
        let res = unsafe { libc::kill(pgid, libc::SIGTERM) };
        if res == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            unsafe {
                libc::kill(pgid, libc::SIGKILL);
            }
        } else {
            unsafe {
                libc::kill(pid as i32, libc::SIGKILL);
            }
        }
    }

    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status().await;
    }
}
