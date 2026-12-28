//! Shows how far an image is, and how long the rest should take. Times come only from this
//! computer: from earlier images, or from the steps already done.

use backbone_engines::diffusion::{Stage, Times};
use std::{
    io::{IsTerminal, Write, stderr},
    time::{Duration, Instant},
};

/// Prints a line for the person. `eprintln!` ends the program when nobody reads its messages any
/// more, for example after another program started `backbone serve` and closed the pipe.
pub fn say(text: impl std::fmt::Display) {
    let _ = writeln!(stderr(), "{text}");
}

/// Progress on stderr: one moving line in a terminal, a few plain lines in a log.
pub struct Display {
    terminal: bool,
    usual: Option<Times>,
    stage: Option<Stage>,
    /// When this stage began, and its latest step.
    began: Instant,
    stepped: Instant,
    drawn: Option<Instant>,
}

impl Display {
    pub fn new(usual: Option<Times>) -> Display {
        let now = Instant::now();
        Display {
            terminal: stderr().is_terminal(),
            usual,
            stage: None,
            began: now,
            stepped: now,
            drawn: None,
        }
    }

    /// Returns the time left for the whole image, when earlier images tell.
    pub fn show(&mut self, stage: Stage, total: Duration) -> Option<Duration> {
        let before = self.stage.replace(stage);
        if before.is_none_or(|b| b.order() != stage.order()) {
            self.began = Instant::now();
        }
        if before != Some(stage) {
            self.stepped = Instant::now();
        }
        let due = match self.terminal {
            true => before != Some(stage) || self.drawn.is_none_or(|t| t.elapsed().as_millis() > 500),
            false => worth_a_line(before, stage),
        };
        let left = left(stage, self.stepped - self.began, self.stepped.elapsed(), self.usual.as_ref());
        let whole = left.filter(|_| self.usual.is_some());
        if !due {
            return whole;
        }
        self.drawn = Some(Instant::now());
        let line = line(stage, total, left, self.usual.is_some());
        if self.terminal {
            let _ = write!(stderr(), "\r{line:<78}").and_then(|()| stderr().flush());
        } else {
            say(line);
        }
        whole
    }

    pub fn finish(&mut self) {
        if self.terminal && self.drawn.take().is_some() {
            say("");
        }
    }
}

/// In a log, one line for each stage and drawing step, and for each quarter of the last stage.
fn worth_a_line(before: Option<Stage>, now: Stage) -> bool {
    let quarter = |s: Stage| match s {
        Stage::Finishing { done, total } if total > 0 => done * 4 / total,
        _ => 0,
    };
    match before {
        Some(b) if b.order() == now.order() => match now {
            Stage::Finishing { .. } => quarter(b) != quarter(now),
            _ => b != now,
        },
        _ => true,
    }
}

/// Time left: for the whole image when `usual` is known, otherwise for this stage only.
/// `None` when there is nothing to go by.
fn left(stage: Stage, until_last_step: Duration, since: Duration, usual: Option<&Times>) -> Option<Duration> {
    let (done, total, usual_here, usual_after) = match stage {
        Stage::Loading => (0, 0, usual.map(|u| u.loading), usual.map(|u| u.drawing + u.finishing)),
        Stage::Drawing { done, total } => (done, total, usual.map(|u| u.drawing), usual.map(|u| u.finishing)),
        Stage::Finishing { done, total } => (done, total, usual.map(|u| u.finishing), None),
    };
    let here = match done {
        // The pace of this run says more than an earlier one.
        1.. => (until_last_step / done * (total - done.min(total))).saturating_sub(since),
        0 => usual_here?.saturating_sub(until_last_step + since),
    };
    Some(here + usual_after.unwrap_or_default())
}

fn line(stage: Stage, so_far: Duration, left: Option<Duration>, whole: bool) -> String {
    let what = match stage {
        Stage::Loading => "Loading".to_string(),
        // Counted from 1, and the step being worked on is the next one.
        Stage::Drawing { done, total } => format!("Drawing, step {} of {total}", (done + 1).min(total)),
        Stage::Finishing { total: 0, .. } => "Finishing".to_string(),
        Stage::Finishing { done, total } => format!("Finishing, part {} of {total}", (done + 1).min(total)),
    };
    let mut line = format!("  {what} ({})", words(so_far));
    if let Some(left) = left.filter(|l| l.as_secs() > 0) {
        line += &format!(". About {} left", words(rounded(left)));
        if !whole && matches!(stage, Stage::Drawing { .. }) {
            line += ", then finishing";
        }
    }
    line
}

/// A guess does not deserve single seconds above a minute.
pub fn rounded(d: Duration) -> Duration {
    match d.as_secs() {
        0..60 => d,
        s => Duration::from_secs((s + 2) / 5 * 5),
    }
}

/// `45 s` or `3 min 10 s`.
pub fn words(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..60 => format!("{s} s"),
        s if s % 60 == 0 => format!("{} min", s / 60),
        s => format!("{} min {} s", s / 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn usual() -> Times {
        Times { loading: S(5), drawing: S(140), finishing: S(45) }
    }

    #[test]
    fn a_first_image_gets_no_guess_before_its_first_step() {
        assert_eq!(left(Stage::Loading, S(0), S(3), None), None);
        assert_eq!(left(Stage::Drawing { done: 0, total: 4 }, S(0), S(30), None), None);
        let one = Stage::Drawing { done: 1, total: 4 };
        assert_eq!(left(one, S(36), S(6), None), Some(S(102)));
        assert_eq!(
            line(one, S(47), Some(S(102)), false),
            "  Drawing, step 2 of 4 (47 s). About 1 min 40 s left, then finishing"
        );
    }

    #[test]
    fn earlier_images_give_the_time_for_the_whole() {
        let u = usual();
        assert_eq!(left(Stage::Loading, S(0), S(2), Some(&u)), Some(S(188)));
        assert_eq!(left(Stage::Drawing { done: 2, total: 4 }, S(80), S(10), Some(&u)), Some(S(115)));
        assert_eq!(left(Stage::Finishing { done: 0, total: 0 }, S(0), S(5), Some(&u)), Some(S(40)));
    }

    #[test]
    fn a_run_slower_than_usual_shows_no_negative_time() {
        let done = Stage::Finishing { done: 0, total: 0 };
        let time = left(done, S(0), S(99), Some(&usual()));
        assert_eq!(time, Some(S(0)));
        assert_eq!(line(done, S(250), time, true), "  Finishing (4 min 10 s)");
    }

    #[test]
    fn a_log_gets_a_few_lines() {
        let part = |done| Stage::Finishing { done, total: 49 };
        assert!(worth_a_line(None, Stage::Loading));
        assert!(!worth_a_line(Some(Stage::Loading), Stage::Loading));
        assert!(worth_a_line(Some(Stage::Loading), Stage::Drawing { done: 0, total: 4 }));
        let lines = (1..=49).filter(|&n| worth_a_line(Some(part(n - 1)), part(n))).count();
        assert_eq!(lines, 4);
    }

    #[test]
    fn times_are_short_to_read() {
        assert_eq!([S(9), S(60), S(191)].map(words), ["9 s", "1 min", "3 min 11 s"]);
        assert_eq!([S(59), S(191), S(193)].map(rounded), [S(59), S(190), S(195)]);
    }
}
