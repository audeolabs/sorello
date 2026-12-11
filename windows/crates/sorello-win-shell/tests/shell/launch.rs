use std::ffi::OsString;

use sorello_win_shell::{FirstWindow, LaunchKind, first_window, launch_kind};

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

#[test]
fn login_is_any_argument_after_the_program_that_is_exactly_dash_dash_login() {
    assert_eq!(
        launch_kind(args(&["Sorello.exe", "--login"])),
        LaunchKind::AtLogin
    );
    assert_eq!(
        launch_kind(args(&["Sorello.exe", "--other", "--login"])),
        LaunchKind::AtLogin
    );
}

#[test]
fn anything_else_is_a_launch_by_the_user() {
    assert_eq!(launch_kind(args(&[])), LaunchKind::ByUser);
    assert_eq!(launch_kind(args(&["Sorello.exe"])), LaunchKind::ByUser);
    assert_eq!(
        launch_kind(args(&["--login"])),
        LaunchKind::ByUser,
        "the program name is not an argument"
    );
    for near in ["--LOGIN", "-login", "--login=1", " --login", "login"] {
        assert_eq!(
            launch_kind(args(&["Sorello.exe", near])),
            LaunchKind::ByUser,
            "{near}"
        );
    }
}

#[test]
fn setup_wins_then_a_user_launch_opens_the_main_window_and_login_opens_nothing() {
    assert_eq!(first_window(LaunchKind::ByUser, true), FirstWindow::Setup);
    assert_eq!(first_window(LaunchKind::AtLogin, true), FirstWindow::Setup);
    assert_eq!(first_window(LaunchKind::ByUser, false), FirstWindow::Main);
    assert_eq!(first_window(LaunchKind::AtLogin, false), FirstWindow::None);
}
