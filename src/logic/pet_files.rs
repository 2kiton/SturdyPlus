//! The rules for the user's own pet pictures, shared by the Mac and
//! Windows: which files can be chosen, copying one into the app's folder,
//! and tidying up old copies.
//!
//! A chosen picture is copied, so it keeps working if the original is
//! moved or deleted. The settings remember the copy's name. Checking that
//! the picture can actually be shown is left to each system's own
//! `pet_image.rs`, which passes that check in.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The kinds of picture that can be chosen, by file extension.
pub const FILE_TYPES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

/// Bigger files are refused. Even this is far more than a 96-point pet needs.
pub const MAX_FILE_SIZE: u64 = 20 * 1024 * 1024;

/// Pictures this many pixels across or fewer count as pixel art: they are
/// enlarged with sharp square pixels instead of smoothly.
pub const PIXEL_ART_SIZE: u32 = 128;

/// The start of the name of every picture copied into the app's folder.
const COPY_PREFIX: &str = "pet-";

/// Whether a file's name says it is one of the kinds of picture allowed.
// The Mac checks this while a file is dragged over the picture box, to refuse
// other files there and then. Windows only learns of a file once it is
// dropped, and `import` explains then if it isn't a picture.
#[cfg_attr(windows, allow(dead_code))]
pub fn is_picture_file(path: &Path) -> bool {
    picture_type(path).is_some()
}

/// A file's extension in lower case, if it is one of `FILE_TYPES`.
fn picture_type(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| FILE_TYPES.contains(&extension.as_str()))
}

/// Where the settings' picture is: `name` inside `folder`. Only a plain
/// file name is accepted, never a path to another folder, in case the
/// settings file was edited by hand.
pub fn stored_picture(folder: &Path, name: &str) -> Option<PathBuf> {
    let is_plain_name = Path::new(name).file_name() == Some(name.as_ref());
    is_plain_name.then(|| folder.join(name))
}

/// Why a chosen picture can't be used.
#[derive(Debug)]
pub enum ImportError {
    NotAPicture,
    TooBig,
    Unreadable(io::Error),
    CantSave(io::Error),
}

impl ImportError {
    /// A sentence for the user.
    pub fn explain(&self) -> String {
        match self {
            Self::NotAPicture => "It needs to be a PNG, JPEG, WebP or GIF picture.".to_owned(),
            Self::TooBig => format!(
                "It's bigger than {} MB. Try a smaller copy.",
                MAX_FILE_SIZE / 1024 / 1024
            ),
            Self::Unreadable(error) => format!("The file couldn't be read: {error}."),
            Self::CantSave(error) => format!("It couldn't be copied into Sturdy+: {error}."),
        }
    }
}

/// Copies the picture at `source` into `folder` after checking it, and
/// returns the copy's name, for the settings.
///
/// `can_show` says whether the file's contents are a picture the system can
/// show. `now_millis` is the time, which makes each copy's name new, so the
/// app notices the change even if the new picture is the same type as the
/// old one.
pub fn import(
    source: &Path,
    folder: &Path,
    now_millis: u128,
    can_show: impl FnOnce(&[u8]) -> bool,
) -> Result<String, ImportError> {
    let extension = picture_type(source).ok_or(ImportError::NotAPicture)?;
    let size = fs::metadata(source).map_err(ImportError::Unreadable)?.len();
    if size > MAX_FILE_SIZE {
        return Err(ImportError::TooBig);
    }
    let bytes = fs::read(source).map_err(ImportError::Unreadable)?;
    if !can_show(&bytes) {
        return Err(ImportError::NotAPicture);
    }
    let name = format!("{COPY_PREFIX}{now_millis}.{extension}");
    // Written under a temporary name first, so a half-written copy is
    // never used.
    let temporary = folder.join(format!("{name}.tmp"));
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&temporary, &bytes))
        .and_then(|()| fs::rename(&temporary, folder.join(&name)))
        .map_err(ImportError::CantSave)?;
    Ok(name)
}

/// Deletes the copied pictures in `folder` that are no longer used, apart
/// from `keep`.
pub fn remove_unused(folder: &Path, keep: Option<&str>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with(COPY_PREFIX) && Some(name) != keep {
            let _ = fs::remove_file(entry.path());
        }
    }
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::storage::TestFolder;

    #[test]
    fn only_pictures_are_accepted_by_name() {
        assert!(is_picture_file(Path::new("cat.GIF")));
        assert!(is_picture_file(Path::new(r"C:\Users\me\dog.jpeg")));
        assert!(!is_picture_file(Path::new("notes.txt")));
        assert!(!is_picture_file(Path::new("png")));
    }

    #[test]
    fn stored_pictures_must_be_plain_names() {
        let folder = Path::new("data");
        assert_eq!(stored_picture(folder, "pet-1.png"), Some(folder.join("pet-1.png")));
        assert_eq!(stored_picture(folder, "../secret.png"), None);
        assert_eq!(stored_picture(folder, "sub/pet.png"), None);
        assert_eq!(stored_picture(folder, ""), None);
    }

    #[test]
    fn importing_copies_the_picture_under_a_new_name() {
        let test = TestFolder::new("pet-import");
        let source = test.0.join("My Cat.PNG");
        fs::write(&source, b"picture").unwrap();
        let data = test.0.join("data");

        let name = import(&source, &data, 42, |bytes| bytes == b"picture").unwrap();
        assert_eq!(name, "pet-42.png");
        assert_eq!(fs::read(data.join(&name)).unwrap(), b"picture");
        // No temporary file is left behind.
        assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
    }

    #[test]
    fn files_that_are_not_pictures_are_refused() {
        let test = TestFolder::new("pet-refuse");
        let data = test.0.join("data");
        let text = test.0.join("notes.txt");
        fs::write(&text, b"hello").unwrap();
        assert!(matches!(
            import(&text, &data, 1, |_| true),
            Err(ImportError::NotAPicture)
        ));
        // Named like a picture, but the system can't show it.
        let fake = test.0.join("fake.png");
        fs::write(&fake, b"hello").unwrap();
        assert!(matches!(
            import(&fake, &data, 1, |_| false),
            Err(ImportError::NotAPicture)
        ));
        assert!(matches!(
            import(&test.0.join("missing.png"), &data, 1, |_| true),
            Err(ImportError::Unreadable(_))
        ));
        assert!(!data.exists());
    }

    #[test]
    fn only_old_copies_are_removed() {
        let test = TestFolder::new("pet-tidy");
        for name in ["pet-1.png", "pet-2.gif", "settings.json"] {
            fs::write(test.0.join(name), b"x").unwrap();
        }
        remove_unused(&test.0, Some("pet-2.gif"));
        assert!(!test.0.join("pet-1.png").exists());
        assert!(test.0.join("pet-2.gif").exists());
        assert!(test.0.join("settings.json").exists());
        remove_unused(&test.0, None);
        assert!(!test.0.join("pet-2.gif").exists());
    }
}
