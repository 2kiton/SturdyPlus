//! Entry point: the first code that runs when Sturdy+ starts.
//!
//! This file stays small on purpose. The real work lives in three folders:
//! - `logic/`: the rules (timer, pet behaviour, settings), shared by every
//!   system. No macOS or Windows code.
//! - `mac/`: everything the user sees on a Mac, plus anything that talks to
//!   macOS. Only built on macOS.
//! - `win/`: the same for Windows. Only built on Windows, and still being
//!   written.

// Until the Windows side uses the rules, most of them look unused there.
// Remove this once the Windows port is finished.
#![cfg_attr(windows, allow(dead_code))]
// On Windows, the finished app opens no black console window alongside it.
// Development builds keep it, so messages from `eprintln!` can be seen.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod logic;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(target_os = "macos")]
    mac::app::run();
    #[cfg(windows)]
    win::run();
}
