use std::io::{self, Read};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

const REAP: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(20);
const STDERR_KEPT: usize = 16 * 1024;

static SIGNALS: AtomicU32 = AtomicU32::new(0);

pub fn interrupted() -> bool {
    SIGNALS.load(Ordering::SeqCst) > 0
}

fn hurried() -> bool {
    SIGNALS.load(Ordering::SeqCst) > 1
}

#[cfg(unix)]
extern "C" fn on_signal(_: libc::c_int) {
    SIGNALS.fetch_add(1, Ordering::SeqCst);
}

#[cfg(unix)]
pub fn catch_signals() {
    let handler: extern "C" fn(libc::c_int) = on_signal;
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only adds to an atomic, which is async-signal-safe.
        unsafe { libc::signal(signal, handler as libc::sighandler_t) };
    }
}

#[cfg(not(unix))]
pub fn catch_signals() {}

#[cfg(unix)]
fn send(pid: libc::pid_t, signal: libc::c_int) {
    // SAFETY: `kill` takes plain integers and fails only with an errno, which is of no use here.
    unsafe { libc::kill(pid, signal) };
}

/// A child that leads its own process group (on unix) and is killed with that group when it is dropped.
pub struct Proc {
    child: Child,
    status: Option<ExitStatus>,
    reaped: bool,
}

impl Proc {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        Ok(Self {
            child: command.spawn()?,
            status: None,
            reaped: false,
        })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    pub fn stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    pub fn poll(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.reaped {
            return Ok(self.status);
        }
        if self.exited() {
            self.force();
        }
        match self.child.try_wait() {
            Ok(status) => {
                self.reaped = status.is_some();
                self.status = status;
                Ok(status)
            }
            Err(e) => {
                self.reaped = true;
                Err(e)
            }
        }
    }

    pub fn terminate(&mut self) {
        if self.reaped {
            return;
        }
        #[cfg(unix)]
        send(self.child.id() as libc::pid_t, libc::SIGTERM);
        #[cfg(not(unix))]
        let _ = self.child.kill();
    }

    pub fn kill(&mut self) {
        if self.reaped {
            return;
        }
        self.force();
        let deadline = Instant::now() + REAP;
        while !self.reaped && Instant::now() < deadline {
            if let Ok(None) = self.poll() {
                std::thread::sleep(TICK);
            }
        }
    }

    /// Ask the process to stop and give it `grace`; kill it when it will not. True when it stopped by itself.
    pub fn stop(&mut self, grace: Duration) -> bool {
        self.terminate();
        let deadline = Instant::now() + grace;
        loop {
            if !matches!(self.poll(), Ok(None)) {
                return true;
            }
            if Instant::now() >= deadline || hurried() {
                self.kill();
                return false;
            }
            std::thread::sleep(TICK);
        }
    }

    #[cfg(unix)]
    fn force(&mut self) {
        if !self.reaped {
            send(-(self.child.id() as libc::pid_t), libc::SIGKILL);
        }
    }

    #[cfg(not(unix))]
    fn force(&mut self) {
        let _ = self.child.kill();
    }

    /// Whether the leader has exited, seen without reaping it: its zombie still holds the group's id, so the
    /// group can be killed without risk of hitting a process that has since taken the number.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn exited(&self) -> bool {
        // SAFETY: `siginfo_t` is a plain C struct for which all zeroes is a valid value.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a live, writable `siginfo_t`; `waitid` with WNOWAIT only looks at the child.
        let seen = unsafe {
            libc::waitid(
                libc::P_PID,
                self.child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        // SAFETY: `waitid` filled `info` in when it returned 0, and only then is it read.
        seen == 0 && unsafe { info.si_pid() } != 0
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn exited(&self) -> bool {
        false
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.kill();
    }
}

pub struct Finished {
    pub status: ExitStatus,
    pub stderr: String,
}

fn drain(mut pipe: impl Read) -> String {
    let mut kept = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        let room = STDERR_KEPT.saturating_sub(kept.len());
        kept.extend_from_slice(&buf[..n.min(room)]);
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// Run a command to its end with its stderr kept, killing it and its group when it outlasts `timeout` or
/// kerf-evals is interrupted.
pub fn run_bounded(command: &mut Command, timeout: Duration) -> Result<Finished> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut proc = Proc::spawn(command)?;
    let reader = proc.stderr().map(|pipe| std::thread::spawn(move || drain(pipe)));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = proc.poll()? {
            break status;
        }
        if interrupted() {
            proc.kill();
            bail!("interrupted");
        }
        if started.elapsed() > timeout {
            proc.kill();
            bail!("did not finish in {} s and was killed", timeout.as_secs());
        }
        std::thread::sleep(TICK);
    };
    let stderr = reader.and_then(|r| r.join().ok()).unwrap_or_default();
    Ok(Finished { status, stderr })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only asks whether the process exists.
        if unsafe { libc::kill(pid, 0) } != 0 {
            return false;
        }
        match Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output() {
            Ok(out) => {
                let state = String::from_utf8_lossy(&out.stdout);
                !state.trim().is_empty() && !state.trim().starts_with('Z')
            }
            Err(_) => true,
        }
    }

    fn gone_within(pid: i32, secs: u64) -> bool {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < deadline {
            if !alive(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !alive(pid)
    }

    fn pid_in(file: &std::path::Path) -> i32 {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Some(pid) = std::fs::read_to_string(file).ok().and_then(|t| t.trim().parse().ok()) {
                return pid;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no pid in {}", file.display());
    }

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kerf-evals-proc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn killing_a_process_takes_its_whole_group_with_it() {
        let dir = scratch();
        let file = dir.join("pid");
        let mut proc = Proc::spawn(&mut sh(&format!("sleep 300 & echo $! > {}; wait", file.display()))).unwrap();
        let grandchild = pid_in(&file);
        assert!(alive(grandchild));
        proc.kill();
        assert!(proc.poll().unwrap().is_some());
        assert!(gone_within(grandchild, 5), "the backgrounded sleep outlived its group");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dropping_a_process_kills_it() {
        let proc = Proc::spawn(&mut sh("sleep 300")).unwrap();
        let pid = proc.id() as i32;
        assert!(alive(pid));
        drop(proc);
        assert!(gone_within(pid, 5));
    }

    #[test]
    fn a_leader_that_exits_on_its_own_does_not_leave_its_background_jobs() {
        let dir = scratch();
        let file = dir.join("pid");
        let mut proc = Proc::spawn(&mut sh(&format!("sleep 300 & echo $! > {}", file.display()))).unwrap();
        let background = pid_in(&file);
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = proc.poll().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "the shell never exited");
            std::thread::sleep(TICK);
        };
        assert!(status.success());
        assert!(gone_within(background, 5), "the background job outlived its leader");
        assert_eq!(proc.poll().unwrap().map(|s| s.success()), Some(true), "the status is kept");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_asks_first_and_kills_what_ignores_it() {
        let mut polite = Proc::spawn(&mut sh("sleep 300")).unwrap();
        assert!(polite.stop(Duration::from_secs(5)), "sleep exits on SIGTERM");
        let mut stubborn = Proc::spawn(&mut sh("trap '' TERM; while :; do sleep 1; done")).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        assert!(!stubborn.stop(Duration::from_millis(400)), "it ignores SIGTERM");
        assert!(started.elapsed() < Duration::from_secs(8));
        assert!(stubborn.poll().unwrap().is_some());
    }

    #[test]
    fn a_stopped_process_is_never_signalled_again() {
        let mut proc = Proc::spawn(&mut sh("exit 0")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while proc.poll().unwrap().is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(TICK);
        }
        proc.terminate();
        proc.kill();
        assert!(proc.poll().unwrap().unwrap().success());
    }

    #[test]
    fn a_bounded_run_returns_the_status_and_the_stderr() {
        let done = run_bounded(&mut sh("echo oops >&2; exit 3"), Duration::from_secs(30)).unwrap();
        assert_eq!(done.status.code(), Some(3));
        assert_eq!(done.stderr.trim(), "oops");
    }

    #[test]
    fn a_bounded_run_that_outlasts_its_timeout_is_killed() {
        let dir = scratch();
        let file = dir.join("pid");
        let started = Instant::now();
        let message = run_bounded(
            &mut sh(&format!("sleep 300 & echo $! > {}; wait", file.display())),
            Duration::from_secs(1),
        )
        .err()
        .expect("it times out")
        .to_string();
        assert!(message.contains("did not finish in 1 s"), "{message}");
        assert!(started.elapsed() < Duration::from_secs(15));
        assert!(gone_within(pid_in(&file), 5));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_noisy_stderr_neither_blocks_the_child_nor_fills_memory() {
        let done = run_bounded(&mut sh("head -c 400000 /dev/zero | tr '\\0' x >&2"), Duration::from_secs(30)).unwrap();
        assert!(done.status.success());
        assert_eq!(done.stderr.len(), STDERR_KEPT);
    }

    #[test]
    fn a_missing_program_is_an_error_not_a_hang() {
        let mut command = Command::new("/nonexistent/kerf-evals-test-binary");
        assert!(run_bounded(&mut command, Duration::from_secs(5)).is_err());
    }
}
