//! Shows a copy of a file of a server in a program. Its name comes from
//! the server, so the system must not decide what to do with it: it would
//! run scripts and programs.

use std::path::Path;
use std::process::{Command, Stdio};

use sondalink_core::edit::is_document;

/// Shows `file`; blocks until its program was started. `editor` is the one
/// the user chose for texts, empty for the one of the system.
pub fn show(file: &Path, editor: &str) -> Result<(), String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    if is_document(&name) {
        return tauri_plugin_opener::open_path(file, None::<&str>)
            .map_err(|error| error.to_string());
    }
    if editor.is_empty() {
        return system::edit(file);
    }
    start(system::program(editor).arg(file)).map_err(|error| format!("{editor}: {error}"))
}

fn start(command: &mut Command) -> std::io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Someone has to take note of its end.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(windows)]
mod system {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use windows::core::{w, PWSTR};
    use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE};

    pub fn program(editor: &str) -> Command {
        Command::new(editor)
    }

    /// The program for text files, or the one every Windows has.
    pub fn edit(file: &Path) -> Result<(), String> {
        if let Some(editor) = text_editor() {
            match super::start(Command::new(&editor).arg(file)) {
                Ok(()) => return Ok(()),
                // Programs of the store do not start this way.
                Err(error) => tracing::info!("{}: {error}", editor.display()),
            }
        }
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let notepad = Path::new(&windows).join("System32").join("notepad.exe");
        super::start(Command::new(&notepad).arg(file))
            .map_err(|error| format!("{}: {error}", notepad.display()))
    }

    pub fn text_editor() -> Option<PathBuf> {
        let mut path = [0_u16; 1024];
        let mut length = u32::try_from(path.len()).ok()?;
        // SAFETY: the buffer is as long as `length` says and outlives the
        // call.
        let found = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_EXECUTABLE,
                w!(".txt"),
                w!("open"),
                Some(PWSTR(path.as_mut_ptr())),
                &raw mut length,
            )
        };
        found.ok().ok()?;
        let end = path.iter().position(|unit| *unit == 0)?;
        let path = PathBuf::from(String::from_utf16(path.get(..end)?).ok()?);
        let name = path.file_name()?.to_ascii_lowercase();
        // Windows asks for a program with this one if none is chosen.
        (path.is_absolute() && name != "openwith.exe").then_some(path)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::path::Path;
    use std::process::Command;

    /// Programs are folders here, which `open` starts.
    pub fn program(editor: &str) -> Command {
        let mut command = Command::new("/usr/bin/open");
        command.args(["-a", editor]);
        command
    }

    /// `-t` is the program for text files.
    pub fn edit(file: &Path) -> Result<(), String> {
        super::start(Command::new("/usr/bin/open").arg("-t").arg(file))
            .map_err(|error| error.to_string())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use std::path::Path;
    use std::process::Command;

    use gio::prelude::AppInfoExt as _;

    pub fn program(editor: &str) -> Command {
        Command::new(editor)
    }

    /// The program for text files.
    pub fn edit(file: &Path) -> Result<(), String> {
        let editor = gio::AppInfo::default_for_type("text/plain", false)
            .ok_or("no program is set for text files (text/plain)")?;
        editor
            .launch(&[gio::File::for_path(file)], gio::AppLaunchContext::NONE)
            .map_err(|error| error.message().to_owned())
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn the_editor_of_the_system_is_a_program() {
        // Nothing is set on some computers; then it is the usual one.
        if let Some(editor) = super::system::text_editor() {
            assert!(editor
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe")));
        }
    }
}
