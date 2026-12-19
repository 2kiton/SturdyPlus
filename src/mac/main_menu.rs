//! The menus at the top left of the screen, next to the Apple logo.
//!
//! macOS doesn't provide these automatically. Without them, standard
//! shortcuts such as Cmd+Q (quit) and Cmd+W (close window) do nothing.
//!
//! This is not the countdown on the right of the menu bar; that is in
//! `menu_bar.rs`.

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{NSString, ns_string};

/// Builds the menus and attaches them to the app.
pub fn install(app: &NSApplication, mtm: MainThreadMarker) {
    let menu_bar = NSMenu::new(mtm);

    // The first menu is always the app's own menu.
    let app_menu = add_menu(&menu_bar, "Sturdy+", mtm);
    // These two are ours, not built in. Without a target, macOS passes them
    // along until they reach `app.rs`, which has both methods.
    add_item(&app_menu, "Stats…", sel!(showStats:), "", mtm);
    add_item(&app_menu, "Settings…", sel!(showSettings:), ",", mtm);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_item(&app_menu, "Hide Sturdy+", sel!(hide:), "h", mtm);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_item(&app_menu, "Quit Sturdy+", sel!(terminate:), "q", mtm);

    let window_menu = add_menu(&menu_bar, "Window", mtm);
    add_item(&window_menu, "Close", sel!(performClose:), "w", mtm);
    add_item(
        &window_menu,
        "Minimise",
        sel!(performMiniaturize:),
        "m",
        mtm,
    );

    app.setMainMenu(Some(&menu_bar));
}

/// Adds an empty drop-down menu to the menu bar.
fn add_menu(menu_bar: &NSMenu, title: &str, mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    let holder = NSMenuItem::new(mtm);
    holder.setSubmenu(Some(&menu));
    menu_bar.addItem(&holder);
    menu
}

/// Adds one command to a menu. `key` is the shortcut, used with Cmd, or empty
/// for none.
///
/// `action` is the name of a command. No target is set, so macOS passes it to
/// whichever window or app can handle it.
fn add_item(menu: &NSMenu, title: &str, action: Sel, key: &str, mtm: MainThreadMarker) {
    // SAFETY: every action used above is a standard command, or one in
    // `app.rs`, and accepts the menu item as its sender.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            ns_string!(""),
        )
    };
    item.setKeyEquivalent(&NSString::from_str(key));
    menu.addItem(&item);
}
