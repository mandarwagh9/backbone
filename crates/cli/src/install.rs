//! `backbone install` and `backbone uninstall`: Backbone as a program in the menu of the system.
//!
//! Everything belongs to the current user, so no administrator is needed. PATH is not changed.
//! Models, engines and agents are in the data folder (`paths::home`), which stays unless the person
//! says otherwise.

use crate::{doctor::gib, paths, progress::say, start};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// The licences of the libraries inside the program. It lies beside the program in a package.
const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";
/// How long to try to replace a program. A virus scanner opens new ones for a moment.
const REPLACE_LIMIT: Duration = Duration::from_secs(3);

#[derive(clap::Args)]
pub struct Uninstall {
    /// Also delete the downloaded models and engines, without asking
    #[arg(long, conflicts_with = "keep_models")]
    delete_models: bool,
    /// Keep the downloaded models and engines, without asking
    #[arg(long)]
    keep_models: bool,
}

impl Uninstall {
    /// Whether a person is meant to be there.
    pub fn asks(&self) -> bool {
        !self.delete_models && !self.keep_models
    }
}

/// Where the parts go.
struct Places {
    /// Holds the program and nothing of anyone else.
    folder: PathBuf,
    program: PathBuf,
    #[cfg(any(windows, target_os = "linux"))]
    menu: PathBuf,
    /// On Linux the menu needs the picture as a file.
    #[cfg(target_os = "linux")]
    icon: PathBuf,
    /// A link in the folder for a person's own commands.
    #[cfg(target_os = "linux")]
    command: PathBuf,
}

fn places() -> Result<Places, String> {
    #[cfg(windows)]
    {
        let folder = |name: &str| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|d| d.is_absolute())
                .ok_or(format!("{name} is not set"))
        };
        let programs = folder("LOCALAPPDATA")?.join("Programs").join("Backbone");
        Ok(Places {
            program: programs.join("backbone.exe"),
            folder: programs,
            menu: folder("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs\Backbone.lnk"),
        })
    }
    #[cfg(target_os = "linux")]
    {
        let home = env::home_dir().filter(|d| d.is_absolute()).ok_or("there is no home folder")?;
        let share = env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|d| d.is_absolute());
        let share = share.unwrap_or_else(|| home.join(".local/share"));
        let folder = home.join(".local/lib/backbone");
        Ok(Places {
            program: folder.join("backbone"),
            folder,
            menu: share.join("applications/backbone.desktop"),
            icon: share.join("icons/hicolor/scalable/apps/backbone.svg"),
            command: home.join(".local/bin/backbone"),
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err("there is no installation for this system yet. Backbone runs from any folder".into())
}

/// Whether this very program is the installed one.
pub fn is_installed() -> bool {
    let same = |p: Places| {
        Some(fs::canonicalize(p.program).ok()? == fs::canonicalize(env::current_exe().ok()?).ok()?)
    };
    places().ok().and_then(same).unwrap_or(false)
}

/// Copies the program that is running, and adds it to the menu. Replaces an older one.
/// Returns the installed program.
pub fn install() -> Result<PathBuf, String> {
    let to = places()?;
    if is_installed() {
        return Err("this Backbone is already installed".into());
    }
    not_running()?;
    install_to(&to, &env::current_exe().map_err(|e| e.to_string())?)?;
    say(format_args!("Backbone is installed in {}, and is in your menu.", paths::display(&to.folder)));
    say(system::HOW_TO_REMOVE);
    Ok(to.program)
}

fn install_to(to: &Places, from: &Path) -> Result<(), String> {
    let error = |p: &Path, e: io::Error| format!("{}: {e}", paths::display(p));
    fs::create_dir_all(&to.folder).map_err(|e| error(&to.folder, e))?;
    // Under another name first, so that a full drive does not leave half a program.
    let fresh = to.folder.join(format!("new-{}", std::process::id()));
    let copied = fs::copy(from, &fresh)
        .map_err(|e| error(&to.program, e))
        .and_then(|_| replace(&fresh, &to.program).map_err(|e| held(&to.program, e)));
    if copied.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    copied?;
    let notices = from.with_file_name(NOTICES);
    if notices.is_file() {
        fs::copy(&notices, to.folder.join(NOTICES)).map_err(|e| error(&notices, e))?;
    }
    system::add(to)
}

fn replace(fresh: &Path, program: &Path) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match fs::rename(fresh, program) {
            Err(_) if cfg!(windows) && start.elapsed() < REPLACE_LIMIT => {
                thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

/// Windows neither replaces nor deletes a program that runs, and only says that access is denied.
/// `not_running` sees the Backbone on the usual port, and not one that measures or has another port.
fn held(program: &Path, e: io::Error) -> String {
    let why = match e.kind() == io::ErrorKind::PermissionDenied && cfg!(windows) && program.is_file() {
        true => "The installed Backbone may still be open. Close all its windows, and try again: ",
        false => "",
    };
    format!("{why}{}: {e}", paths::display(program))
}

pub fn uninstall(options: &Uninstall) -> Result<(), String> {
    let at = places()?;
    if !at.program.is_file() {
        return Err("Backbone is not installed".into());
    }
    not_running()?;
    uninstall_from(&at)?;
    say("Backbone is no longer installed.");
    models(options)
}

fn uninstall_from(at: &Places) -> Result<(), String> {
    // Windows keeps a folder in which a program was started.
    let _ = env::set_current_dir(env::temp_dir());
    // Before the entries in the system, because these are the way to try again.
    remove_program(at)?;
    system::remove(at)?;
    // Only files that Backbone put there. Others stay, and then the folder does too.
    let _ = fs::remove_file(at.folder.join(NOTICES));
    let _ = fs::remove_dir(&at.folder);
    Ok(())
}

/// A program that runs cannot be deleted on Windows. It can be moved, and is deleted a moment later.
fn remove_program(at: &Places) -> Result<(), String> {
    #[cfg(windows)]
    if is_installed() {
        let name = format!("backbone-removed-{}.exe", std::process::id());
        // The folder for temporary files can be on another drive, where a running program cannot go.
        let away = [env::temp_dir().join(&name), at.folder.with_file_name(&name)];
        let mut result = Ok(());
        for away in away {
            result = fs::rename(&at.program, &away);
            if result.is_ok() {
                system::delete_soon(&away);
                break;
            }
        }
        return result.map_err(|e| format!("{}: {e}", paths::display(&at.program)));
    }
    fs::remove_file(&at.program).map_err(|e| held(&at.program, e))
}

/// An older Backbone that answers would go on beside the new one, or lose its program.
fn not_running() -> Result<(), String> {
    match start::runs() {
        true => Err("Backbone is running. Close its window first, and try again".into()),
        false => Ok(()),
    }
}

/// Downloads can be fetched again. Agents are the person's own work and always stay.
const DOWNLOADS: [&str; 6] =
    ["models", "engines", "logs", "tuning.json", "first-answers.json", "image-times.json"];

fn models(options: &Uninstall) -> Result<(), String> {
    let home = paths::home();
    let there: Vec<PathBuf> = DOWNLOADS.iter().map(|n| home.join(n)).filter(|p| p.exists()).collect();
    if there.is_empty() {
        return Ok(());
    }
    let shown = paths::display(&home);
    let size = gib(there.iter().map(|p| bytes(p)).sum());
    // A folder that the person chose may hold a folder "models" of another program.
    if env::var_os("BACKBONE_HOME").is_some_and(|d| !d.is_empty()) {
        say(format_args!("The models and engines, {size}, are still in {shown}."));
        return Ok(());
    }
    let delete = match () {
        () if options.delete_models => true,
        () if options.keep_models => false,
        () => start::yes(&format!(
            "Also delete the downloaded models and engines, {size}? y for yes, Enter keeps them: "
        )),
    };
    if !delete {
        say(format_args!("The models and engines are still in {shown}."));
        return Ok(());
    }
    for path in &there {
        let gone = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
        gone.map_err(|e| format!("{}: {e}", paths::display(path)))?;
    }
    let _ = fs::remove_dir(&home);
    say("The models and engines are deleted.");
    if home.join("agents").exists() {
        say(format_args!("Your agents are still in {shown}."));
    }
    Ok(())
}

fn bytes(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => {
            fs::read_dir(path).into_iter().flatten().flatten().map(|e| bytes(&e.path())).sum()
        }
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

#[cfg(windows)]
mod system {
    use super::Places;
    use std::{
        env, fs,
        os::windows::process::CommandExt,
        path::Path,
        process::{Command, Stdio},
    };
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                IPersistFile,
            },
            UI::Shell::{IShellLinkW, ShellLink},
        },
        core::{HSTRING, Interface, w},
    };
    use windows_registry::CURRENT_USER;

    /// Windows lists the programs in here under "Installed apps".
    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Backbone";

    pub const HOW_TO_REMOVE: &str = "To remove it, use Settings, Apps, Installed apps.";

    pub fn add(to: &Places) -> Result<(), String> {
        shortcut(to)
            .map_err(|e| format!("the entry in the Start menu could not be made: {}", e.message()))?;
        let list = || -> windows_registry::Result<()> {
            let program = to.program.to_string_lossy();
            let key = CURRENT_USER.create(LIST)?;
            key.set_string("DisplayName", "Backbone")?;
            key.set_string("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
            key.set_string("DisplayIcon", &*program)?;
            key.set_string("InstallLocation", &*to.folder.to_string_lossy())?;
            key.set_string("UninstallString", format!("\"{program}\" uninstall"))?;
            key.set_string("QuietUninstallString", format!("\"{program}\" uninstall --keep-models"))?;
            // In KiB.
            key.set_u32("EstimatedSize", fs::metadata(&to.program).map_or(0, |m| (m.len() >> 10) as u32))?;
            key.set_u32("NoModify", 1)?;
            key.set_u32("NoRepair", 1)
        };
        list().map_err(|e| format!("the entry in the list of apps could not be made: {}", e.message()))
    }

    fn shortcut(to: &Places) -> windows::core::Result<()> {
        let home = env::home_dir().unwrap_or_default();
        // SAFETY: plain calls of COM on this thread, with strings that live until they return.
        unsafe {
            // Fails when COM is already there, which is fine.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(to.program.as_path()))?;
            link.SetArguments(w!("start"))?;
            link.SetDescription(w!("AI models on your own computer"))?;
            link.SetWorkingDirectory(&HSTRING::from(home.as_path()))?;
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(to.menu.as_path()), true)
        }
    }

    pub fn remove(at: &Places) -> Result<(), String> {
        let _ = fs::remove_file(&at.menu);
        let _ = CURRENT_USER.remove_tree(LIST);
        Ok(())
    }

    /// Waits until this program has ended.
    pub fn delete_soon(file: &Path) {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let system = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let system = Path::new(&system).join("System32");
        // The name goes through a variable, so that no letter in it means something to cmd.
        let line = "/d /v:on /c for /l %i in (1,1,30) do if exist \"!BACKBONE_OLD!\" (ping -n 2 127.0.0.1 >nul & del /q \"!BACKBONE_OLD!\" 2>nul)";
        let quiet = Stdio::null;
        let _ = Command::new(system.join("cmd.exe"))
            .raw_arg(line)
            .env("BACKBONE_OLD", file)
            .current_dir(system)
            .stdin(quiet())
            .stdout(quiet())
            .stderr(quiet())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::Places;
    use std::{fs, os::unix::fs::symlink, path::Path};

    pub const HOW_TO_REMOVE: &str = "In a terminal it is `backbone`, or ~/.local/bin/backbone where that is not found. \
         To remove it: ~/.local/bin/backbone uninstall";

    pub fn add(to: &Places) -> Result<(), String> {
        let (icon, command) = (to.icon.as_path(), to.command.as_path());
        for file in [icon, command, &to.menu] {
            let folder = file.parent().expect("a file is in a folder");
            fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        // A file of the person's own under this name stays.
        if ours(command, &to.program) || command.symlink_metadata().is_err() {
            let _ = fs::remove_file(command);
            symlink(&to.program, command).map_err(|e| format!("{}: {e}", command.display()))?;
        }
        fs::write(icon, include_str!("web/icon.svg")).map_err(|e| format!("{}: {e}", icon.display()))?;
        fs::write(&to.menu, entry(&to.program, icon)).map_err(|e| format!("{}: {e}", to.menu.display()))
    }

    fn ours(command: &Path, program: &Path) -> bool {
        fs::read_link(command).is_ok_and(|to| to == program)
    }

    /// https://specifications.freedesktop.org/desktop-entry-spec/latest/exec-variables.html
    pub fn entry(program: &Path, icon: &Path) -> String {
        let mut quoted = String::new();
        for c in program.to_string_lossy().chars() {
            match c {
                '"' | '`' | '$' => quoted.extend(["\\\\", &c.to_string()]),
                '\\' => quoted.push_str("\\\\\\\\"),
                '%' => quoted.push_str("%%"),
                c => quoted.push(c),
            }
        }
        format!(
            "[Desktop Entry]\nType=Application\nName=Backbone\nComment=AI models on your own computer\n\
             Exec=\"{quoted}\" start --window\nIcon={}\nTerminal=true\nCategories=Utility;\n",
            icon.display()
        )
    }

    pub fn remove(at: &Places) -> Result<(), String> {
        let _ = fs::remove_file(&at.menu);
        let _ = fs::remove_file(&at.icon);
        if ours(&at.command, &at.program) {
            let _ = fs::remove_file(&at.command);
        }
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    use super::Places;

    pub const HOW_TO_REMOVE: &str = "";

    pub fn add(_: &Places) -> Result<(), String> {
        Ok(())
    }

    pub fn remove(_: &Places) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_menu_entry_survives_odd_folder_names() {
        let text = system::entry(Path::new("/home/a b/100%/$x/backbone"), Path::new("/i.svg"));
        assert!(text.contains("Exec=\"/home/a b/100%%/\\\\$x/backbone\" start --window\n"), "{text}");
    }
}

/// A real installation in folders made for the test. The list of apps belongs to the whole user account,
/// so the processes that install get another place in the registry for it.
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use std::process::{Child, Command, Output, Stdio};
    use windows::{
        Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, RegOverridePredefKey},
        core::HSTRING,
    };
    use windows_registry::CURRENT_USER;

    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Backbone";
    const STEP: &str = "BACKBONE_TEST_INSTALL";

    struct Home {
        dir: PathBuf,
        registry: String,
    }

    impl Home {
        fn new(name: &str) -> Home {
            let id = std::process::id();
            // With what people have in their names.
            let dir =
                env::temp_dir().join(format!("backbone {name} J\u{f6}rg \u{926}\u{947}\u{935} & Co {id}"));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join(r"Roaming\Microsoft\Windows\Start Menu\Programs")).unwrap();
            fs::create_dir_all(dir.join("temp")).unwrap();
            // The menu keeps the long form of a name such as RUNNER~1.
            let long = fs::canonicalize(&dir).unwrap();
            let dir = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\"));
            let registry = format!(r"Software\Backbone test {name} {id}");
            CURRENT_USER.create(&registry).unwrap();
            Home { dir, registry }
        }

        fn folder(&self) -> PathBuf {
            self.dir.join(r"Local\Programs\Backbone")
        }
        fn program(&self) -> PathBuf {
            self.folder().join("backbone.exe")
        }
        fn menu(&self) -> PathBuf {
            self.dir.join(r"Roaming\Microsoft\Windows\Start Menu\Programs\Backbone.lnk")
        }
        fn list(&self, name: &str) -> Option<String> {
            CURRENT_USER.open(format!(r"{}\{LIST}", self.registry)).ok()?.get_string(name).ok()
        }

        /// This test program plays Backbone, and does one step in the folders of the test.
        fn start(&self, program: &Path, step: &str, temp: &str) -> Child {
            Command::new(program)
                .args(["--exact", "install::windows_tests::one_step", "--nocapture"])
                .env(STEP, step)
                .env("BACKBONE_TEST_REGISTRY", &self.registry)
                .env("LOCALAPPDATA", self.dir.join("Local"))
                .env("APPDATA", self.dir.join("Roaming"))
                .env("TMP", self.dir.join(temp))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        }

        fn run(&self, program: &Path, step: &str, temp: &str) -> (bool, String) {
            let Output { status, stdout, stderr } =
                self.start(program, step, temp).wait_with_output().unwrap();
            (status.success(), [stdout, stderr].map(|o| String::from_utf8_lossy(&o).into_owned()).concat())
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.registry);
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// Not a test by itself, see `Home::start`.
    #[test]
    fn one_step() {
        let Ok(step) = env::var(STEP) else { return };
        let registry = CURRENT_USER.create(env::var("BACKBONE_TEST_REGISTRY").unwrap()).unwrap();
        // SAFETY: the key is open, and Windows keeps a handle of its own.
        unsafe { RegOverridePredefKey(HKEY_CURRENT_USER, Some(HKEY(registry.as_raw()))) }.ok().unwrap();
        let at = places().unwrap();
        match step.as_str() {
            "install" => install_to(&at, &env::current_exe().unwrap()).unwrap(),
            "uninstall" => uninstall_from(&at).unwrap(),
            _ => {
                println!("waiting");
                thread::sleep(Duration::from_secs(60));
            }
        }
    }

    /// What must not change: the entries of a Backbone that is installed on this computer.
    fn own() -> (Option<String>, Option<std::time::SystemTime>, Option<std::time::SystemTime>) {
        let at = places().unwrap();
        let changed = |p: &Path| fs::metadata(p).ok()?.modified().ok();
        let list = CURRENT_USER.open(LIST).ok().and_then(|k| k.get_string("InstallLocation").ok());
        (list, changed(&at.menu), changed(&at.program))
    }

    fn contains(file: &Path, text: &Path) -> bool {
        let wide: Vec<u8> = HSTRING::from(text).iter().flat_map(|c| c.to_le_bytes()).collect();
        fs::read(file).unwrap().windows(wide.len()).any(|w| w == wide)
    }

    #[test]
    fn a_newer_version_replaces_an_older_one_and_removes_itself() {
        let before = own();
        let home = Home::new("new");
        let here = env::current_exe().unwrap();
        fs::create_dir_all(home.folder()).unwrap();
        fs::write(home.program(), "an older version").unwrap();
        fs::write(home.folder().join("mine.txt"), "a person's own file").unwrap();
        let old = CURRENT_USER.create(format!(r"{}\{LIST}", home.registry)).unwrap();
        old.set_string("DisplayVersion", "0.0.9").unwrap();

        let (ok, said) = home.run(&here, "install", "temp");
        assert!(ok, "{said}");
        assert_eq!(fs::read(home.program()).unwrap(), fs::read(&here).unwrap());
        assert_eq!(home.list("DisplayVersion").as_deref(), Some(env!("CARGO_PKG_VERSION")));
        let command = format!("\"{}\" uninstall", home.program().display());
        assert_eq!(home.list("UninstallString"), Some(command));
        assert!(contains(&home.menu(), &home.program()), "the entry in the menu names the program");

        // As from the list of apps: the installed program removes itself. The folder for temporary files
        // cannot take it, as when that is on another drive.
        let (ok, said) = home.run(&home.program(), "uninstall", "not there");
        assert!(ok, "{said}");
        assert!(!home.program().exists() && !home.menu().exists());
        assert_eq!(home.list("DisplayVersion"), None);
        assert!(home.folder().join("mine.txt").exists());
        // The moved program goes a moment later.
        let moved = || {
            let all = fs::read_dir(home.dir.join(r"Local\Programs")).unwrap().flatten();
            all.filter(|e| e.file_name().to_string_lossy().starts_with("backbone-removed")).count()
        };
        let start = Instant::now();
        while moved() > 0 {
            assert!(start.elapsed() < Duration::from_secs(30), "the old program stays");
            thread::sleep(Duration::from_millis(200));
        }
        assert_eq!(own(), before, "the real installation was touched");
    }

    #[test]
    fn an_installed_program_that_runs_is_left_whole() {
        let home = Home::new("open");
        let here = env::current_exe().unwrap();
        assert!(home.run(&here, "install", "temp").0);
        let mut open = home.start(&home.program(), "wait", "temp");
        // Its first words come when it runs.
        let _ = io::Read::read(open.stdout.as_mut().unwrap(), &mut [0; 1]);
        let results = ["install", "uninstall"].map(|step| home.run(&here, step, "temp"));
        let left = (home.program().is_file(), home.menu().is_file(), home.list("DisplayVersion").is_some());
        let files = fs::read_dir(home.folder()).unwrap().count();
        open.kill().unwrap();
        open.wait().unwrap();
        for (ok, said) in results {
            assert!(!ok && said.contains("Close all its windows"), "{said}");
        }
        assert_eq!((left, files), ((true, true, true), 1));
        assert!(home.run(&here, "install", "temp").0, "it works once the program is closed");
    }
}
