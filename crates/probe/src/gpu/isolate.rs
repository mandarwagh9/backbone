//! Runs driver code and vendor tools in child processes with a time limit.

use std::{
    ffi::OsStr,
    io::Read,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub const TIME_LIMIT: Duration = Duration::from_secs(10);
const HELPER_ARG: &str = "__backbone-probe-driver";
/// The interface to the graphics driver on this system.
const API: &str = if cfg!(target_os = "macos") { "Metal" } else { "Vulkan" };
/// Drivers and layers sometimes print to stdout, so the answer is on a line of its own.
const MARKER: &str = "BACKBONE-PROBE:";

static CAN_ISOLATE: AtomicBool = AtomicBool::new(false);

/// Call first thing in `main`. When this process was started as a probe helper, it does that job
/// and exits. Otherwise it returns, and later detection runs driver code in a child process.
///
/// Programs that skip this still work, but a driver crash would then end the program.
pub fn init() {
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new(HELPER_ARG)) {
        let answer = super::driver_in_process();
        let json = serde_json::to_string(&answer).expect("readings always serialize");
        println!("\n{MARKER}{json}");
        std::process::exit(0);
    }
    CAN_ISOLATE.store(true, Ordering::Relaxed);
}

pub fn driver() -> Result<super::Driver, String> {
    if !CAN_ISOLATE.load(Ordering::Relaxed) {
        return super::driver_in_process();
    }
    let exe = std::env::current_exe().map_err(|e| format!("{API} check could not start: {e}"))?;
    let out =
        run(Command::new(exe).arg(HELPER_ARG), TIME_LIMIT).map_err(|e| format!("{API} check failed: {e}"))?;
    parse_answer(&out)
}

fn parse_answer(out: &str) -> Result<super::Driver, String> {
    let json = out
        .lines()
        .find_map(|l| l.strip_prefix(MARKER))
        .ok_or_else(|| format!("{API} check gave no answer"))?;
    serde_json::from_str::<Result<_, String>>(json).map_err(|e| format!("{API} check: {e}"))?
}

/// Runs a command and returns its stdout. Kills it when the time is up.
pub fn run(command: &mut Command, limit: Duration) -> Result<String, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut pipe = child.stdout.take().expect("stdout is piped");
    // Read on another thread, because a child that fills the pipe would otherwise never exit.
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return reader.join().map_err(|_| "output could not be read".into());
            }
            Ok(Some(status)) => return Err(format!("it stopped with {status}")),
            Ok(None) if start.elapsed() < limit => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer within {} seconds", limit.as_secs_f32()));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let (program, flag) = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
        let mut c = Command::new(program);
        c.args([flag, script]);
        c
    }

    #[test]
    fn a_hung_child_is_stopped_at_the_time_limit() {
        let mut slow = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]);
            c
        } else {
            shell("exec sleep 30")
        };
        let start = Instant::now();
        let err = run(&mut slow, Duration::from_millis(300)).unwrap_err();
        assert!(err.contains("no answer"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_crashed_or_missing_child_is_an_error() {
        assert!(run(&mut shell("exit 3"), TIME_LIMIT).unwrap_err().contains("stopped"));
        assert!(run(&mut Command::new("backbone-no-such-program"), TIME_LIMIT).is_err());
    }

    #[test]
    fn the_answer_is_found_among_driver_chatter() {
        let out = format!("driver says hello\n{MARKER}{{\"Ok\":{{\"vulkan\":[],\"metal\":[]}}}}\nbye\n");
        assert_eq!(parse_answer(&out), Ok(super::super::Driver::default()));
        let out = format!("{MARKER}{{\"Err\":\"no loader\"}}\n");
        assert_eq!(parse_answer(&out), Err("no loader".into()));
        assert!(parse_answer("nothing useful").is_err());
    }
}
