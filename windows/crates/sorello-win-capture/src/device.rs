//! Which microphone a capture opens, and the order the picker lists them in.

use std::cmp::Ordering;
use std::fmt;

/// One capture endpoint, as the device list read it. Its `Debug` shows neither the name (which can carry a
/// person's name, as a Bluetooth headset's does) nor the identifiers, only their lengths.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct InputDevice {
    /// The identifier Sorello gives out and stores for it: `PKEY_AudioEndpoint_StableId` when the endpoint has
    /// one, otherwise its endpoint ID. Opaque: compared byte for byte, never parsed. Settings stores it as a
    /// [`MicrophoneId`](sorello_core::MicrophoneId).
    pub id: String,
    /// Its endpoint ID (`IMMDevice::GetId`), equal to `id` when it has no stable ID. A choice stored before the
    /// endpoint had a stable ID (before Windows 11 24H2) holds this one, and still finds the device.
    pub endpoint_id: String,
    /// The name Windows shows for it (`PKEY_Device_FriendlyName`). Empty when it could not be read.
    pub name: String,
    /// Whether it is the default capture endpoint for the console role now.
    pub is_default: bool,
}

impl fmt::Debug for InputDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "InputDevice {{ id: <{} bytes>, endpoint_id: <{} bytes>, name: <{} bytes>, is_default: {} }}",
            self.id.len(),
            self.endpoint_id.len(),
            self.name.len(),
            self.is_default
        )
    }
}

/// The listed device a stored choice names: the one that gives it out as its `id`, else the one whose endpoint ID
/// it is (a choice stored before the stable ID existed).
fn find_chosen<'a>(devices: &'a [InputDevice], stored: &str) -> Option<&'a InputDevice> {
    devices
        .iter()
        .find(|device| device.id == stored)
        .or_else(|| devices.iter().find(|device| device.endpoint_id == stored))
}

/// The listed device that stands for the choice, as the picker shows it: the chosen one if it is in `devices` (by
/// either identifier), otherwise the default one in `devices`, otherwise `None`.
pub fn choose_device<'a>(
    devices: &'a [InputDevice],
    chosen_id: Option<&str>,
) -> Option<&'a InputDevice> {
    chosen_id
        .and_then(|chosen| find_chosen(devices, chosen))
        .or_else(|| devices.iter().find(|device| device.is_default))
}

/// The identifier to store in place of `stored`, when `stored` found its device by the device's endpoint ID and
/// the device now gives out a better one (its stable ID). `None` when the stored choice is already the one the
/// list gives out, or names nothing listed. The composition asks this of each list the watcher hands it and
/// stores the answer, so a choice made before Windows 11 24H2 survives the next driver update.
pub fn upgraded_choice<'a>(devices: &'a [InputDevice], stored: &str) -> Option<&'a str> {
    find_chosen(devices, stored)
        .filter(|device| device.id != stored)
        .map(|device| device.id.as_str())
}

/// How a capture asks Windows for its microphone.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OpenPlan<'a> {
    /// `IMMDeviceEnumerator::GetDevice` with this identifier.
    Find {
        /// The identifier to ask for.
        id: &'a str,
        /// What to do when it cannot be found active.
        if_absent: IfAbsent,
    },
    /// `GetDefaultAudioEndpoint(eCapture, eConsole)`; "not found" there means there is no microphone at all.
    SystemDefault,
}

/// What a capture does when the device it asked for is absent.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IfAbsent {
    /// The start fails with `DeviceUnavailable`: the list showed the device a moment ago, and a start never opens
    /// another device than the one the list chose.
    Fail,
    /// Windows' default opens instead. "Absent" is `GetDevice` failing or the endpoint not being
    /// `DEVICE_STATE_ACTIVE`, since `GetDevice` also finds disabled and unplugged endpoints.
    UseDefault,
}

/// What a capture opens, from the list the shell read (empty when it could not be read) and the stored choice.
///
/// A chosen microphone is used whenever it can be opened, whatever the state of the list: listed (by either
/// identifier), it is asked for by the identifier the list gives out and must be there; not listed, it is asked
/// for directly and gives way to the default when it is absent. With no choice, the listed default is asked for and
/// must be there; with no listed default, Windows is asked for its default.
pub fn open_plan<'a>(devices: &'a [InputDevice], chosen_id: Option<&'a str>) -> OpenPlan<'a> {
    let listed = |device: &'a InputDevice| OpenPlan::Find {
        id: &device.id,
        if_absent: IfAbsent::Fail,
    };
    match chosen_id {
        Some(chosen) => find_chosen(devices, chosen).map_or(
            OpenPlan::Find {
                id: chosen,
                if_absent: IfAbsent::UseDefault,
            },
            listed,
        ),
        None => devices
            .iter()
            .find(|device| device.is_default)
            .map_or(OpenPlan::SystemDefault, listed),
    }
}

/// The picker's order: the default first, then by name ignoring case, then by name exactly, then by identifier.
/// Windows promises no enumeration order, so this keeps the list from reshuffling between reads.
pub fn picker_order(mut devices: Vec<InputDevice>) -> Vec<InputDevice> {
    devices.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| by_name(&a.name, &b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    devices
}

fn by_name(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// Hands the device list on only when it changed. Windows sends several notices for one change (a device added
/// and then becoming the default), and each one makes the watcher read the list again.
#[derive(Debug, Default)]
pub struct DeviceListChanges {
    last: Option<Vec<InputDevice>>,
}

impl DeviceListChanges {
    /// Nothing sent yet: the first list is always new.
    pub const fn new() -> Self {
        Self { last: None }
    }

    /// The list in picker order if it differs from the last one returned, otherwise `None`.
    pub fn offer(&mut self, devices: Vec<InputDevice>) -> Option<Vec<InputDevice>> {
        let ordered = picker_order(devices);
        if self.last.as_ref() == Some(&ordered) {
            return None;
        }
        self.last = Some(ordered.clone());
        Some(ordered)
    }
}
