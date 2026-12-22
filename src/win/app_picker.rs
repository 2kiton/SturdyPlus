//! Finding apps to add to the list the pet chases: the ones open now, or a
//! program file the user picks (with `dialogs.rs`). The Windows twin of
//! `mac/app_picker.rs`.
//!
//! An app is known by its program's file name, such as "Discord.exe". Its
//! name for people, such as "Discord", comes from the description stored
//! inside the program file, which is also what Task Manager shows.

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::{HSTRING, w};

use crate::win::app_watch;
use crate::win::dialogs::{self, FileChoice, show_problem};

/// An app that could be added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Its name for people, such as "Discord".
    pub name: String,
    /// Its program's file name, such as "Discord.exe".
    pub program: String,
}

impl Candidate {
    /// The app a program file is, or `None` if `path` has no file name.
    fn of(path: &Path) -> Option<Self> {
        let program = path.file_name()?.to_string_lossy().into_owned();
        Some(Self {
            name: display_name(path),
            program,
        })
    }
}

/// The apps with a window open, by name, leaving out any `skip` says to (by
/// program file name), such as those listed already.
pub fn open_apps(skip: impl Fn(&str) -> bool) -> Vec<Candidate> {
    let mut apps: Vec<Candidate> = app_watch::programs_with_windows()
        .iter()
        .filter_map(|path| Candidate::of(path))
        .filter(|app| !skip(&app.program))
        .collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

/// Asks the user to pick a program file. `None` if they cancel, or if what
/// they picked isn't a program, which is explained to them.
///
/// Picking a shortcut, such as one in the Start menu, gives the program it
/// opens.
pub fn choose_program(owner: HWND) -> Option<Candidate> {
    let choice = FileChoice {
        title: "Choose an app for the pet to chase",
        button: "Add",
        kind: "Programs",
        extensions: &["exe"],
    };
    let path = dialogs::choose_file(owner, &choice)?;
    let is_program = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    if !is_program {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        show_problem(
            owner,
            &format!("{name} isn't a program"),
            "Choose an app's program file, whose name ends in \".exe\".",
        );
        return None;
    }
    Candidate::of(&path)
}

/// A program's name for people: the description inside its file, or else
/// its file name without ".exe".
fn display_name(path: &Path) -> String {
    description(path)
        .filter(|name| !name.trim().is_empty())
        .map(|name| name.trim().to_owned())
        .or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// The "file description" stored in a program file, if it has one.
fn description(path: &Path) -> Option<String> {
    let path = HSTRING::from(path.as_os_str());
    // SAFETY: `data` has the size Windows asked for, and is kept alive while
    // the answers, which point into it, are read.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;

        // The file says which language and character set its text is in.
        // Each language is two numbers.
        let mut languages = std::ptr::null_mut();
        let mut length = 0;
        let found = VerQueryValueW(
            data.as_ptr().cast(),
            w!("\\VarFileInfo\\Translation"),
            &mut languages,
            &mut length,
        );
        let mut keys = Vec::new();
        if found.as_bool() && length >= 4 {
            let pair = languages.cast::<u16>();
            keys.push(format!("{:04x}{:04x}", *pair, *pair.add(1)));
        }
        // US English in Unicode, which most programs use, in case the file
        // doesn't say.
        keys.push("040904b0".to_owned());

        keys.iter().find_map(|key| {
            let query = HSTRING::from(format!("\\StringFileInfo\\{key}\\FileDescription"));
            let mut text = std::ptr::null_mut();
            let mut length = 0;
            let found = VerQueryValueW(data.as_ptr().cast(), &query, &mut text, &mut length);
            if !found.as_bool() || length == 0 {
                return None;
            }
            // `length` counts the characters, including the zero at the end.
            let text = std::slice::from_raw_parts(text.cast::<u16>(), length as usize);
            let text = text.split(|&c| c == 0).next().unwrap_or_default();
            Some(String::from_utf16_lossy(text))
        })
    }
}
