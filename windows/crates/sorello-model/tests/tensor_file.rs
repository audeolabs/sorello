//! The tensor file's container (part 1, 2.1, ruling E5) and the views the engine reads tensors through.

mod common;

use common::{safetensors, safetensors_raw, tiny_tensors};
use sorello_model::{Dtype, FORMAT, TensorError, TensorFile, TensorFileError};

fn parsed() -> TensorFile {
    TensorFile::parse(tiny_tensors(FORMAT)).unwrap()
}

#[test]
fn a_valid_file_gives_every_tensor_with_its_dtype_shape_and_values() {
    let file = parsed();
    assert_eq!(file.len(), 4);
    assert!(!file.is_empty());
    assert_eq!(file.metadata("format"), Some(FORMAT));
    assert_eq!(file.metadata("other"), None);
    assert_eq!(
        file.names().collect::<Vec<_>>(),
        ["front.window", "layer.codes", "layer.norm", "layer.counter"]
    );

    let window = file.tensor("front.window").unwrap();
    assert_eq!(window.name(), "front.window");
    assert_eq!(
        (window.dtype(), window.shape(), window.len()),
        (Dtype::F32, &[3usize][..], 3)
    );
    assert_eq!(
        window.f32s().unwrap().collect::<Vec<_>>(),
        [1.5, -2.0, 0.25]
    );
    assert_eq!(window.bytes().len(), 12);

    let codes = file.tensor("layer.codes").unwrap();
    assert_eq!(codes.u8s().unwrap(), [0b1001, 0xff, 0x00, 0x80]);
    assert_eq!(codes.shape(), [2, 2]);

    // F16 comes out as bits, unwidened.
    let norm = file.tensor("layer.norm").unwrap();
    let bits = norm.f16_bits().unwrap();
    assert_eq!(bits.len(), 4);
    assert_eq!(bits.collect::<Vec<_>>(), [0x3c00, 0xc000, 0x0001, 0x7bff]);

    // A 0-dimensional tensor has one element.
    let counter = file.tensor("layer.counter").unwrap();
    assert_eq!((counter.shape(), counter.len()), (&[][..], 1));
    assert_eq!(counter.i64s().unwrap().collect::<Vec<_>>(), [-7]);
}

#[test]
fn a_view_refuses_another_dtype_or_shape_and_names_the_tensor() {
    let file = parsed();
    assert_eq!(
        file.tensor("absent").unwrap_err(),
        TensorError::Missing {
            name: "absent".into()
        }
    );
    let norm = file.tensor("layer.norm").unwrap();
    assert_eq!(
        norm.f32s().err(),
        Some(TensorError::WrongDtype {
            name: "layer.norm".into(),
            expected: Dtype::F32,
            found: Dtype::F16
        })
    );
    assert!(norm.u8s().is_err() && norm.i64s().is_err());
    assert!(norm.expect(Dtype::F16, &[4]).is_ok());
    assert_eq!(
        norm.expect(Dtype::F16, &[2, 2]).unwrap_err(),
        TensorError::WrongShape {
            name: "layer.norm".into(),
            expected: vec![2, 2],
            found: vec![4]
        }
    );
    assert_eq!(
        norm.expect(Dtype::U8, &[2, 2]).unwrap_err(),
        TensorError::WrongDtype {
            name: "layer.norm".into(),
            expected: Dtype::U8,
            found: Dtype::F16
        }
    );
}

#[test]
fn values_at_offsets_aligned_only_to_four_read_correctly() {
    // Data starts after an 8-byte length and a header of any length; a tensor 4 bytes in holds an F64-wide value
    // at an offset that is not 8-aligned.
    let mut data = vec![0u8; 4];
    data.extend_from_slice(&i64::MIN.to_le_bytes());
    let header = r#"{"pad":{"dtype":"F32","shape":[1],"data_offsets":[0,4]},"x":{"dtype":"I64","shape":[1],"data_offsets":[4,12]}}"#;
    let file = TensorFile::parse(safetensors_raw(header, &data)).unwrap();
    assert_eq!(
        file.tensor("x")
            .unwrap()
            .i64s()
            .unwrap()
            .collect::<Vec<_>>(),
        [i64::MIN]
    );
}

#[test]
fn trailing_whitespace_and_gaps_are_allowed() {
    let header = r#"{"a":{"dtype":"U8","shape":[2],"data_offsets":[0,2]},"b":{"dtype":"U8","shape":[1],"data_offsets":[4,5]}}      "#;
    let file = TensorFile::parse(safetensors_raw(header, &[1, 2, 9, 9, 3, 9])).unwrap();
    assert_eq!(file.tensor("b").unwrap().u8s().unwrap(), [3]);
}

fn refused(header: &str, data: &[u8]) -> TensorFileError {
    TensorFile::parse(safetensors_raw(header, data)).unwrap_err()
}

#[test]
fn the_length_and_header_must_fit_the_file() {
    assert_eq!(
        TensorFile::parse(vec![1, 2, 3]).unwrap_err(),
        TensorFileError::TooShort
    );
    assert_eq!(
        TensorFile::parse(Vec::new()).unwrap_err(),
        TensorFileError::TooShort
    );
    let mut overflow = u64::MAX.to_le_bytes().to_vec();
    overflow.extend_from_slice(b"{}");
    assert_eq!(
        TensorFile::parse(overflow).unwrap_err(),
        TensorFileError::HeaderOutOfBounds
    );
    let mut long = 100u64.to_le_bytes().to_vec();
    long.extend_from_slice(b"{}");
    assert_eq!(
        TensorFile::parse(long).unwrap_err(),
        TensorFileError::HeaderOutOfBounds
    );
    assert_eq!(refused("{not json", &[]), TensorFileError::HeaderNotJson);
    assert_eq!(
        TensorFile::parse(safetensors_raw("", &[])).unwrap_err(),
        TensorFileError::HeaderNotJson
    );
    let mut not_utf8 = 2u64.to_le_bytes().to_vec();
    not_utf8.extend_from_slice(&[0xff, 0xfe]);
    assert_eq!(
        TensorFile::parse(not_utf8).unwrap_err(),
        TensorFileError::HeaderNotJson
    );
    assert_eq!(refused("[]", &[]), TensorFileError::HeaderNotObject);
    assert_eq!(
        refused(r#"{"__metadata__": "x"}"#, &[]),
        TensorFileError::BadMetadata
    );
}

#[test]
fn a_duplicate_key_is_refused_at_any_level() {
    let entry = r#"{"dtype":"U8","shape":[1],"data_offsets":[0,1]}"#;
    assert_eq!(
        refused(&format!(r#"{{"a":{entry},"a":{entry}}}"#), &[0]),
        TensorFileError::DuplicateKey
    );
    assert_eq!(
        refused(
            r#"{"a":{"dtype":"U8","dtype":"U8","shape":[1],"data_offsets":[0,1]}}"#,
            &[0]
        ),
        TensorFileError::DuplicateKey
    );
    assert_eq!(
        refused(r#"{"__metadata__":{"format":"x","format":"y"}}"#, &[]),
        TensorFileError::DuplicateKey
    );
}

#[test]
fn non_string_metadata_values_are_ignored() {
    let file = TensorFile::parse(safetensors_raw(
        r#"{"__metadata__":{"format":"f","n":3}}"#,
        &[],
    ))
    .unwrap();
    assert_eq!(
        (file.metadata("format"), file.metadata("n"), file.len()),
        (Some("f"), None, 0)
    );
    assert!(file.is_empty());
}

#[test]
fn every_entry_must_be_well_formed() {
    let bad = |entry: &str| refused(&format!(r#"{{"t":{entry}}}"#), &[0; 16]);
    let named = TensorFileError::BadEntry { name: "t".into() };
    for entry in [
        r#""not an object""#,
        r#"{"dtype":"BF16","shape":[1],"data_offsets":[0,2]}"#,
        r#"{"dtype":"U8","shape":[-1],"data_offsets":[0,1]}"#,
        r#"{"dtype":"U8","shape":[1.0],"data_offsets":[0,1]}"#,
        r#"{"dtype":"U8","shape":"1","data_offsets":[0,1]}"#,
        r#"{"dtype":"U8","data_offsets":[0,1]}"#,
        r#"{"dtype":"U8","shape":[1],"data_offsets":[0,1,2]}"#,
        r#"{"dtype":"U8","shape":[1],"data_offsets":[0]}"#,
        r#"{"dtype":"U8","shape":[1],"data_offsets":[-1,0]}"#,
        r#"{"shape":[1],"data_offsets":[0,1]}"#,
    ] {
        assert_eq!(bad(entry), named, "{entry}");
    }
    let out_of_range = TensorFileError::OutOfRange { name: "t".into() };
    assert_eq!(
        bad(r#"{"dtype":"U8","shape":[0],"data_offsets":[2,1]}"#),
        out_of_range
    );
    assert_eq!(
        bad(r#"{"dtype":"U8","shape":[1],"data_offsets":[16,17]}"#),
        out_of_range
    );
    let size = TensorFileError::SizeMismatch { name: "t".into() };
    assert_eq!(
        bad(r#"{"dtype":"F32","shape":[2],"data_offsets":[0,4]}"#),
        size
    );
    assert_eq!(
        bad(r#"{"dtype":"F16","shape":[],"data_offsets":[0,4]}"#),
        size
    );
    assert_eq!(
        bad(r#"{"dtype":"I64","shape":[4294967296,4294967296],"data_offsets":[0,8]}"#),
        size,
        "an element count that overflows"
    );
}

#[test]
fn overlapping_ranges_are_refused() {
    let header = r#"{"a":{"dtype":"U8","shape":[4],"data_offsets":[0,4]},"b":{"dtype":"U8","shape":[2],"data_offsets":[3,5]}}"#;
    assert_eq!(
        refused(header, &[0; 8]),
        TensorFileError::Overlap { name: "b".into() }
    );
    // Empty tensors overlap nothing.
    let empty = r#"{"a":{"dtype":"U8","shape":[4],"data_offsets":[0,4]},"b":{"dtype":"U8","shape":[0],"data_offsets":[4,4]}}"#;
    assert!(TensorFile::parse(safetensors_raw(empty, &[0; 4])).is_ok());
}

#[test]
fn no_input_makes_the_parser_panic() {
    // Deterministic mutations of a valid file: every byte flipped, and every truncation.
    let valid = safetensors(
        &[
            ("a", "F32", &[2], vec![0; 8]),
            ("b", "U8", &[3], vec![1, 2, 3]),
        ],
        FORMAT,
    );
    for i in 0..valid.len() {
        for flip in [0x01u8, 0x80, 0xff] {
            let mut bytes = valid.clone();
            bytes[i] ^= flip;
            let _ = TensorFile::parse(bytes);
        }
        let _ = TensorFile::parse(valid[..i].to_vec());
    }
}

// ---------------------------------------------------------------------------------------------------------------
// A hostile header. The tensor file comes from a download; whatever it says, parsing answers an error
// and never panics, reads out of bounds or allocates more than the file's own size.

#[test]
fn a_header_length_at_the_edges_of_the_file_is_judged_exactly() {
    // Exactly the rest of the file: allowed. One more: out of bounds. 2^64 - 8 would overflow `+ 8`.
    let header = "{}";
    let mut exact = (header.len() as u64).to_le_bytes().to_vec();
    exact.extend_from_slice(header.as_bytes());
    assert!(TensorFile::parse(exact).is_ok());
    let mut one_over = (header.len() as u64 + 1).to_le_bytes().to_vec();
    one_over.extend_from_slice(header.as_bytes());
    assert_eq!(
        TensorFile::parse(one_over).unwrap_err(),
        TensorFileError::HeaderOutOfBounds
    );
    for length in [u64::MAX - 7, u64::MAX - 8, 1 << 63] {
        let mut bytes = length.to_le_bytes().to_vec();
        bytes.extend_from_slice(header.as_bytes());
        assert_eq!(
            TensorFile::parse(bytes).unwrap_err(),
            TensorFileError::HeaderOutOfBounds,
            "{length}"
        );
    }
}

#[test]
fn offsets_past_the_end_or_out_of_order_are_out_of_range() {
    let out_of_range = TensorFileError::OutOfRange { name: "t".into() };
    for offsets in [
        "[0,9]",
        "[9,9]",
        "[18446744073709551615,18446744073709551615]",
        "[3,2]",
        "[0,18446744073709551615]",
    ] {
        let header = format!(r#"{{"t":{{"dtype":"U8","shape":[1],"data_offsets":{offsets}}}}}"#);
        assert_eq!(refused(&header, &[0; 8]), out_of_range, "{offsets}");
    }
    // An offset beyond u64 is not an integer the parser keeps: the entry is malformed.
    let header = r#"{"t":{"dtype":"U8","shape":[1],"data_offsets":[0,18446744073709551616]}}"#;
    assert_eq!(
        refused(header, &[0; 8]),
        TensorFileError::BadEntry { name: "t".into() }
    );
}

#[test]
fn a_shape_whose_product_or_byte_count_overflows_is_a_size_mismatch() {
    let size = TensorFileError::SizeMismatch { name: "t".into() };
    for (dtype, shape) in [
        ("U8", "[18446744073709551615,2]"),
        ("U8", "[4294967296,4294967296,4294967296]"),
        // The element count fits, the byte count does not.
        ("I64", "[2305843009213693952]"),
        ("F16", "[9223372036854775808]"),
    ] {
        let header =
            format!(r#"{{"t":{{"dtype":"{dtype}","shape":{shape},"data_offsets":[0,8]}}}}"#);
        assert_eq!(refused(&header, &[0; 8]), size, "{dtype} {shape}");
    }
    // A dtype whose size does not divide the range.
    let header = r#"{"t":{"dtype":"F32","shape":[1],"data_offsets":[0,3]}}"#;
    assert_eq!(refused(header, &[0; 8]), size);
}

#[test]
fn an_empty_tensor_inside_another_overlaps_nothing() {
    // The contract: gaps are allowed and empty ranges overlap nothing, wherever they sit.
    let header = r#"{"a":{"dtype":"U8","shape":[8],"data_offsets":[0,8]},"e":{"dtype":"U8","shape":[0],"data_offsets":[3,3]}}"#;
    let file =
        TensorFile::parse(safetensors_raw(header, &[0; 8])).expect("an empty range inside another");
    assert!(file.tensor("e").unwrap().is_empty());
    // But an empty range does not hide a real overlap next to it.
    let header = r#"{"a":{"dtype":"U8","shape":[8],"data_offsets":[0,8]},"e":{"dtype":"U8","shape":[0],"data_offsets":[3,3]},"b":{"dtype":"U8","shape":[4],"data_offsets":[4,8]}}"#;
    assert_eq!(
        refused(header, &[0; 8]),
        TensorFileError::Overlap { name: "b".into() }
    );
    // Overlaps are found whatever order the header lists the entries in, and named by the later range.
    let header = r#"{"b":{"dtype":"U8","shape":[4],"data_offsets":[4,8]},"a":{"dtype":"U8","shape":[6],"data_offsets":[0,6]}}"#;
    assert_eq!(
        refused(header, &[0; 8]),
        TensorFileError::Overlap { name: "b".into() }
    );
    // Two ranges that are the same.
    let header = r#"{"a":{"dtype":"U8","shape":[4],"data_offsets":[0,4]},"b":{"dtype":"U8","shape":[4],"data_offsets":[0,4]}}"#;
    assert!(matches!(
        refused(header, &[0; 8]),
        TensorFileError::Overlap { .. }
    ));
}

#[test]
fn deep_nesting_is_not_json_and_never_a_duplicate_key() {
    // A megabyte of nesting: refused without exhausting the stack, and not misreported as a duplicate key.
    for (open, close) in [("[", "]"), ("{\"a\":", "}")] {
        let depth = (1 << 20) / open.len();
        let header = format!("{}0{}", open.repeat(depth), close.repeat(depth));
        assert_eq!(
            refused(&header, &[]),
            TensorFileError::HeaderNotJson,
            "{open}"
        );
        // Inside an entry, too.
        let header = format!(
            r#"{{"t":{{"dtype":"U8","shape":[1],"data_offsets":[0,1],"x":{}0{}}}}}"#,
            open.repeat(depth),
            close.repeat(depth)
        );
        assert_eq!(
            refused(&header, &[0]),
            TensorFileError::HeaderNotJson,
            "{open} in an entry"
        );
    }
}

#[test]
fn numbers_that_are_not_finite_or_not_integers_are_refused() {
    // JSON has no NaN or infinity; a number too large for a float is not JSON the parser accepts.
    for header in [
        r#"{"t":{"dtype":"U8","shape":[NaN],"data_offsets":[0,1]}}"#,
        r#"{"t":{"dtype":"U8","shape":[Infinity],"data_offsets":[0,1]}}"#,
        r#"{"t":{"dtype":"U8","shape":[1e400],"data_offsets":[0,1]}}"#,
        r#"{"t":{"dtype":"U8","shape":[1],"data_offsets":[0,-1e400]}}"#,
    ] {
        assert_eq!(
            refused(header, &[0]),
            TensorFileError::HeaderNotJson,
            "{header}"
        );
    }
    // Floats where integers belong, even whole ones, and negative zero.
    for header in [
        r#"{"t":{"dtype":"U8","shape":[1],"data_offsets":[0.0,1]}}"#,
        r#"{"t":{"dtype":"U8","shape":[1],"data_offsets":[0,1e0]}}"#,
        r#"{"t":{"dtype":"U8","shape":[1e0],"data_offsets":[0,1]}}"#,
        r#"{"t":{"dtype":"U8","shape":[1],"data_offsets":[-0.0,1]}}"#,
    ] {
        assert_eq!(
            refused(header, &[0]),
            TensorFileError::BadEntry { name: "t".into() },
            "{header}"
        );
    }
}

#[test]
fn strings_the_strict_parse_refuses_are_not_json() {
    // A lone surrogate escape in a key, and a key that is not a string: never a duplicate key.
    for header in [
        r#"{"\ud800":{"dtype":"U8","shape":[1],"data_offsets":[0,1]}}"#,
        r#"{1:{"dtype":"U8","shape":[1],"data_offsets":[0,1]}}"#,
        "{\"t\u{0}\":1}",
    ] {
        assert_eq!(
            refused(header, &[0]),
            TensorFileError::HeaderNotJson,
            "{header:?}"
        );
    }
    // Keys equal after escapes are duplicates.
    let entry = r#"{"dtype":"U8","shape":[1],"data_offsets":[0,1]}"#;
    assert_eq!(
        refused(&format!(r#"{{"a":{entry},"a":{entry}}}"#), &[0]),
        TensorFileError::DuplicateKey
    );
    // A duplicate `__metadata__`.
    assert_eq!(
        refused(r#"{"__metadata__":{},"__metadata__":{}}"#, &[]),
        TensorFileError::DuplicateKey
    );
}

#[test]
fn a_view_is_exactly_its_own_bytes() {
    // Two tensors with a gap: each view holds its range and nothing of the gap or the other tensor.
    let header = r#"{"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]},"b":{"dtype":"F16","shape":[2],"data_offsets":[8,12]}}"#;
    let data = [1, 2, 3, 4, 9, 9, 9, 9, 5, 6, 7, 8, 9];
    let file = TensorFile::parse(safetensors_raw(header, &data)).unwrap();
    assert_eq!(file.tensor("a").unwrap().bytes(), [1, 2, 3, 4]);
    assert_eq!(file.tensor("b").unwrap().bytes(), [5, 6, 7, 8]);
    assert_eq!(
        file.tensor("b")
            .unwrap()
            .f16_bits()
            .unwrap()
            .collect::<Vec<_>>(),
        [0x0605, 0x0807]
    );
    assert_eq!(
        file.tensor("a")
            .unwrap()
            .f32s()
            .unwrap()
            .next()
            .unwrap()
            .to_bits(),
        0x0403_0201
    );
    assert_eq!(file.names().collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn anything_but_whitespace_after_the_header_is_not_json() {
    for header in ["{} x", "{}{}", "{} 1", "{}\u{0}"] {
        assert_eq!(
            refused(header, &[]),
            TensorFileError::HeaderNotJson,
            "{header:?}"
        );
    }
    for header in ["{} ", "{}\n\t\r "] {
        assert!(
            TensorFile::parse(safetensors_raw(header, &[])).is_ok(),
            "{header:?}"
        );
    }
}
