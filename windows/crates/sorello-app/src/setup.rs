//! Setup: whether it is needed at launch, its value from the facts, and what its actions ask for.
//!
//! Setup's place (its optional steps, the step showing, the test field's text) is a draft the app thread holds
//! (`Drafts::setup`). It is fixed when setup comes forward for a new run of it (`Sorello::window_shown`): the
//! optional steps are those the facts call for at that moment, and are kept for that setup (ui.md, 5: decided as
//! setup opens), so a download finishing while setup is open does not take the model's step away. Before setup has
//! opened there is no draft, and the value is drawn from the facts as they are.

use sorello_core::bindings::{ShortcutAction, ShortcutBinding};
use sorello_model::DownloadState;
use sorello_persistence::Settings;
use sorello_ui::screens::shortcuts::ShortcutKind;
use sorello_ui::setup::{SetupAction, SetupStep, SetupSteps, SetupValue};
use sorello_ui::status::{MicrophoneAccess, ModelStatus};

use crate::effects::{DraftChange, Effect, KeyboardOp, Page, SettingsChange};
use crate::facts::{Facts, SetupDraft};
use crate::keys::combo;
use crate::screens::recorder;

/// Whether launch opens setup (`sorello_win_shell::first_window`, ruling W4): setup has never been finished, or the
/// model is not installed. `model` is the download's state at launch, which is `Installed` exactly when the store's
/// marker says so (ARCHITECTURE.md, section 8, "The model's store": what setup and the windows show at launch, one
/// small read).
pub(crate) fn needed(settings: &Settings, model: DownloadState) -> bool {
    !settings.setup_completed || model != DownloadState::Installed
}

/// What setup shows: the step the user is on, the app's status, Hold to Talk's recorder (the Shortcuts screen's own,
/// [`recorder`]), and the test field's text. The model's size reaches the model step through the status, from the pin (U15).
pub(crate) fn setup_value(facts: &Facts) -> SetupValue {
    let place = place(facts);
    SetupValue {
        app_name: facts.identity.display_name().to_owned(),
        steps: place.steps,
        step: place.step,
        status: facts.status,
        hold: recorder(facts, ShortcutKind::HoldToTalk),
        default_hold: combo(ShortcutBinding::HOLD_TO_TALK_DEFAULT, facts.layout),
        test_text: place.test_text,
    }
}

/// What setup coming forward asks for: a setup with no place yet in this run (never opened, or finished since) is
/// fixed with the optional steps the facts call for now, at the welcome on a first launch, or, when setup has been
/// finished before (it opens again because the model is absent), at the first of those steps: the model's, then the
/// microphone's (ruling A37). One already begun keeps its place.
pub(crate) fn setup_shown(facts: &Facts) -> Vec<Effect> {
    if facts.drafts.setup.is_some() {
        return Vec::new();
    }
    let steps = steps(facts);
    let step = if !facts.settings.setup_completed {
        SetupStep::Welcome
    } else if steps.model {
        SetupStep::Model
    } else if steps.microphone {
        SetupStep::Microphone
    } else {
        SetupStep::Welcome
    };
    vec![draft(SetupDraft {
        steps,
        step,
        test_text: String::new(),
    })]
}

/// What an action in setup asks for.
///
/// Next and Back move to the step [`SetupSteps::next`] or [`SetupSteps::previous`] names, and do nothing past either
/// end; leaving the shortcut step while its recorder listens stops it. Download starts (or resumes) the download;
/// Retry loads the model again; the microphone button opens Windows' privacy page (W1). The recorder is the Shortcuts
/// screen's: recording reads Hold to Talk's next keys from the hook (U14), and the reset puts its default back. The
/// test field's text is kept as a draft. Finish closes setup and forgets its place, test text included, then records
/// that setup is done: a record that cannot be written leaves setup closed, and it opens again at the next launch
/// (ruling A38).
pub(crate) fn setup_effects(facts: &Facts, action: SetupAction) -> Vec<Effect> {
    let place = place(facts);
    let listening = facts.recording == Some(ShortcutAction::HoldToTalk);
    let mut effects = Vec::new();
    match action {
        SetupAction::Next | SetupAction::Back => {
            let to = match action {
                SetupAction::Next => place.steps.next(place.step),
                _ => place.steps.previous(place.step),
            };
            if let Some(step) = to {
                if place.step == SetupStep::Shortcut && listening {
                    effects.push(Effect::Keyboard(KeyboardOp::CancelRecording));
                }
                effects.push(draft(SetupDraft { step, ..place }));
            }
        }
        SetupAction::Download => effects.push(Effect::DownloadStart),
        SetupAction::RetryModel => effects.push(Effect::PrepareEngine),
        SetupAction::OpenMicrophoneSettings => {
            effects.push(Effect::OpenPage(Page::MicrophonePrivacy));
        }
        SetupAction::EditTestText(test_text) => {
            effects.push(draft(SetupDraft { test_text, ..place }));
        }
        SetupAction::Finish => effects.extend([
            Effect::CloseSetup,
            Effect::Draft(DraftChange::Setup(None)),
            Effect::Settings(SettingsChange::SetupCompleted(true)),
        ]),
        SetupAction::RecordShortcut => {
            effects.push(Effect::Keyboard(KeyboardOp::Record(
                ShortcutAction::HoldToTalk,
            )));
        }
        // Only setup's own recorder: a recorder armed in the main window is not setup's to stop.
        SetupAction::CancelRecording => {
            if listening {
                effects.push(Effect::Keyboard(KeyboardOp::CancelRecording));
            }
        }
        SetupAction::ResetShortcut => {
            if listening {
                effects.push(Effect::Keyboard(KeyboardOp::CancelRecording));
            }
            effects.push(Effect::Keyboard(KeyboardOp::SetBinding(
                ShortcutAction::HoldToTalk,
                Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT),
            )));
        }
    }
    effects
}

/// Where setup is: its draft once it has opened, otherwise the welcome with the steps the facts call for.
fn place(facts: &Facts) -> SetupDraft {
    facts.drafts.setup.clone().unwrap_or_else(|| SetupDraft {
        steps: steps(facts),
        step: SetupStep::Welcome,
        test_text: String::new(),
    })
}

/// The optional steps the facts call for: the model's while it is missing or damaged (downloading is the way out of
/// both), the microphone's while Windows blocks it. A model the store does not have is missing before the engine
/// says so; one the store has and the engine is still loading is taken to be on the PC.
fn steps(facts: &Facts) -> SetupSteps {
    SetupSteps {
        model: !facts.model_installed
            || matches!(
                facts.status.model,
                ModelStatus::Missing { .. } | ModelStatus::Damaged { .. }
            ),
        microphone: facts.status.microphone == MicrophoneAccess::Blocked,
    }
}

fn draft(place: SetupDraft) -> Effect {
    Effect::Draft(DraftChange::Setup(Some(place)))
}

/// The value and the effects as pure functions of the facts: every rule above, on facts made by hand. What the app
/// does with them (the stores, the download, the surface) is in `tests/setup.rs`.
#[cfg(test)]
mod tests {
    use sorello_core::bindings::{KeyCode, Modifiers, ShortcutAction, ShortcutBinding};
    use sorello_model::{DownloadFailure, DownloadState};
    use sorello_persistence::Settings;
    use sorello_ui::screens::shortcuts::{Recorder, Refusal, ShortcutKind};
    use sorello_ui::setup::{SetupAction, SetupStep, SetupSteps};
    use sorello_ui::status::{
        AppStatus, Download, MicrophoneAccess, ModelProblem, ModelStatus, ShortcutsState,
    };
    use sorello_win_shortcuts::{BindingProblem, SystemShortcut, ValidBindings};

    use super::{needed, setup_effects, setup_shown, setup_value};
    use crate::effects::{DraftChange, Effect, KeyboardOp, Page, SettingsChange};
    use crate::facts::{Drafts, Facts, SetupDraft};
    use crate::keys::combo;

    const SIZE: u64 = 105_693_539;

    const MISSING: ModelStatus = ModelStatus::Missing {
        size: SIZE,
        download: Download::NotStarted,
    };

    /// Ctrl+F5, a binding other than Hold to Talk's default.
    const CTRL_F5: ShortcutBinding = ShortcutBinding::Key {
        key: KeyCode::new(0x3F),
        modifiers: Modifiers::CTRL,
    };

    /// What the facts are made of; each test changes what it is about.
    struct World {
        settings: Settings,
        drafts: Drafts,
        model: ModelStatus,
        microphone: MicrophoneAccess,
        recording: Option<ShortcutAction>,
        /// Whether the store's marker says the model is installed: by default, unless the status says it is not.
        installed: bool,
    }

    impl World {
        fn new(model: ModelStatus) -> World {
            World {
                settings: Settings::default(),
                drafts: Drafts::default(),
                model,
                microphone: MicrophoneAccess::Unknown,
                recording: None,
                installed: !matches!(
                    model,
                    ModelStatus::Missing { .. } | ModelStatus::Damaged { .. }
                ),
            }
        }

        fn at(mut self, steps: SetupSteps, step: SetupStep, test_text: &str) -> World {
            self.drafts.setup = Some(SetupDraft {
                steps,
                step,
                test_text: test_text.to_owned(),
            });
            self
        }

        fn status(&self) -> AppStatus {
            AppStatus {
                model: self.model,
                microphone: self.microphone,
                shortcuts: ShortcutsState::Working,
            }
        }

        fn facts(&self) -> Facts<'_> {
            Facts {
                recording: self.recording,
                model_installed: self.installed,
                ..Facts::for_test(&self.settings, &self.drafts, self.status())
            }
        }

        fn effects(&self, action: SetupAction) -> Vec<Effect> {
            setup_effects(&self.facts(), action)
        }
    }

    const ALL: SetupSteps = SetupSteps {
        model: true,
        microphone: true,
    };

    fn to(steps: SetupSteps, step: SetupStep, test_text: &str) -> Effect {
        Effect::Draft(DraftChange::Setup(Some(SetupDraft {
            steps,
            step,
            test_text: test_text.to_owned(),
        })))
    }

    #[test]
    fn setup_is_needed_until_finished_and_while_the_model_is_not_installed() {
        let finished = Settings {
            setup_completed: true,
            ..Settings::default()
        };
        assert!(needed(&Settings::default(), DownloadState::Installed));
        assert!(!needed(&finished, DownloadState::Installed));
        for model in [
            DownloadState::Absent,
            DownloadState::Downloading { received: 1 },
            DownloadState::Failed(DownloadFailure::Check),
        ] {
            assert!(needed(&finished, model), "{model:?}");
        }
    }

    #[test]
    fn before_any_action_setup_shows_the_welcome_with_the_steps_the_facts_call_for() {
        let world = World::new(MISSING);
        let value = setup_value(&world.facts());
        assert_eq!(value.app_name, "Sorello Dev");
        assert_eq!(value.step, SetupStep::Welcome);
        assert_eq!(value.status, world.status());
        assert_eq!(value.test_text, "");
        assert_eq!(
            value.default_hold,
            combo(ShortcutBinding::HOLD_TO_TALK_DEFAULT, &crate::keys::UNNAMED)
        );

        let cases = [
            (MISSING, true),
            (
                ModelStatus::Missing {
                    size: SIZE,
                    download: Download::Downloading { received: 7 },
                },
                true,
            ),
            (ModelStatus::Damaged { size: SIZE }, true),
            (ModelStatus::Failed(ModelProblem::CouldNotLoad), false),
            (ModelStatus::Failed(ModelProblem::Stopped), false),
            (ModelStatus::Preparing, false),
            (ModelStatus::Ready, false),
        ];
        for (model, has_step) in cases {
            let steps = setup_value(&World::new(model).facts()).steps;
            assert_eq!(steps.model, has_step, "{model:?}");
            assert!(!steps.microphone, "{model:?}");
        }
        let mut blocked = World::new(ModelStatus::Ready);
        blocked.microphone = MicrophoneAccess::Blocked;
        assert_eq!(
            setup_value(&blocked.facts()).steps,
            SetupSteps {
                model: false,
                microphone: true
            }
        );
        for open in [MicrophoneAccess::Allowed, MicrophoneAccess::Unknown] {
            let mut world = World::new(ModelStatus::Ready);
            world.microphone = open;
            assert!(!setup_value(&world.facts()).steps.microphone, "{open:?}");
        }
    }

    #[test]
    fn once_begun_setup_keeps_its_steps_place_and_test_text_whatever_the_status() {
        let steps = SetupSteps {
            model: true,
            microphone: false,
        };
        let world = World::new(ModelStatus::Ready).at(steps, SetupStep::Model, "Hello there");
        let value = setup_value(&world.facts());
        assert_eq!(value.steps, steps);
        assert_eq!(value.step, SetupStep::Model);
        assert_eq!(value.test_text, "Hello there");
        assert_eq!(value.status.model, ModelStatus::Ready);
    }

    #[test]
    fn the_recorder_shows_hold_to_talks_keys_or_listens_for_new_ones() {
        let mut world = World::new(ModelStatus::Ready);
        world.settings.shortcuts.hold_to_talk = Some(CTRL_F5);
        assert_eq!(
            setup_value(&world.facts()).hold,
            Recorder::Idle {
                keys: Some(combo(CTRL_F5, &crate::keys::UNNAMED)),
                refusal: None
            }
        );
        world.recording = Some(ShortcutAction::HoldToTalk);
        assert_eq!(setup_value(&world.facts()).hold, Recorder::Listening);
        // Another action's recorder, armed in the main window, is not setup's.
        world.recording = Some(ShortcutAction::TapToToggle);
        assert!(matches!(
            setup_value(&world.facts()).hold,
            Recorder::Idle { .. }
        ));
    }

    #[test]
    fn the_recorder_says_why_hold_to_talks_keys_were_refused_and_no_other_actions() {
        let cases = [
            (BindingProblem::UnknownKey, Refusal::Unusable),
            (BindingProblem::ModifierAsKey, Refusal::Unusable),
            (BindingProblem::Escape, Refusal::Escape),
            (BindingProblem::TypingKey, Refusal::TypingKey),
            (
                BindingProblem::Reserved(SystemShortcut::LockWorkstation),
                Refusal::Reserved,
            ),
            (
                BindingProblem::UsedBy(ShortcutAction::TapToToggle),
                Refusal::UsedBy(ShortcutKind::TapToToggle),
            ),
            (
                BindingProblem::UsedBy(ShortcutAction::PasteAgain),
                Refusal::UsedBy(ShortcutKind::PasteAgain),
            ),
        ];
        for (problem, refusal) in cases {
            let mut world = World::new(ModelStatus::Ready);
            world.drafts.shortcut_refusal = Some((ShortcutAction::HoldToTalk, problem));
            assert_eq!(
                setup_value(&world.facts()).hold,
                Recorder::Idle {
                    keys: Some(combo(
                        ShortcutBinding::HOLD_TO_TALK_DEFAULT,
                        &crate::keys::UNNAMED
                    )),
                    refusal: Some(refusal)
                },
                "{problem:?}"
            );
        }
        let mut world = World::new(ModelStatus::Ready);
        world.drafts.shortcut_refusal = Some((ShortcutAction::PasteAgain, BindingProblem::Escape));
        assert_eq!(
            setup_value(&world.facts()).hold,
            Recorder::Idle {
                keys: Some(combo(
                    ShortcutBinding::HOLD_TO_TALK_DEFAULT,
                    &crate::keys::UNNAMED
                )),
                refusal: None
            }
        );
    }

    #[test]
    fn stored_keys_refused_at_launch_say_why_until_keys_are_pressed_again() {
        let mut world = World::new(ModelStatus::Ready);
        world.settings.shortcuts.hold_to_talk = Some(ShortcutBinding::Key {
            key: KeyCode::ESCAPE,
            modifiers: Modifiers::NONE,
        });
        let invalid = ValidBindings::new(world.settings.shortcuts, None)
            .err()
            .unwrap_or_else(|| unreachable!("Escape alone is refused"));
        let mut facts = world.facts();
        facts.binding_problems = Some(invalid);
        let Recorder::Idle { refusal, .. } = setup_value(&facts).hold else {
            panic!("not listening")
        };
        assert_eq!(refusal, Some(Refusal::Escape));
        // Keys refused just now are what the recorder says.
        world.drafts.shortcut_refusal =
            Some((ShortcutAction::HoldToTalk, BindingProblem::TypingKey));
        let mut facts = world.facts();
        facts.binding_problems = Some(invalid);
        let Recorder::Idle { refusal, .. } = setup_value(&facts).hold else {
            panic!("not listening")
        };
        assert_eq!(refusal, Some(Refusal::TypingKey));
    }

    /// Setup's recorder and the Shortcuts screen's Hold to Talk recorder are one, in every state either can show.
    #[test]
    fn the_recorder_is_the_shortcuts_screens_hold_to_talk_recorder() {
        let escape_alone = ShortcutBinding::Key {
            key: KeyCode::ESCAPE,
            modifiers: Modifiers::NONE,
        };
        let mut worlds = Vec::new();
        for recording in [
            None,
            Some(ShortcutAction::HoldToTalk),
            Some(ShortcutAction::TapToToggle),
        ] {
            for refused in [
                None,
                Some((ShortcutAction::HoldToTalk, BindingProblem::TypingKey)),
                Some((
                    ShortcutAction::HoldToTalk,
                    BindingProblem::UsedBy(ShortcutAction::PasteAgain),
                )),
                Some((ShortcutAction::PasteAgain, BindingProblem::Escape)),
            ] {
                for stored in [None, Some(CTRL_F5), Some(escape_alone)] {
                    let mut world = World::new(ModelStatus::Ready);
                    world.recording = recording;
                    world.drafts.shortcut_refusal = refused;
                    world.settings.shortcuts.hold_to_talk = stored;
                    worlds.push(world);
                }
            }
        }
        for world in &worlds {
            let mut facts = world.facts();
            facts.binding_problems = ValidBindings::new(world.settings.shortcuts, None).err();
            assert_eq!(
                setup_value(&facts).hold,
                crate::screens::main_value(&facts).shortcuts.hold,
                "recording {:?}, refused {:?}, stored {:?}",
                world.recording,
                world.drafts.shortcut_refusal,
                world.settings.shortcuts.hold_to_talk
            );
        }
    }

    /// Setup coming forward for a new run of it fixes its place at the welcome, with the optional steps the facts
    /// call for at that moment. A model the store does not have is missing, though the engine has not said so yet.
    #[test]
    fn setup_coming_forward_fixes_its_steps_from_the_facts_then() {
        let cases = [
            (ModelStatus::Preparing, false, true),
            (ModelStatus::Preparing, true, false),
            (MISSING, false, true),
            (
                ModelStatus::Missing {
                    size: SIZE,
                    download: Download::Downloading { received: 7 },
                },
                false,
                true,
            ),
            (ModelStatus::Damaged { size: SIZE }, false, true),
            (ModelStatus::Ready, true, false),
            (ModelStatus::Failed(ModelProblem::CouldNotLoad), true, false),
            (ModelStatus::Failed(ModelProblem::Stopped), true, false),
        ];
        for (model, installed, has_step) in cases {
            let mut world = World::new(model);
            world.installed = installed;
            let steps = SetupSteps {
                model: has_step,
                microphone: false,
            };
            assert_eq!(
                setup_shown(&world.facts()),
                vec![to(steps, SetupStep::Welcome, "")],
                "{model:?}, installed {installed}"
            );
        }
        let mut blocked = World::new(ModelStatus::Ready);
        blocked.microphone = MicrophoneAccess::Blocked;
        let steps = SetupSteps {
            model: false,
            microphone: true,
        };
        assert_eq!(
            setup_shown(&blocked.facts()),
            vec![to(steps, SetupStep::Welcome, "")]
        );
    }

    /// Setup finished before and coming forward again (because the model is absent) opens at the first optional step
    /// the facts call for: the model's, then the microphone's (ruling A37). With neither, at the welcome.
    #[test]
    fn setup_finished_before_opens_at_the_first_step_the_facts_call_for() {
        let cases = [
            (MISSING, MicrophoneAccess::Unknown, SetupStep::Model),
            (MISSING, MicrophoneAccess::Blocked, SetupStep::Model),
            (
                ModelStatus::Damaged { size: SIZE },
                MicrophoneAccess::Blocked,
                SetupStep::Model,
            ),
            (
                ModelStatus::Ready,
                MicrophoneAccess::Blocked,
                SetupStep::Microphone,
            ),
            (
                ModelStatus::Ready,
                MicrophoneAccess::Unknown,
                SetupStep::Welcome,
            ),
            (
                ModelStatus::Ready,
                MicrophoneAccess::Allowed,
                SetupStep::Welcome,
            ),
        ];
        for (model, microphone, step) in cases {
            let mut world = World::new(model);
            world.settings.setup_completed = true;
            world.microphone = microphone;
            let steps = SetupSteps {
                model: !world.installed,
                microphone: microphone == MicrophoneAccess::Blocked,
            };
            assert_eq!(
                setup_shown(&world.facts()),
                vec![to(steps, step, "")],
                "{model:?}, {microphone:?}"
            );
        }
    }

    /// Setup already begun in this run keeps its place when it comes forward again, whatever the facts say now.
    #[test]
    fn setup_coming_forward_again_keeps_its_place() {
        let world = World::new(MISSING).at(ALL, SetupStep::Shortcut, "Hello");
        assert_eq!(setup_shown(&world.facts()), Vec::new());
    }

    #[test]
    fn next_from_the_welcome_fixes_the_steps_the_facts_called_for() {
        let world = World::new(MISSING);
        let steps = SetupSteps {
            model: true,
            microphone: false,
        };
        assert_eq!(
            world.effects(SetupAction::Next),
            vec![to(steps, SetupStep::Model, "")]
        );
        let ready = World::new(ModelStatus::Ready);
        let none = SetupSteps {
            model: false,
            microphone: false,
        };
        assert_eq!(
            ready.effects(SetupAction::Next),
            vec![to(none, SetupStep::Shortcut, "")]
        );
    }

    #[test]
    fn next_and_back_walk_the_setups_steps_and_stop_at_either_end() {
        let walk = [
            SetupStep::Welcome,
            SetupStep::Model,
            SetupStep::Microphone,
            SetupStep::Shortcut,
            SetupStep::Test,
        ];
        for pair in walk.windows(2) {
            let forward = World::new(ModelStatus::Ready).at(ALL, pair[0], "kept");
            assert_eq!(
                forward.effects(SetupAction::Next),
                vec![to(ALL, pair[1], "kept")]
            );
            let back = World::new(ModelStatus::Ready).at(ALL, pair[1], "kept");
            assert_eq!(
                back.effects(SetupAction::Back),
                vec![to(ALL, pair[0], "kept")]
            );
        }
        let last = World::new(ModelStatus::Ready).at(ALL, SetupStep::Test, "");
        assert_eq!(last.effects(SetupAction::Next), Vec::new());
        let first = World::new(ModelStatus::Ready).at(ALL, SetupStep::Welcome, "");
        assert_eq!(first.effects(SetupAction::Back), Vec::new());
        // A setup without the optional steps skips them both ways.
        let none = SetupSteps {
            model: false,
            microphone: false,
        };
        let welcome = World::new(MISSING).at(none, SetupStep::Welcome, "");
        assert_eq!(
            welcome.effects(SetupAction::Next),
            vec![to(none, SetupStep::Shortcut, "")]
        );
        let shortcut = World::new(MISSING).at(none, SetupStep::Shortcut, "");
        assert_eq!(
            shortcut.effects(SetupAction::Back),
            vec![to(none, SetupStep::Welcome, "")]
        );
    }

    #[test]
    fn leaving_the_shortcut_step_while_its_recorder_listens_stops_it() {
        for action in [SetupAction::Next, SetupAction::Back] {
            let mut world = World::new(ModelStatus::Ready).at(ALL, SetupStep::Shortcut, "");
            world.recording = Some(ShortcutAction::HoldToTalk);
            let effects = world.effects(action.clone());
            assert_eq!(
                effects.first(),
                Some(&Effect::Keyboard(KeyboardOp::CancelRecording)),
                "{action:?}"
            );
            assert_eq!(effects.len(), 2, "{action:?}: {effects:?}");
            // The main window's recorder for another action is left alone.
            world.recording = Some(ShortcutAction::PasteAgain);
            assert_eq!(world.effects(action.clone()).len(), 1, "{action:?}");
        }
    }

    /// Whatever the model's state, the step's Download downloads and its Retry loads the model again (the window
    /// offers each where it is the remedy, ruling A31).
    #[test]
    fn the_models_actions_download_and_retry() {
        for model in [
            MISSING,
            ModelStatus::Damaged { size: SIZE },
            ModelStatus::Failed(ModelProblem::CouldNotLoad),
            ModelStatus::Failed(ModelProblem::Stopped),
            ModelStatus::Preparing,
            ModelStatus::Ready,
        ] {
            let world = World::new(model).at(ALL, SetupStep::Model, "");
            assert_eq!(
                world.effects(SetupAction::Download),
                vec![Effect::DownloadStart],
                "{model:?}"
            );
            assert_eq!(
                world.effects(SetupAction::RetryModel),
                vec![Effect::PrepareEngine],
                "{model:?}"
            );
        }
    }

    #[test]
    fn the_microphone_button_opens_windows_privacy_page() {
        let world = World::new(ModelStatus::Ready).at(ALL, SetupStep::Microphone, "");
        assert_eq!(
            world.effects(SetupAction::OpenMicrophoneSettings),
            vec![Effect::OpenPage(Page::MicrophonePrivacy)]
        );
    }

    #[test]
    fn the_recorder_records_cancels_and_resets_hold_to_talk() {
        let mut world = World::new(ModelStatus::Ready).at(ALL, SetupStep::Shortcut, "");
        assert_eq!(
            world.effects(SetupAction::RecordShortcut),
            vec![Effect::Keyboard(KeyboardOp::Record(
                ShortcutAction::HoldToTalk
            ))]
        );
        let reset = Effect::Keyboard(KeyboardOp::SetBinding(
            ShortcutAction::HoldToTalk,
            Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT),
        ));
        assert_eq!(
            world.effects(SetupAction::ResetShortcut),
            vec![reset.clone()]
        );
        // Not listening: nothing to cancel.
        assert_eq!(world.effects(SetupAction::CancelRecording), Vec::new());
        world.recording = Some(ShortcutAction::HoldToTalk);
        let cancel = Effect::Keyboard(KeyboardOp::CancelRecording);
        assert_eq!(
            world.effects(SetupAction::CancelRecording),
            vec![cancel.clone()]
        );
        assert_eq!(
            world.effects(SetupAction::ResetShortcut),
            vec![cancel, reset]
        );
        world.recording = Some(ShortcutAction::TapToToggle);
        assert_eq!(world.effects(SetupAction::CancelRecording), Vec::new());
    }

    #[test]
    fn the_test_text_is_a_draft_at_the_step_showing() {
        let world = World::new(ModelStatus::Ready).at(ALL, SetupStep::Test, "Hel");
        assert_eq!(
            world.effects(SetupAction::EditTestText("Hello".to_owned())),
            vec![to(ALL, SetupStep::Test, "Hello")]
        );
    }

    /// Closed and forgotten first, recorded last: a record that cannot be written ends the list, and must not keep
    /// setup open (ruling A38).
    #[test]
    fn finishing_closes_setup_forgets_its_place_and_records_it_done() {
        let world = World::new(ModelStatus::Ready).at(ALL, SetupStep::Test, "Hello");
        assert_eq!(
            world.effects(SetupAction::Finish),
            vec![
                Effect::CloseSetup,
                Effect::Draft(DraftChange::Setup(None)),
                Effect::Settings(SettingsChange::SetupCompleted(true)),
            ]
        );
    }
}
