//! CUPS (`lpstat` / `lp`) process runner and `xdg-open` print-preview launcher for Linux GTK 3.

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::linux::print_gtk::{
    build_lp_args, build_xdg_open_args, parse_lpstat_printers, write_secure_print_pdf, PrintJobSpec,
};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::LinuxApp;

fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> Result<Output, String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn command: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                return child
                    .wait_with_output()
                    .map_err(|e| format!("Failed reading command output: {e}"));
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("CUPS command timed out.".to_owned());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Failed waiting on command: {e}"));
            }
        }
    }
}

pub(crate) fn discover_cups_printers() -> (Vec<String>, Option<String>) {
    let run_lpstat = |flag: &str| {
        let mut cmd = Command::new("lpstat");
        cmd.arg(flag).env("LC_ALL", "C");
        run_command_with_timeout(&mut cmd, Duration::from_secs(3))
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    parse_lpstat_printers(&run_lpstat("-e"), &run_lpstat("-d"))
}

pub(crate) fn submit_pdf_to_cups(spec: &PrintJobSpec, pdf_bytes: &[u8]) -> Result<String, String> {
    let temp_path = write_secure_print_pdf(pdf_bytes, &spec.job_title)?;
    let args = match build_lp_args(spec, &temp_path) {
        Ok(a) => a,
        Err(e) => {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }
    };
    let mut cmd = Command::new("lp");
    cmd.args(&args).env("LC_ALL", "C");
    let res = run_command_with_timeout(&mut cmd, Duration::from_secs(10));
    let _ = std::fs::remove_file(&temp_path);
    match res {
        Ok(out) if out.status.success() => {
            let info = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if info.is_empty() {
                Ok(format!("Sent \"{}\" to printer.", spec.job_title))
            } else {
                Ok(format!("Print queued: {info}"))
            }
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            Err(if err.is_empty() {
                "CUPS `lp` failed to queue print job.".to_owned()
            } else {
                format!("Print failed: {err}")
            })
        }
        Err(err) if err.contains("timed out") => Err(err),
        Err(_) => Err("CUPS `lp` command not found — use Save PDF instead.".to_owned()),
    }
}

pub(crate) unsafe fn preview_pdf_bytes(app: &mut LinuxApp, title: &str, pdf_bytes: &[u8]) {
    let temp_path = match write_secure_print_pdf(pdf_bytes, title) {
        Ok(p) => p,
        Err(err) => {
            set_status_notice(app, &err);
            return;
        }
    };
    let args = match build_xdg_open_args(&temp_path) {
        Ok(a) => a,
        Err(err) => {
            let _ = std::fs::remove_file(&temp_path);
            set_status_notice(app, &err);
            return;
        }
    };
    match Command::new("xdg-open")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            let _ = std::thread::spawn(move || {
                let _ = child.wait();
                std::thread::sleep(Duration::from_secs(60));
                let _ = std::fs::remove_file(&temp_path);
            });
            set_status_notice(app, &format!("Opened Print Preview for \"{title}\"."));
        }
        Err(_) => {
            let _ = std::fs::remove_file(&temp_path);
            set_status_notice(app, "Print Preview unavailable (`xdg-open` not found).");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_150_run_command_with_timeout_handles_success_and_missing_binary() {
        let mut ok_cmd = Command::new("sh");
        ok_cmd.arg("-c").arg("printf ok");
        let out = run_command_with_timeout(&mut ok_cmd, Duration::from_secs(2))
            .expect("sh should succeed");
        assert!(out.status.success());
        assert_eq!(out.stdout, b"ok");

        let mut missing = Command::new("notezero_nonexistent_cups_binary_xyz");
        let err = run_command_with_timeout(&mut missing, Duration::from_secs(1))
            .expect_err("missing binary must fail");
        assert!(err.starts_with("Failed to spawn command:"));

        let mut slow = Command::new("sh");
        slow.arg("-c").arg("sleep 2");
        let timeout_err = run_command_with_timeout(&mut slow, Duration::from_millis(40))
            .expect_err("slow command must time out");
        assert_eq!(timeout_err, "CUPS command timed out.");
    }
}
