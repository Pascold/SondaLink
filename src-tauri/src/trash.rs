//! The trash of the system. Deleted files of this computer go there, so a
//! mistake can be undone.

use std::path::PathBuf;

/// Moves `paths` to the trash. `owner` is the window for questions of the
/// system, as a number. What could not be moved is still where it was.
#[cfg(windows)]
pub fn put(paths: Vec<PathBuf>, owner: isize) -> Result<(), String> {
    // The shell wants a thread of its own kind.
    std::thread::spawn(move || shell::recycle(&paths, owner))
        .join()
        .map_err(|_| "the thread ended".to_owned())?
        .map_err(|error| error.message())
}

#[cfg(windows)]
mod shell {
    use std::path::PathBuf;

    use windows::core::{Result, HSTRING};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
        COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
        FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING,
    };

    /// Ends the use of COM on this thread, after everything made with it.
    struct Com;

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: only made after COM was started on this thread.
            unsafe { CoUninitialize() }
        }
    }

    pub fn recycle(paths: &[PathBuf], owner: isize) -> Result<()> {
        // SAFETY: calls of the shell as its documentation describes them,
        // on a thread that starts COM first and ends it last.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            let _com = Com;
            let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            operation.SetOwnerWindow(HWND(owner as *mut _))?;
            // The user said yes already. But some places have no trash,
            // and there Windows must ask before it deletes for good.
            operation.SetOperationFlags(
                FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE,
            )?;
            for path in paths {
                let path = HSTRING::from(path.as_os_str());
                // One that is gone must not keep the others.
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&path, None) {
                    operation.DeleteItem(&item, None)?;
                }
            }
            operation.PerformOperations()
        }
    }
}

#[cfg(target_os = "macos")]
pub fn put(paths: Vec<PathBuf>, _owner: isize) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let mut result = Ok(());
    for path in paths {
        let Some(path) = path.to_str() else {
            result = Err("the name is no text".to_owned());
            continue;
        };
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let files = NSFileManager::defaultManager();
        if let Err(error) = files.trashItemAtURL_resultingItemURL_error(&url, None) {
            result = Err(error.localizedDescription().to_string());
        }
    }
    result
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn put(paths: Vec<PathBuf>, _owner: isize) -> Result<(), String> {
    use gio::prelude::FileExt as _;
    let mut result = Ok(());
    for path in paths {
        if let Err(error) = gio::File::for_path(path).trash(gio::Cancellable::NONE) {
            result = Err(error.message().to_owned());
        }
    }
    result
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "puts a file into the trash of the user"]
    fn files_leave_their_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sondalink-test.txt");
        std::fs::write(&file, "x").unwrap();
        put(vec![dir.path().join("gone"), file.clone()], 0).unwrap();
        assert!(!file.exists());
    }
}
