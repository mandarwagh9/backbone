//! Backbone in a window of its own: opened with a double-click or from the menu, not typed in a
//! terminal. Such a window closes with the program, so it has to wait when there is something to read.

use crate::{install, progress::say, start};
use std::io::{IsTerminal, stdin};

/// Whether the window was opened for this program alone.
pub fn own() -> bool {
    #[cfg(windows)]
    {
        // SAFETY: the list is as long as the call is told.
        let programs = unsafe { windows::Win32::System::Console::GetConsoleProcessList(&mut [0; 2]) };
        programs == 1 && stdin().is_terminal()
    }
    #[cfg(not(windows))]
    false
}

/// Waits until the person has read the window.
pub fn wait() {
    if stdin().is_terminal() {
        eprint!("\nPress Enter to close this window. ");
        let _ = stdin().read_line(&mut String::new());
    }
}

#[derive(Debug, PartialEq)]
enum Answer {
    Install,
    Run,
    Stop,
}

/// After a double-click on a program that is not installed. False when the person wants to stop.
pub fn welcome() -> Result<bool, String> {
    if install::is_installed() {
        return Ok(true);
    }
    say("Backbone picks AI models that fit this computer and runs them here.\n");
    say("  Enter  add Backbone to the Start menu, and start it");
    say("  r      only start it, without adding anything");
    say("  n      stop");
    let answer = loop {
        let Some(line) = start::line("\nYour choice: ") else { break Answer::Stop };
        if let Some(answer) = understand(&line) {
            break answer;
        }
    };
    if answer == Answer::Install {
        install::install()?;
    }
    say("");
    Ok(answer != Answer::Stop)
}

fn understand(line: &str) -> Option<Answer> {
    match line.trim().to_lowercase().as_str() {
        "" | "y" | "yes" => Some(Answer::Install),
        "r" | "run" => Some(Answer::Run),
        "n" | "no" | "q" => Some(Answer::Stop),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_installs_and_unclear_words_are_asked_again() {
        assert_eq!(understand("\r\n"), Some(Answer::Install));
        assert_eq!(understand(" R\n"), Some(Answer::Run));
        assert_eq!(understand("n\n"), Some(Answer::Stop));
        assert_eq!(understand("what?\n"), None);
    }
}
