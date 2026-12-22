//! Tells screen readers, such as Narrator, what our self-drawn controls are.
//!
//! Windows can't tell what a control we draw ourselves looks like, so it
//! reports each one as a plain "pane". Microsoft's fix is "Dynamic
//! Annotation": the app tells Windows each control's role (button, text,
//! progress bar, switch), and its name, value or state where needed.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::Win32::UI::Accessibility::{
    CLSID_AccPropServices, IAccPropServices, PROPID_ACC_DESCRIPTION, PROPID_ACC_NAME,
    PROPID_ACC_ROLE, PROPID_ACC_STATE, PROPID_ACC_VALUE, ROLE_SYSTEM_BUTTONMENU,
    ROLE_SYSTEM_CHECKBUTTON, ROLE_SYSTEM_PROGRESSBAR, ROLE_SYSTEM_PUSHBUTTON,
    ROLE_SYSTEM_STATICTEXT,
};
use windows::Win32::UI::Controls::STATE_SYSTEM_FOCUSABLE;
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, OBJID_CLIENT, SPI_GETCLIENTAREAANIMATION, STATE_SYSTEM_CHECKED,
    STATE_SYSTEM_FOCUSED, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, GUID, HSTRING};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Text,
    ProgressBar,
    /// An on/off switch. Windows calls it a check box; its state says
    /// whether it is on (see `set_switch_state`).
    Switch,
    /// A button that opens a menu of choices. Its value is the one chosen.
    MenuButton,
}

/// Windows' service for annotating controls. Needs COM, which `app.rs`
/// starts.
fn service() -> Option<IAccPropServices> {
    // SAFETY: a plain call that creates an object.
    unsafe { CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER) }
        .inspect_err(|error| eprintln!("Screen readers can't be told about controls: {error}"))
        .ok()
}

/// Says what kind of control `control` is.
pub fn set_role(control: HWND, role: Role) {
    let number = match role {
        Role::Button => ROLE_SYSTEM_PUSHBUTTON,
        Role::Text => ROLE_SYSTEM_STATICTEXT,
        Role::ProgressBar => ROLE_SYSTEM_PROGRESSBAR,
        Role::Switch => ROLE_SYSTEM_CHECKBUTTON,
        Role::MenuButton => ROLE_SYSTEM_BUTTONMENU,
    };
    set_number_property(control, PROPID_ACC_ROLE, number);
}

/// Says whether a switch is on, and whether it has keyboard focus.
///
/// This replaces the state Windows works out by itself, so it includes
/// everything a screen reader needs: that it can take focus, whether it
/// has, and whether it is on ("checked").
pub fn set_switch_state(control: HWND, on: bool, focused: bool) {
    let mut state = STATE_SYSTEM_FOCUSABLE.0;
    if on {
        state |= STATE_SYSTEM_CHECKED;
    }
    if focused {
        state |= STATE_SYSTEM_FOCUSED;
    }
    set_number_property(control, PROPID_ACC_STATE, state);
}

fn set_number_property(control: HWND, property: GUID, number: u32) {
    let Some(service) = service() else {
        return;
    };
    // A VARIANT is COM's box that can hold any kind of value. This one holds
    // a whole number ("I4": a 4-byte integer).
    let value = VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                Anonymous: VARIANT_0_0_0 {
                    lVal: number as i32,
                },
                ..Default::default()
            }),
        },
    };
    // SAFETY: `control` is one of our own windows, and `value` is valid.
    // "Client" and "self" mean the control as a whole.
    let _ = unsafe {
        service.SetHwndProp(
            control,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            property,
            &value,
        )
    };
}

/// Whether the user turned animations off, in Settings > Accessibility >
/// Visual effects > "Animation effects". Windows' version of macOS's
/// "Reduce motion".
pub fn reduce_motion() -> bool {
    let mut animate = BOOL(1);
    // SAFETY: `animate` is the kind of value this setting writes.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animate).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    result.is_ok() && !animate.as_bool()
}

/// Sets the value a screen reader reads out, such as "40%" for a progress
/// bar.
pub fn set_value(control: HWND, text: &str) {
    set_text_property(control, PROPID_ACC_VALUE, Some(text));
}

/// Sets what a screen reader calls a control, when it isn't the control's
/// own text, such as "Focus, minutes" for a box that holds a number.
pub fn set_name(control: HWND, text: &str) {
    set_text_property(control, PROPID_ACC_NAME, Some(text));
}

/// Sets the extra explanation a screen reader reads after a control's name,
/// such as why a button is greyed out. `None` removes it.
pub fn set_description(control: HWND, text: Option<&str>) {
    set_text_property(control, PROPID_ACC_DESCRIPTION, text);
}

fn set_text_property(control: HWND, property: GUID, text: Option<&str>) {
    let Some(service) = service() else {
        return;
    };
    // SAFETY: `control` is one of our own windows.
    let _ = unsafe {
        match text {
            Some(text) => service.SetHwndPropStr(
                control,
                OBJID_CLIENT.0 as u32,
                CHILDID_SELF,
                property,
                &HSTRING::from(text),
            ),
            None => service.ClearHwndProps(
                control,
                OBJID_CLIENT.0 as u32,
                CHILDID_SELF,
                &[property],
            ),
        }
    };
}
