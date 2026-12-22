//! Windows' own small windows the Settings window opens: the one for
//! choosing a file, and a message explaining a problem. Used for adding
//! apps (`app_picker.rs`) and choosing the pet's picture
//! (`settings_window.rs`).

use std::path::PathBuf;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
use windows::core::{HSTRING, PCWSTR, w};

/// What the file window offers.
pub struct FileChoice<'a> {
    /// Its title, such as "Choose a picture for the pet".
    pub title: &'a str,
    /// The words on its button that picks the file.
    pub button: &'a str,
    /// The kind of file, as shown in its menu of file types: "Pictures".
    pub kind: &'a str,
    /// The file extensions shown, without dots: "png", "gif".
    pub extensions: &'a [&'a str],
}

/// Opens Windows' file window in front of `owner`. Returns the file
/// picked, or `None` if the user cancels.
///
/// Only real files can be picked, not things such as Store apps that have
/// no file. Picking a shortcut gives the file it leads to.
pub fn choose_file(owner: HWND, choice: &FileChoice) -> Option<PathBuf> {
    // "*.png;*.gif", the form Windows wants.
    let spec: Vec<String> = choice
        .extensions
        .iter()
        .map(|extension| format!("*.{extension}"))
        .collect();
    let (kind, spec) = (HSTRING::from(choice.kind), HSTRING::from(spec.join(";")));
    let types = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(kind.as_ptr()),
        pszSpec: PCWSTR(spec.as_ptr()),
    }];
    // SAFETY: plain calls on Windows' own file window, which stays open
    // until the user is done. `kind` and `spec` outlive it. The path it
    // gives back is freed with `CoTaskMemFree`, as Windows requires.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetFileTypes(&types).ok()?;
        let options = dialog.GetOptions().unwrap_or_default();
        let _ = dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST);
        let _ = dialog.SetTitle(&HSTRING::from(choice.title));
        let _ = dialog.SetOkButtonLabel(&HSTRING::from(choice.button));
        // Fails if the user cancels.
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0 as *const _));
        Some(PathBuf::from(text.ok()?))
    }
}

/// Explains why something didn't work, in a small message box in front of
/// `owner`.
pub fn show_problem(owner: HWND, title: &str, details: &str) {
    let text = HSTRING::from(format!("{title}\n\n{details}"));
    // SAFETY: a plain call. It returns once the user closes the message.
    unsafe {
        MessageBoxW(Some(owner), &text, w!("Sturdy+"), MB_OK | MB_ICONINFORMATION);
    }
}
