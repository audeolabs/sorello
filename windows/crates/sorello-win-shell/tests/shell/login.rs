use sorello_win_shell::{
    LoginItemProblem, LoginItemState, REG_BINARY, REG_SZ, RUN_COMMAND_LIMIT, RegistryValue,
    RunCommandError, login_item_state, run_command,
};

const EXE: &str = r"C:\Tools\Sorello\Sorello.exe";

/// A REG_SZ value as Windows stores it: UTF-16 LE with a terminating NUL.
fn reg_sz(text: &str) -> RegistryValue {
    let data = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    RegistryValue::Present { kind: REG_SZ, data }
}

fn approved(bytes: &[u8]) -> RegistryValue {
    RegistryValue::Present {
        kind: REG_BINARY,
        data: bytes.to_vec(),
    }
}

fn state(run: &RegistryValue, startup: &RegistryValue) -> LoginItemState {
    login_item_state(run, startup, Some(EXE))
}

// run_command

#[test]
fn the_command_is_the_quoted_path_then_login() {
    assert_eq!(
        run_command(EXE).unwrap(),
        r#""C:\Tools\Sorello\Sorello.exe" --login"#
    );
    assert_eq!(
        run_command(r"C:\Program Files\Sorello Dev\Sorello Dev.exe").unwrap(),
        r#""C:\Program Files\Sorello Dev\Sorello Dev.exe" --login"#
    );
}

#[test]
fn a_relative_path_cannot_be_registered() {
    for path in ["Sorello.exe", r"C:Sorello.exe", r"\Tools\Sorello.exe"] {
        assert_eq!(
            run_command(path),
            Err(RunCommandError::NotAbsolute),
            "{path}"
        );
    }
}

#[test]
fn quotes_and_control_characters_cannot_be_carried() {
    for path in [
        r#"C:\a"b\Sorello.exe"#,
        "C:\\a\nb\\Sorello.exe",
        "C:\\a\0\\Sorello.exe",
        "C:\\a\u{7f}\\S.exe",
    ] {
        assert_eq!(
            run_command(path),
            Err(RunCommandError::Unrepresentable),
            "{path:?}"
        );
    }
}

#[test]
fn the_command_may_be_exactly_260_units_and_no_more() {
    // `"` + path + `" --login` is the path plus 10 units.
    let fits = format!(r"C:\{}", "a".repeat(RUN_COMMAND_LIMIT - 10 - 3));
    assert_eq!(
        run_command(&fits).unwrap().encode_utf16().count(),
        RUN_COMMAND_LIMIT
    );
    let over = format!(r"C:\{}", "a".repeat(RUN_COMMAND_LIMIT - 10 - 2));
    assert_eq!(
        run_command(&over),
        Err(RunCommandError::TooLong { utf16_units: 261 })
    );
}

#[test]
fn length_is_counted_in_utf16_units() {
    // U+1F600 is two UTF-16 units.
    let path = format!(r"C:\{}", "\u{1F600}".repeat(124));
    assert_eq!(
        run_command(&path),
        Err(RunCommandError::TooLong { utf16_units: 261 })
    );
}

// login_item_state

#[test]
fn our_value_allowed_in_startup_apps_is_on() {
    let run = reg_sz(&run_command(EXE).unwrap());
    assert_eq!(state(&run, &RegistryValue::Missing), LoginItemState::On);
    assert_eq!(
        state(&run, &approved(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
        LoginItemState::On
    );
    assert_eq!(state(&run, &approved(&[6])), LoginItemState::On);
    assert_eq!(state(&run, &approved(&[])), LoginItemState::On);
    assert_eq!(
        state(
            &run,
            &RegistryValue::Present {
                kind: REG_SZ,
                data: vec![3, 0]
            }
        ),
        LoginItemState::On
    );
}

#[test]
fn our_value_turned_off_in_startup_apps_is_off_in_startup_apps() {
    let run = reg_sz(&run_command(EXE).unwrap());
    assert_eq!(
        state(&run, &approved(&[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8])),
        LoginItemState::OffInStartupApps
    );
    assert_eq!(
        state(&run, &approved(&[1])),
        LoginItemState::OffInStartupApps
    );
}

#[test]
fn no_value_is_off_whatever_startup_apps_says() {
    assert_eq!(
        state(&RegistryValue::Missing, &RegistryValue::Missing),
        LoginItemState::Off
    );
    assert_eq!(
        state(&RegistryValue::Missing, &approved(&[3])),
        LoginItemState::Off
    );
    assert_eq!(
        state(&RegistryValue::Missing, &RegistryValue::Unreadable),
        LoginItemState::Off
    );
}

#[test]
fn a_value_for_another_path_is_off() {
    let moved = reg_sz(r#""D:\Old\Sorello.exe" --login"#);
    assert_eq!(state(&moved, &RegistryValue::Missing), LoginItemState::Off);
    assert_eq!(state(&moved, &approved(&[3])), LoginItemState::Off);
}

#[test]
fn the_path_is_compared_without_regard_to_case() {
    let run = reg_sz(r#""c:\TOOLS\sorello\SORELLO.EXE" --login"#);
    assert_eq!(state(&run, &RegistryValue::Missing), LoginItemState::On);
    let accented = r"C:\Ünïcode\Sorello.exe";
    let run = reg_sz(r#""C:\üNÏCODE\sorello.exe" --login"#);
    assert_eq!(
        login_item_state(&run, &RegistryValue::Missing, Some(accented)),
        LoginItemState::On
    );
}

#[test]
fn the_program_name_is_read_as_windows_reads_argv0() {
    // Unquoted, ending at a space.
    assert_eq!(
        state(
            &reg_sz(r"C:\Tools\Sorello\Sorello.exe --login"),
            &RegistryValue::Missing
        ),
        LoginItemState::On
    );
    // Unquoted, ending at a tab.
    assert_eq!(
        state(
            &reg_sz("C:\\Tools\\Sorello\\Sorello.exe\t--login"),
            &RegistryValue::Missing
        ),
        LoginItemState::On
    );
    // Quotes may surround any part, and are dropped.
    assert_eq!(
        state(
            &reg_sz(r#"C:\"Tools"\Sorello\Sorello.exe"#),
            &RegistryValue::Missing
        ),
        LoginItemState::On
    );
    // Without --login it still names this executable.
    assert_eq!(
        state(&reg_sz(&format!("\"{EXE}\"")), &RegistryValue::Missing),
        LoginItemState::On
    );
    // A path with a space, unquoted, names a different program.
    let spaced = r"C:\Program Files\Sorello\Sorello.exe";
    let run = reg_sz(r"C:\Program Files\Sorello\Sorello.exe --login");
    assert_eq!(
        login_item_state(&run, &RegistryValue::Missing, Some(spaced)),
        LoginItemState::Off
    );
    // A leading space makes the program name empty.
    assert_eq!(
        state(&reg_sz(&format!(" \"{EXE}\"")), &RegistryValue::Missing),
        LoginItemState::Off
    );
}

#[test]
fn a_value_that_is_not_a_readable_string_is_off() {
    let expand = RegistryValue::Present {
        kind: 2,
        data: reg_bytes(&run_command(EXE).unwrap()),
    };
    assert_eq!(state(&expand, &RegistryValue::Missing), LoginItemState::Off);
    let odd = RegistryValue::Present {
        kind: REG_SZ,
        data: vec![0x22, 0, 0x43],
    };
    assert_eq!(state(&odd, &RegistryValue::Missing), LoginItemState::Off);
    let lone_surrogate = RegistryValue::Present {
        kind: REG_SZ,
        data: vec![0x00, 0xD8, 0x41, 0x00],
    };
    assert_eq!(
        state(&lone_surrogate, &RegistryValue::Missing),
        LoginItemState::Off
    );
}

#[test]
fn a_string_without_its_terminator_and_with_extra_nuls_reads_to_the_first_nul() {
    let mut data = reg_bytes(&run_command(EXE).unwrap());
    let unterminated = RegistryValue::Present {
        kind: REG_SZ,
        data: data.clone(),
    };
    assert_eq!(
        state(&unterminated, &RegistryValue::Missing),
        LoginItemState::On
    );
    data.extend([0, 0, b'x', 0, 0, 0]);
    let trailing = RegistryValue::Present { kind: REG_SZ, data };
    assert_eq!(
        state(&trailing, &RegistryValue::Missing),
        LoginItemState::On
    );
}

fn reg_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn an_unreadable_value_that_matters_is_unavailable() {
    let unreadable = LoginItemState::Unavailable(LoginItemProblem::RegistryUnreadable);
    assert_eq!(
        state(&RegistryValue::Unreadable, &RegistryValue::Missing),
        unreadable
    );
    let ours = reg_sz(&run_command(EXE).unwrap());
    assert_eq!(state(&ours, &RegistryValue::Unreadable), unreadable);
}

#[test]
fn an_executable_that_cannot_be_registered_is_unavailable_whatever_the_registry_says() {
    let ours = reg_sz(&run_command(EXE).unwrap());
    assert_eq!(
        login_item_state(&ours, &RegistryValue::Missing, None),
        LoginItemState::Unavailable(LoginItemProblem::ExecutableUnknown)
    );
    let long = format!(r"C:\{}", "a".repeat(300));
    assert_eq!(
        login_item_state(
            &RegistryValue::Missing,
            &RegistryValue::Missing,
            Some(&long)
        ),
        LoginItemState::Unavailable(LoginItemProblem::PathUnrepresentable(
            RunCommandError::TooLong { utf16_units: 313 }
        ))
    );
    assert_eq!(
        login_item_state(
            &RegistryValue::Unreadable,
            &RegistryValue::Missing,
            Some("Sorello.exe")
        ),
        LoginItemState::Unavailable(LoginItemProblem::PathUnrepresentable(
            RunCommandError::NotAbsolute
        ))
    );
}
