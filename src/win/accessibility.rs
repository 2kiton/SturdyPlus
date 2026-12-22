//! Tells screen readers, such as Narrator, what our self-drawn controls are.
//!
//! Windows can't tell what a control we draw ourselves looks like, so it
//! reports each one as a plain "pane". Microsoft's fix is "Dynamic
//! Annotation": the app tells Windows each control's role (button, text,
//! progress bar), and its value where it has one.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::Win32::UI::Accessibility::{
    CLSID_AccPropServices, IAccPropServices, PROPID_ACC_ROLE, PROPID_ACC_VALUE,
    ROLE_SYSTEM_PROGRESSBAR, ROLE_SYSTEM_PUSHBUTTON, ROLE_SYSTEM_STATICTEXT,
};
use windows::Win32::UI::WindowsAndMessaging::{CHILDID_SELF, OBJID_CLIENT};
use windows::core::HSTRING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Text,
    ProgressBar,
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
    let Some(service) = service() else {
        return;
    };
    let number = match role {
        Role::Button => ROLE_SYSTEM_PUSHBUTTON,
        Role::Text => ROLE_SYSTEM_STATICTEXT,
        Role::ProgressBar => ROLE_SYSTEM_PROGRESSBAR,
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
            PROPID_ACC_ROLE,
            &value,
        )
    };
}

/// Sets the value a screen reader reads out, such as "40%" for a progress
/// bar.
pub fn set_value(control: HWND, text: &str) {
    let Some(service) = service() else {
        return;
    };
    // SAFETY: `control` is one of our own windows.
    let _ = unsafe {
        service.SetHwndPropStr(
            control,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            PROPID_ACC_VALUE,
            &HSTRING::from(text),
        )
    };
}
