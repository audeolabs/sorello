use sorello_win_shell::{EnvironmentError, environment_strings};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[test]
fn a_name_and_value_become_utf16_each_with_one_terminator() {
    let (name, value) = environment_strings("RUNE_PERF", "0").unwrap();
    assert_eq!(name, wide("RUNE_PERF"));
    assert_eq!(value, [u16::from(b'0'), 0]);
    assert_eq!(name.iter().filter(|&&unit| unit == 0).count(), 1);
    assert_eq!(name.last(), Some(&0));
}

#[test]
fn text_beyond_ascii_is_encoded_as_utf16() {
    let (name, value) = environment_strings("É_NAME", "é𝄞").unwrap();
    assert_eq!(name, wide("É_NAME"));
    // é is one unit; the clef is a surrogate pair.
    assert_eq!(value, [0x00E9, 0xD834, 0xDD1E, 0]);
}

#[test]
fn an_empty_value_is_kept_not_turned_into_a_deletion() {
    let (_, value) = environment_strings("NAME", "").unwrap();
    assert_eq!(value, [0]);
}

#[test]
fn an_empty_name_is_refused() {
    assert_eq!(
        environment_strings("", "0"),
        Err(EnvironmentError::EmptyName)
    );
}

#[test]
fn an_equals_sign_in_the_name_is_refused_but_not_in_the_value() {
    for name in ["A=B", "=C:", "NAME="] {
        assert_eq!(
            environment_strings(name, "0"),
            Err(EnvironmentError::EqualsInName),
            "{name}"
        );
    }
    assert!(environment_strings("NAME", "a=b").is_ok());
}

#[test]
fn a_nul_in_the_name_or_the_value_is_refused() {
    assert_eq!(
        environment_strings("RUNE\0PERF", "0"),
        Err(EnvironmentError::Nul)
    );
    assert_eq!(
        environment_strings("RUNE_PERF", "0\0x"),
        Err(EnvironmentError::Nul)
    );
    assert_eq!(environment_strings("\0", ""), Err(EnvironmentError::Nul));
}

#[test]
fn a_name_alone_is_encoded_and_refused_as_the_setter_refuses_it() {
    use sorello_win_shell::environment_name;
    assert_eq!(environment_name("RUNE_PERF").unwrap(), wide("RUNE_PERF"));
    assert_eq!(environment_name("rune_perf").unwrap(), wide("rune_perf"));
    assert_eq!(environment_name(""), Err(EnvironmentError::EmptyName));
    assert_eq!(environment_name("A=B"), Err(EnvironmentError::EqualsInName));
    assert_eq!(environment_name("A\0B"), Err(EnvironmentError::Nul));
    for name in ["", "A=B", "A\0B", "RUNE_PERF"] {
        assert_eq!(
            environment_name(name).map(|_| ()),
            environment_strings(name, "0").map(|_| ()),
            "{name:?}"
        );
    }
}
