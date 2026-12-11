//! The pure parts of the download's connection: the header block a request sends, and reading `Content-Length`.
//! The connection itself is in the Win32 half.

/// Why a request's headers cannot be sent as given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct BadHeader;

/// The headers as one block, each `Name: value` followed by CRLF, in the order given. Refused when a name is empty or
/// holds anything but RFC 9110 token characters, or a value holds CR, LF or NUL: a header must never be able to add
/// another.
pub(crate) fn header_block(headers: &[(&str, String)]) -> Result<String, BadHeader> {
    let mut block = String::new();
    for (name, value) in headers {
        if name.is_empty() || !name.bytes().all(is_token_byte) {
            return Err(BadHeader);
        }
        if value.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
            return Err(BadHeader);
        }
        block.push_str(name);
        block.push_str(": ");
        block.push_str(value);
        block.push_str("\r\n");
    }
    Ok(block)
}

/// RFC 9110 `tchar`.
fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// A `Content-Length` value, when it is a whole number: ASCII digits only, surrounding spaces allowed.
pub(crate) fn content_length(text: &str) -> Option<u64> {
    let digits = text.trim_matches(|c| c == ' ' || c == '\t');
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_become_one_crlf_block_in_order() {
        let headers = [
            ("User-Agent", "Sorello/0.0.2".to_owned()),
            ("Accept-Language", "en".to_owned()),
            ("Range", "bytes=10-".to_owned()),
        ];
        assert_eq!(
            header_block(&headers),
            Ok(
                "User-Agent: Sorello/0.0.2\r\nAccept-Language: en\r\nRange: bytes=10-\r\n"
                    .to_owned()
            )
        );
        assert_eq!(header_block(&[]), Ok(String::new()));
    }

    #[test]
    fn a_header_that_could_smuggle_another_is_refused() {
        for (name, value) in [
            ("Range", "bytes=0-\r\nCookie: a=b"),
            ("Range", "x\ny"),
            ("Range", "x\0"),
            ("Bad Name", "x"),
            ("Bad:Name", "x"),
            ("", "x"),
            ("Ränge", "x"),
        ] {
            assert_eq!(
                header_block(&[(name, value.to_owned())]),
                Err(BadHeader),
                "{name:?} {value:?}"
            );
        }
    }

    #[test]
    fn content_length_is_a_whole_number_or_nothing() {
        assert_eq!(content_length("105299804"), Some(105_299_804));
        assert_eq!(content_length(" 0 "), Some(0));
        assert_eq!(content_length("18446744073709551615"), Some(u64::MAX));
        for bad in [
            "",
            " ",
            "-1",
            "+1",
            "1.0",
            "1e3",
            "12 34",
            "18446744073709551616",
            "0x10",
            "１",
        ] {
            assert_eq!(content_length(bad), None, "{bad:?}");
        }
    }
}
