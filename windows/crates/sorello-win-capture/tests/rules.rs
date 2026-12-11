//! The small pure rules: which microphone, the picker's order, what an HRESULT means, and when a capture reports.

use std::time::{Duration, Instant};

use sorello_core::CaptureFailure;
use sorello_win_capture::{
    AUDCLNT_E_BUFFER_OPERATION_PENDING, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_E_ENDPOINT_CREATE_FAILED, AUDCLNT_E_RESOURCES_INVALIDATED,
    AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_E_UNSUPPORTED_FORMAT, CaptureRun, DeviceListChanges,
    E_ACCESSDENIED, E_OUTOFMEMORY, InputDevice, Interruption, NOT_FOUND, OpenStep, ReadOutcome,
    RunReport, choose_device, open_failure, picker_order, read_outcome,
};

fn device(id: &str, name: &str, is_default: bool) -> InputDevice {
    InputDevice {
        id: id.to_owned(),
        endpoint_id: id.to_owned(),
        name: name.to_owned(),
        is_default,
    }
}

// MARK: Which microphone

#[test]
fn the_chosen_microphone_is_used_when_it_is_present() {
    let devices = [
        device("webcam", "Webcam", true),
        device("usb", "USB Mic", false),
    ];
    assert_eq!(choose_device(&devices, Some("usb")), Some(&devices[1]));
}

#[test]
fn a_chosen_microphone_that_is_gone_gives_way_to_the_default() {
    let devices = [
        device("usb", "USB Mic", false),
        device("webcam", "Webcam", true),
    ];
    assert_eq!(
        choose_device(&devices, Some("unplugged")),
        Some(&devices[1])
    );
    assert_eq!(choose_device(&devices, None), Some(&devices[1]));
}

#[test]
fn identifiers_are_compared_exactly() {
    let devices = [
        device("Mic-A", "A", false),
        device("webcam", "Webcam", true),
    ];
    assert_eq!(choose_device(&devices, Some("mic-a")), Some(&devices[1]));
    assert_eq!(choose_device(&devices, Some("Mic-A ")), Some(&devices[1]));
    assert_eq!(choose_device(&devices, Some("Mic-A")), Some(&devices[0]));
}

#[test]
fn without_a_default_in_the_list_the_shell_asks_windows_for_it() {
    assert_eq!(choose_device(&[], None), None);
    assert_eq!(choose_device(&[], Some("usb")), None);
    let devices = [device("usb", "USB Mic", false)];
    assert_eq!(choose_device(&devices, Some("other")), None);
}

#[test]
fn the_picker_lists_the_default_first_then_by_name_then_by_identifier() {
    let ordered = picker_order(vec![
        device("3", "b mic", false),
        device("2", "Array", false),
        device("9", "Webcam", true),
        device("5", "B mic", false),
        device("4", "B mic", false),
        device("1", "array", false),
    ]);
    let ids: Vec<&str> = ordered.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["9", "2", "1", "4", "5", "3"]);
}

#[test]
fn the_picker_order_does_not_depend_on_the_order_windows_lists_them() {
    let devices = vec![
        device("c", "Line In", false),
        device("a", "Headset", false),
        device("b", "Webcam", true),
    ];
    let mut reversed = devices.clone();
    reversed.reverse();
    assert_eq!(picker_order(devices), picker_order(reversed));
}

#[test]
fn the_list_is_handed_on_only_when_it_changed() {
    let mut changes = DeviceListChanges::new();
    let first = vec![device("a", "Headset", false), device("b", "Webcam", true)];
    assert_eq!(
        changes.offer(first.clone()),
        Some(picker_order(first.clone()))
    );
    // The same devices listed in another order are no change.
    let mut reordered = first.clone();
    reordered.reverse();
    assert_eq!(changes.offer(reordered), None);
    // A rename, a new default and a removal are each a change.
    let renamed = vec![
        device("a", "Headset (2)", false),
        device("b", "Webcam", true),
    ];
    assert!(changes.offer(renamed).is_some());
    let new_default = vec![
        device("a", "Headset (2)", true),
        device("b", "Webcam", false),
    ];
    assert!(changes.offer(new_default).is_some());
    let removed = vec![device("a", "Headset (2)", true)];
    assert!(changes.offer(removed).is_some());
    assert_eq!(changes.offer(vec![]), Some(vec![]));
    assert_eq!(changes.offer(vec![]), None);
}

// MARK: What an HRESULT means

#[test]
fn the_constants_have_their_documented_values() {
    assert_eq!(E_ACCESSDENIED as u32, 0x8007_0005);
    assert_eq!(E_OUTOFMEMORY as u32, 0x8007_000E);
    // HRESULT_FROM_WIN32(ERROR_NOT_FOUND = 1168): 0x80070000 | 1168. Not HTML Help's E_NOTFOUND, 0x8000100D.
    assert_eq!(NOT_FOUND as u32, 0x8007_0000 | 1_168);
    assert_ne!(NOT_FOUND as u32, 0x8000_100D);
    // AUDCLNT_ERR(n) = MAKE_HRESULT(SEVERITY_ERROR, FACILITY_AUDCLNT = 0x889, n).
    let audclnt = |n: u32| (1 << 31) | (0x889 << 16) | n;
    assert_eq!(AUDCLNT_E_DEVICE_INVALIDATED as u32, audclnt(0x004));
    assert_eq!(AUDCLNT_E_UNSUPPORTED_FORMAT as u32, audclnt(0x008));
    assert_eq!(AUDCLNT_E_DEVICE_IN_USE as u32, audclnt(0x00A));
    assert_eq!(AUDCLNT_E_BUFFER_OPERATION_PENDING as u32, audclnt(0x00B));
    assert_eq!(AUDCLNT_E_ENDPOINT_CREATE_FAILED as u32, audclnt(0x00F));
    assert_eq!(AUDCLNT_E_SERVICE_NOT_RUNNING as u32, audclnt(0x010));
    assert_eq!(AUDCLNT_E_RESOURCES_INVALIDATED as u32, audclnt(0x026));
}

const OTHER: i32 = 0x8000_4005_u32 as i32; // E_FAIL

#[test]
fn a_failed_open_maps_to_its_reason() {
    use CaptureFailure::{AccessDenied, DeviceUnavailable, Failed};
    use OpenStep::{FindById, FindDefault, Open};
    let table = [
        (FindDefault, NOT_FOUND, DeviceUnavailable),
        (FindDefault, E_ACCESSDENIED, AccessDenied),
        (FindDefault, E_OUTOFMEMORY, Failed),
        (FindDefault, OTHER, Failed),
        (FindById, NOT_FOUND, DeviceUnavailable),
        (FindById, E_ACCESSDENIED, AccessDenied),
        (FindById, OTHER, DeviceUnavailable),
        (Open, E_ACCESSDENIED, AccessDenied),
        (Open, AUDCLNT_E_DEVICE_INVALIDATED, DeviceUnavailable),
        (Open, AUDCLNT_E_ENDPOINT_CREATE_FAILED, DeviceUnavailable),
        (Open, AUDCLNT_E_DEVICE_IN_USE, DeviceUnavailable),
        (Open, AUDCLNT_E_SERVICE_NOT_RUNNING, Failed),
        (Open, AUDCLNT_E_UNSUPPORTED_FORMAT, Failed),
        (Open, AUDCLNT_E_RESOURCES_INVALIDATED, Failed),
        (Open, E_OUTOFMEMORY, Failed),
        (Open, NOT_FOUND, Failed),
        (Open, OTHER, Failed),
    ];
    for (step, code, failure) in table {
        assert_eq!(
            open_failure(step, code),
            failure,
            "{step:?} {:#x}",
            code as u32
        );
    }
}

#[test]
fn a_failed_read_maps_to_what_the_capture_reports() {
    use ReadOutcome::{Failed, Interrupted, SkipPass};
    let table = [
        (AUDCLNT_E_BUFFER_OPERATION_PENDING, true, SkipPass),
        (AUDCLNT_E_BUFFER_OPERATION_PENDING, false, SkipPass),
        (
            AUDCLNT_E_DEVICE_INVALIDATED,
            false,
            Interrupted(Interruption::DeviceRemoved),
        ),
        (
            AUDCLNT_E_DEVICE_INVALIDATED,
            true,
            Interrupted(Interruption::StreamClosed),
        ),
        (
            AUDCLNT_E_RESOURCES_INVALIDATED,
            true,
            Interrupted(Interruption::StreamClosed),
        ),
        (
            AUDCLNT_E_RESOURCES_INVALIDATED,
            false,
            Interrupted(Interruption::StreamClosed),
        ),
        (
            AUDCLNT_E_SERVICE_NOT_RUNNING,
            true,
            Interrupted(Interruption::StreamClosed),
        ),
        (E_ACCESSDENIED, true, Failed(CaptureFailure::AccessDenied)),
        (
            AUDCLNT_E_DEVICE_IN_USE,
            true,
            Failed(CaptureFailure::Failed),
        ),
        (NOT_FOUND, true, Failed(CaptureFailure::Failed)),
        (OTHER, false, Failed(CaptureFailure::Failed)),
    ];
    for (code, active, outcome) in table {
        assert_eq!(
            read_outcome(code, active),
            outcome,
            "{:#x} active={active}",
            code as u32
        );
    }
}

// MARK: When a running capture reports

fn at(origin: Instant, millis: u64) -> Instant {
    origin + Duration::from_millis(millis)
}

#[test]
fn stalled_comes_once_2_s_after_the_last_packet() {
    let origin = Instant::now();
    let mut run = CaptureRun::new(origin);
    assert_eq!(run.check_stall(at(origin, 1_999)), None);
    run.heard(at(origin, 1_000));
    assert_eq!(run.check_stall(at(origin, 2_999)), None);
    assert_eq!(run.check_stall(at(origin, 3_000)), Some(RunReport::Stalled));
    assert_eq!(run.check_stall(at(origin, 9_000)), None);
    run.heard(at(origin, 9_000));
    assert_eq!(
        run.check_stall(at(origin, 20_000)),
        None,
        "once per capture"
    );
    assert_eq!(run.last_heard(), at(origin, 9_000));
}

#[test]
fn a_packet_heard_out_of_order_never_moves_the_last_heard_time_back() {
    let origin = Instant::now();
    let mut run = CaptureRun::new(origin);
    run.heard(at(origin, 500));
    run.heard(at(origin, 400));
    assert_eq!(run.last_heard(), at(origin, 500));
}

#[test]
fn only_the_first_trouble_is_reported_and_none_stalls_after_it() {
    let origin = Instant::now();
    let mut run = CaptureRun::new(origin);
    assert_eq!(run.trouble(ReadOutcome::SkipPass), None);
    let removed = ReadOutcome::Interrupted(Interruption::DeviceRemoved);
    assert_eq!(
        run.trouble(removed),
        Some(RunReport::Interrupted(Interruption::DeviceRemoved))
    );
    assert_eq!(
        run.trouble(ReadOutcome::Failed(CaptureFailure::Failed)),
        None
    );
    assert_eq!(run.trouble(removed), None);
    assert_eq!(run.check_stall(at(origin, 60_000)), None);
}

#[test]
fn a_trouble_after_a_stall_is_still_reported() {
    let origin = Instant::now();
    let mut run = CaptureRun::new(origin);
    assert_eq!(run.check_stall(at(origin, 2_000)), Some(RunReport::Stalled));
    let failed = ReadOutcome::Failed(CaptureFailure::AccessDenied);
    assert_eq!(
        run.trouble(failed),
        Some(RunReport::Failed(CaptureFailure::AccessDenied))
    );
}
