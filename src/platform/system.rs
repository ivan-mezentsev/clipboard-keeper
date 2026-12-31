use dispatch2::{DispatchQueue, DispatchTime};
use objc2_app_kit::{NSPasteboard, NSWorkspace};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGPreflightPostEventAccess, CGRequestPostEventAccess,
};
use objc2_foundation::{NSURL, ns_string};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use std::time::Duration;

/// Query the permission used by CGEvent::post, without requesting access.
pub fn can_paste() -> bool {
    CGPreflightPostEventAccess()
}

/// An explicit click requests the same permission we check before posting
/// events. Settings also lets the user change a previously denied decision.
pub fn open_accessibility() {
    CGRequestPostEventAccess();
    if let Some(url) = NSURL::URLWithString(ns_string!(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
    )) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

pub fn login_status() -> SMAppServiceStatus {
    // SAFETY: SMAppService.mainApp is available from macOS 13.
    unsafe { SMAppService::mainAppService().status() }
}

pub fn set_login(enabled: bool) -> Result<(), String> {
    // SAFETY: Only change registration of our own signed application bundle.
    unsafe {
        let service = SMAppService::mainAppService();
        let result = if enabled {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        };
        if enabled && service.status() == SMAppServiceStatus::RequiresApproval {
            SMAppService::openSystemSettingsLoginItems();
            return Ok(());
        }
        result.map_err(|error| error.localizedDescription().to_string())
    }
}

pub fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

/// The non-activating panel returns key status on orderOut. If the user changes
/// app or copies something else during the delay, don't paste into the new target.
pub fn paste_after_hide(target: i32, change: isize, delay: f64) {
    let when = DispatchTime::try_from(Duration::from_secs_f64(delay)).expect("valid delay");
    let _ = DispatchQueue::main().after(when, move || {
        if frontmost_pid() != Some(target)
            || super::clipboard::change_count(&NSPasteboard::generalPasteboard()) != Some(change)
            || !can_paste()
        {
            return;
        }
        paste_events(|event| CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event)));
    });
}

fn paste_events(mut send: impl FnMut(&CGEvent)) {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    // ANSI V is a physical key code, independent of the current input language.
    let Some(down) = CGEvent::new_keyboard_event(source.as_deref(), 9, true) else {
        return;
    };
    let Some(up) = CGEvent::new_keyboard_event(source.as_deref(), 9, false) else {
        return;
    };
    for event in [&down, &up] {
        CGEvent::set_flags(Some(event), CGEventFlags::MaskCommand);
        send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::{CGEventField, CGEventType};

    #[test]
    fn paste_uses_physical_v_and_only_the_command_modifier() {
        let mut events = Vec::new();
        // Inspect both events before the system posting boundary.
        paste_events(|event| {
            let event = Some(event);
            events.push(CGEvent::r#type(event));
            assert_eq!(
                CGEvent::integer_value_field(event, CGEventField::KeyboardEventKeycode),
                9
            );
            assert_eq!(CGEvent::flags(event), CGEventFlags::MaskCommand);
        });
        assert_eq!(events, [CGEventType::KeyDown, CGEventType::KeyUp]);
    }
}
