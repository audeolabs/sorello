use sorello_win_shell::free_space_directory;

#[test]
fn a_folder_is_asked_about_with_one_trailing_backslash() {
    assert_eq!(
        free_space_directory(r"C:\Users\someone\AppData\Local\Sorello Dev"),
        Some(r"C:\Users\someone\AppData\Local\Sorello Dev\".to_owned())
    );
    assert_eq!(
        free_space_directory(r"D:\Models\"),
        Some(r"D:\Models\".to_owned()),
        "a trailing separator is not doubled"
    );
    assert_eq!(free_space_directory(r"C:\"), Some(r"C:\".to_owned()));
    assert_eq!(
        free_space_directory("C:/data/"),
        Some("C:/data/".to_owned())
    );
}

#[test]
fn a_unc_share_gets_the_trailing_backslash_windows_requires() {
    assert_eq!(
        free_space_directory(r"\\server\share"),
        Some(r"\\server\share\".to_owned())
    );
    assert_eq!(
        free_space_directory(r"\\?\C:\Sorello"),
        Some(r"\\?\C:\Sorello\".to_owned())
    );
}

#[test]
fn a_path_that_is_not_absolute_is_not_asked_about() {
    for relative in ["", "Sorello", r"C:Sorello", r"\Sorello", "C:"] {
        assert_eq!(free_space_directory(relative), None, "{relative:?}");
    }
}

#[test]
fn a_path_holding_nul_is_not_asked_about() {
    assert_eq!(free_space_directory("C:\\a\0b"), None);
}
