//! A child process that never outlives Backbone, even when Backbone is killed.

use std::{
    io::{self, Read},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// For listing the graphics cards, which starts the graphics driver. The probe gives the driver 10
/// seconds. This also covers reading the engine from a slow drive and a virus scanner's look at it.
pub const DEVICES_LIMIT: Duration = Duration::from_secs(25);

/// How long to wait for the end of a program that was told to end.
const END_LIMIT: Duration = Duration::from_secs(30);

pub struct Tied {
    child: Child,
    #[cfg(all(unix, not(target_os = "linux")))]
    watcher: Option<Watcher>,
    #[cfg(windows)]
    _job: Option<windows::core::Owned<windows::Win32::Foundation::HANDLE>>,
}

impl Tied {
    pub fn spawn(command: &mut Command) -> io::Result<Tied> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // SAFETY: prctl is safe to call between fork and exec.
            unsafe {
                command.pre_exec(|| match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) {
                    0 => Ok(()),
                    _ => Err(io::Error::last_os_error()),
                });
            }
        }
        let child = command.spawn()?;
        Ok(Tied {
            #[cfg(windows)]
            _job: job_for(&child).ok(),
            #[cfg(all(unix, not(target_os = "linux")))]
            watcher: Watcher::new(child.id()).ok(),
            child,
        })
    }

    /// The exit status, once the process has ended.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        let ended = self.child.try_wait().ok().flatten();
        // From here on another program can get the same number.
        #[cfg(all(unix, not(target_os = "linux")))]
        if ended.is_some() {
            self.watcher = None;
        }
        ended
    }
}

impl Drop for Tied {
    fn drop(&mut self) {
        #[cfg(all(unix, not(target_os = "linux")))]
        drop(self.watcher.take());
        let _ = self.child.kill();
        // A program that is stuck inside a driver may never end. Backbone goes on without it.
        let start = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) && start.elapsed() < END_LIMIT {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// macOS cannot tie two processes together. So a shell waits for the end of a pipe that Backbone holds
/// open, and then ends the engine. The system closes the pipe however Backbone ends.
#[cfg(all(unix, any(test, not(target_os = "linux"))))]
struct Watcher(Child);

#[cfg(all(unix, any(test, not(target_os = "linux"))))]
impl Watcher {
    fn new(engine: u32) -> io::Result<Watcher> {
        use std::os::unix::process::CommandExt;
        Command::new("/bin/sh")
            .args(["-c", r#"read -r _; kill -9 "$0""#, &engine.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Ctrl+C must not end it before the engine.
            .process_group(0)
            .spawn()
            .map(Watcher)
    }
}

#[cfg(all(unix, any(test, not(target_os = "linux"))))]
impl Drop for Watcher {
    fn drop(&mut self) {
        // Killed before its pipe closes, so it does nothing.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs a short command. Returns how it ended and what it printed, or stops it after `limit`.
pub fn output(command: &mut Command, limit: Duration) -> io::Result<(ExitStatus, Vec<u8>)> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let start = Instant::now();
    let mut process = Tied::spawn(command)?;
    let mut out = process.child.stdout.take().expect("stdout is piped");
    let (tell, printed) = mpsc::channel();
    thread::spawn(move || {
        let mut text = Vec::new();
        let _ = tell.send(out.read_to_end(&mut text).map(|_| text));
    });
    let late = || io::Error::new(io::ErrorKind::TimedOut, format!("no answer within {limit:?}"));
    // The output ends when the program does.
    let text = printed.recv_timeout(limit).map_err(|_| late())??;
    loop {
        if let Some(status) = process.ended() {
            return Ok((status, text));
        }
        if start.elapsed() > limit {
            return Err(late());
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Windows closes the job's last handle when Backbone ends for any reason, and that ends the child.
#[cfg(windows)]
fn job_for(child: &Child) -> windows::core::Result<windows::core::Owned<windows::Win32::Foundation::HANDLE>> {
    use std::os::windows::io::AsRawHandle;
    use windows::{
        Win32::{
            Foundation::HANDLE,
            System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
        },
        core::Owned,
    };
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the job handle is owned here, `info` outlives the call, and the child is running.
    unsafe {
        let job = Owned::new(CreateJobObjectW(None, None)?);
        SetInformationJobObject(
            *job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )?;
        AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle()))?;
        Ok(job)
    }
}

/// Written for macOS and tried on Linux.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sleeper() -> Child {
        Command::new("sleep").arg("60").spawn().unwrap()
    }

    #[test]
    fn the_engine_ends_when_the_pipe_closes() {
        let mut engine = sleeper();
        let mut watcher = Watcher::new(engine.id()).unwrap();
        thread::sleep(Duration::from_millis(200));
        assert!(engine.try_wait().unwrap().is_none(), "it runs as long as Backbone does");
        // What the system does when Backbone ends.
        drop(watcher.0.stdin.take());
        let start = Instant::now();
        while engine.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_dismissed_watcher_leaves_the_engine_alone() {
        let mut engine = sleeper();
        drop(Watcher::new(engine.id()).unwrap());
        thread::sleep(Duration::from_millis(200));
        assert!(engine.try_wait().unwrap().is_none());
        engine.kill().unwrap();
        engine.wait().unwrap();
    }
}
