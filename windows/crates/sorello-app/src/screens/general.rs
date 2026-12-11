//! General: the model, the microphone, open at sign-in, the clipboard and the Run Log switch.

use sorello_core::MicrophoneId as StoredMicrophone;
use sorello_ui::screens::general::{GeneralAction, GeneralValue, Microphone, MicrophoneId, SignIn};
use sorello_win_capture::{InputDevice, choose_device};
use sorello_win_shell::LoginItemState;

use crate::effects::{Effect, Page, SettingsChange};
use crate::facts::Facts;

/// What General shows: the pinned model's name, the microphones in the order the platform listed them, the stored
/// choice, launch at login as Windows last reported it, and the two switches as stored. The model's and the
/// microphone's state are the app's status, which the main window carries beside this.
pub(crate) fn value(facts: &Facts) -> GeneralValue {
    GeneralValue {
        model_name: facts.model_name.to_owned(),
        microphones: facts.microphones.iter().map(microphone).collect(),
        selected_microphone: selected(facts),
        open_at_sign_in: sign_in(facts.login),
        restore_clipboard: facts.settings.restore_clipboard,
        keep_run_log: facts.settings.keep_run_log,
    }
}

/// What an action on General asks for. Launch at login is asked of Windows whatever it showed: what Windows
/// reports back is what is shown, so a switch Windows will not move shows unmoved.
pub(crate) fn effects(_facts: &Facts, action: GeneralAction) -> Vec<Effect> {
    let effect = match action {
        GeneralAction::RetryModel => Effect::PrepareEngine,
        GeneralAction::DownloadModel => Effect::DownloadStart,
        GeneralAction::CancelDownload => Effect::DownloadCancel,
        GeneralAction::OpenMicrophoneSettings => Effect::OpenPage(Page::MicrophonePrivacy),
        GeneralAction::OpenStartupApps => Effect::OpenPage(Page::StartupApps),
        GeneralAction::SelectMicrophone(choice) => Effect::Settings(SettingsChange::Microphone(
            choice.map(|MicrophoneId(id)| StoredMicrophone::new(id)),
        )),
        GeneralAction::SetOpenAtSignIn(on) => Effect::Login(on),
        GeneralAction::SetRestoreClipboard(on) => {
            Effect::Settings(SettingsChange::RestoreClipboard(on))
        }
        GeneralAction::SetKeepRunLog(on) => Effect::Settings(SettingsChange::KeepRunLog(on)),
    };
    vec![effect]
}

fn microphone(device: &InputDevice) -> Microphone {
    Microphone {
        id: MicrophoneId(device.id.clone()),
        name: device.name.clone(),
        is_default: device.is_default,
    }
}

/// The stored choice as the picker names it. A listed device is named by the identifier the list gives out, even when
/// the choice was stored by its endpoint ID (before Windows 11 24H2 gave the device a stable ID). A choice not listed
/// is passed on as stored: the picker shows the default for it, which is what a capture opens then, and it is still the
/// choice when the device returns.
fn selected(facts: &Facts) -> Option<MicrophoneId> {
    let stored = facts.settings.microphone.as_ref()?.as_str();
    // `choose_device` falls back to the default device for a choice it does not find; that device is not the choice.
    let listed = choose_device(facts.microphones, Some(stored))
        .filter(|device| device.id == stored || device.endpoint_id == stored);
    Some(MicrophoneId(
        listed
            .map_or(stored, |device| device.id.as_str())
            .to_owned(),
    ))
}

const fn sign_in(state: LoginItemState) -> SignIn {
    match state {
        LoginItemState::On => SignIn::On,
        LoginItemState::Off => SignIn::Off,
        LoginItemState::OffInStartupApps => SignIn::OffInStartupApps,
        LoginItemState::Unavailable(_) => SignIn::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    //! The two functions on facts made by hand: each action's effects (ARCHITECTURE.md, section 10, "The app thread,
    //! facts and effects"), and the mappings the app's own flow hides (a stored endpoint ID is upgraded as soon as the
    //! list arrives, so through the app the value never sees one).

    use sorello_core::MicrophoneId as StoredMicrophone;
    use sorello_persistence::Settings;
    use sorello_ui::screens::general::{GeneralAction, MicrophoneId, SignIn};
    use sorello_ui::status::{AppStatus, MicrophoneAccess, ModelStatus, ShortcutsState};
    use sorello_win_capture::InputDevice;
    use sorello_win_shell::{LoginItemProblem, LoginItemState};

    use super::{effects, value};
    use crate::effects::{Effect, Page, SettingsChange};
    use crate::facts::{Drafts, Facts};

    fn facts<'a>(
        settings: &'a Settings,
        microphones: &'a [InputDevice],
        login: LoginItemState,
        drafts: &'a Drafts,
    ) -> Facts<'a> {
        let status = AppStatus {
            model: ModelStatus::Ready,
            microphone: MicrophoneAccess::Unknown,
            shortcuts: ShortcutsState::Working,
        };
        Facts {
            microphones,
            login,
            ..Facts::for_test(settings, drafts, status)
        }
    }

    fn device(id: &str, endpoint_id: &str, is_default: bool) -> InputDevice {
        InputDevice {
            id: id.to_owned(),
            endpoint_id: endpoint_id.to_owned(),
            name: format!("Microphone {id}"),
            is_default,
        }
    }

    fn choosing(stored: Option<&str>) -> Settings {
        Settings {
            microphone: stored.map(|id| StoredMicrophone::new(id.to_owned())),
            ..Settings::default()
        }
    }

    #[test]
    fn each_action_asks_for_its_one_effect() {
        let settings = Settings::default();
        let drafts = Drafts::default();
        let facts = facts(&settings, &[], LoginItemState::Off, &drafts);
        let usb = || MicrophoneId("stable-usb".to_owned());
        let cases = [
            (GeneralAction::RetryModel, Effect::PrepareEngine),
            (GeneralAction::DownloadModel, Effect::DownloadStart),
            (GeneralAction::CancelDownload, Effect::DownloadCancel),
            (
                GeneralAction::OpenMicrophoneSettings,
                Effect::OpenPage(Page::MicrophonePrivacy),
            ),
            (
                GeneralAction::OpenStartupApps,
                Effect::OpenPage(Page::StartupApps),
            ),
            (
                GeneralAction::SelectMicrophone(Some(usb())),
                Effect::Settings(SettingsChange::Microphone(Some(StoredMicrophone::new(
                    "stable-usb".to_owned(),
                )))),
            ),
            (
                GeneralAction::SelectMicrophone(None),
                Effect::Settings(SettingsChange::Microphone(None)),
            ),
            (GeneralAction::SetOpenAtSignIn(true), Effect::Login(true)),
            (GeneralAction::SetOpenAtSignIn(false), Effect::Login(false)),
            (
                GeneralAction::SetRestoreClipboard(false),
                Effect::Settings(SettingsChange::RestoreClipboard(false)),
            ),
            (
                GeneralAction::SetKeepRunLog(false),
                Effect::Settings(SettingsChange::KeepRunLog(false)),
            ),
        ];
        for (action, effect) in cases {
            assert_eq!(effects(&facts, action.clone()), [effect], "{action:?}");
        }
    }

    #[test]
    fn a_choice_stored_by_endpoint_id_is_named_by_the_listed_identifier() {
        let settings = choosing(Some("{0.0.1.00000000}.{usb}"));
        let list = [
            device("stable-array", "stable-array", true),
            device("stable-usb", "{0.0.1.00000000}.{usb}", false),
        ];
        let drafts = Drafts::default();
        let value = value(&facts(&settings, &list, LoginItemState::Off, &drafts));
        assert_eq!(
            value.selected_microphone,
            Some(MicrophoneId("stable-usb".to_owned()))
        );
    }

    #[test]
    fn a_choice_not_listed_is_passed_on_as_stored_never_as_the_default_device() {
        let settings = choosing(Some("stable-headset"));
        let list = [device("stable-array", "stable-array", true)];
        let drafts = Drafts::default();
        let value = value(&facts(&settings, &list, LoginItemState::Off, &drafts));
        assert_eq!(
            value.selected_microphone,
            Some(MicrophoneId("stable-headset".to_owned()))
        );

        let settings = choosing(None);
        let value = super::value(&facts(&settings, &list, LoginItemState::Off, &drafts));
        assert_eq!(value.selected_microphone, None, "no choice is the default");
    }

    #[test]
    fn each_login_state_is_shown_as_windows_reports_it() {
        let settings = Settings::default();
        let drafts = Drafts::default();
        let cases = [
            (LoginItemState::On, SignIn::On),
            (LoginItemState::Off, SignIn::Off),
            (LoginItemState::OffInStartupApps, SignIn::OffInStartupApps),
            (
                LoginItemState::Unavailable(LoginItemProblem::ExecutableUnknown),
                SignIn::Unavailable,
            ),
        ];
        for (state, shown) in cases {
            let value = value(&facts(&settings, &[], state, &drafts));
            assert_eq!(value.open_at_sign_in, shown, "{state:?}");
        }
    }
}
