//! Which microphone a capture asks Windows for, and which identifier is the one to store.
//!
//! A microphone has two identifiers: its stable ID (Windows 11 24H2 and later) and its endpoint ID. Sorello stores
//! one opaque string, the one the list gives out (`InputDevice::id`), but a choice stored earlier may hold the
//! other. A chosen microphone is used whenever it can be opened, whatever the state of the list.

use sorello_win_capture::{
    IfAbsent, InputDevice, OpenPlan, choose_device, open_plan, upgraded_choice,
};

fn device(id: &str, endpoint_id: &str, name: &str, is_default: bool) -> InputDevice {
    InputDevice {
        id: id.to_owned(),
        endpoint_id: endpoint_id.to_owned(),
        name: name.to_owned(),
        is_default,
    }
}

/// A webcam (the default) and a USB microphone, both on Windows 11 24H2, where each has a stable ID.
fn after_the_upgrade() -> [InputDevice; 2] {
    [
        device("stable-webcam", "{0.0.1.00000000}.{webcam}", "Webcam", true),
        device("stable-usb", "{0.0.1.00000000}.{usb}", "USB Mic", false),
    ]
}

#[test]
fn a_microphone_chosen_before_the_stable_id_existed_still_opens_after_the_upgrade() {
    // Chosen on 23H2, where the list gave out the endpoint ID; the list now gives out the stable ID.
    let devices = after_the_upgrade();
    let stored = "{0.0.1.00000000}.{usb}";
    assert_eq!(choose_device(&devices, Some(stored)), Some(&devices[1]));
    assert_eq!(
        open_plan(&devices, Some(stored)),
        OpenPlan::Find {
            id: "stable-usb",
            if_absent: IfAbsent::Fail
        }
    );
    // The composition is told the identifier to store instead, so the choice survives the next driver update.
    assert_eq!(upgraded_choice(&devices, stored), Some("stable-usb"));
}

#[test]
fn a_choice_stored_as_the_identifier_the_list_gives_out_needs_no_update() {
    let devices = after_the_upgrade();
    assert_eq!(upgraded_choice(&devices, "stable-usb"), None);
    assert_eq!(
        open_plan(&devices, Some("stable-usb")),
        OpenPlan::Find {
            id: "stable-usb",
            if_absent: IfAbsent::Fail
        }
    );
    // An endpoint without a stable ID gives out its endpoint ID, which is then both identifiers.
    let older = [device(
        "{0.0.1.00000000}.{usb}",
        "{0.0.1.00000000}.{usb}",
        "USB Mic",
        true,
    )];
    assert_eq!(upgraded_choice(&older, "{0.0.1.00000000}.{usb}"), None);
}

#[test]
fn a_choice_that_names_nothing_listed_has_no_update() {
    assert_eq!(upgraded_choice(&after_the_upgrade(), "unplugged"), None);
    assert_eq!(upgraded_choice(&[], "stable-usb"), None);
}

#[test]
fn the_identifier_the_list_gives_out_is_matched_before_an_endpoint_id() {
    // Opaque strings could coincide; the identifier Sorello itself gave out wins.
    let devices = [
        device("same", "{0.0.1.00000000}.{a}", "A", false),
        device("stable-b", "same", "B", true),
    ];
    assert_eq!(choose_device(&devices, Some("same")), Some(&devices[0]));
    assert_eq!(upgraded_choice(&devices, "same"), None);
}

#[test]
fn both_identifiers_are_compared_exactly() {
    let devices = after_the_upgrade();
    for near_miss in [
        "{0.0.1.00000000}.{USB}",
        "{0.0.1.00000000}.{usb} ",
        "Stable-usb",
    ] {
        assert_eq!(choose_device(&devices, Some(near_miss)), Some(&devices[0]));
        assert_eq!(upgraded_choice(&devices, near_miss), None);
    }
}

#[test]
fn a_chosen_microphone_missing_from_the_list_is_asked_for_directly_and_otherwise_gives_way_to_the_default()
 {
    // An entry Windows could not read while listing is missing although the device is there; so is any
    // identifier the list does not show. Windows is asked for it, and only if it cannot be found active does the
    // default take its place.
    let devices = after_the_upgrade();
    assert_eq!(
        open_plan(&devices, Some("unlisted")),
        OpenPlan::Find {
            id: "unlisted",
            if_absent: IfAbsent::UseDefault
        }
    );
}

#[test]
fn an_unreadable_list_still_opens_the_chosen_microphone() {
    // The shell treats a list it could not read as an empty one.
    assert_eq!(
        open_plan(&[], Some("{0.0.1.00000000}.{usb}")),
        OpenPlan::Find {
            id: "{0.0.1.00000000}.{usb}",
            if_absent: IfAbsent::UseDefault
        }
    );
}

#[test]
fn without_a_choice_the_listed_default_opens_and_otherwise_windows_is_asked_for_its_default() {
    let devices = after_the_upgrade();
    assert_eq!(
        open_plan(&devices, None),
        OpenPlan::Find {
            id: "stable-webcam",
            if_absent: IfAbsent::Fail
        }
    );
    let no_default = [device(
        "stable-usb",
        "{0.0.1.00000000}.{usb}",
        "USB Mic",
        false,
    )];
    assert_eq!(open_plan(&no_default, None), OpenPlan::SystemDefault);
    assert_eq!(open_plan(&[], None), OpenPlan::SystemDefault);
}
