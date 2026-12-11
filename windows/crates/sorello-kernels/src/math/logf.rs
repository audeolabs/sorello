//! glibc's single-precision logarithm (glibc 2.27 and later), evaluated unfused in `f64` from its own table and
//! coefficients (part 1, section 4.5; ruling E4). The constants are the specification's hexadecimal `f64` literals,
//! written as bit patterns because Rust has no hexadecimal float literals; the test below parses the literals and
//! checks every pattern.

/// `ln 2` in `f64`: `0x1.62e42fefa39efp-1`.
const LN2: f64 = f64::from_bits(0x3fe6_2e42_fefa_39ef);
/// The polynomial's coefficients `A0`, `A1`, `A2`.
const A: [f64; 3] = [
    f64::from_bits(0xbfd0_0ea3_48b8_8334),
    f64::from_bits(0x3fd5_575b_0be0_0b6a),
    f64::from_bits(0xbfdf_fffe_f20a_4123),
];
/// `invc[i]`: the reciprocal of the centre of subinterval `i`.
const INVC: [f64; 16] = [
    f64::from_bits(0x3ff6_61ec_79f8_f3be),
    f64::from_bits(0x3ff5_71ed_4aaf_883d),
    f64::from_bits(0x3ff4_9539_f0f0_10b0),
    f64::from_bits(0x3ff3_c995_b0b8_0385),
    f64::from_bits(0x3ff3_0d19_0c88_64a5),
    f64::from_bits(0x3ff2_5e22_7b0b_8ea0),
    f64::from_bits(0x3ff1_bb4a_4a1a_343f),
    f64::from_bits(0x3ff1_2358_f08a_e5ba),
    f64::from_bits(0x3ff0_953f_4199_00a7),
    f64::from_bits(0x3ff0_0000_0000_0000),
    f64::from_bits(0x3fee_608c_fd9a_47ac),
    f64::from_bits(0x3fec_a4b3_1f02_6aa0),
    f64::from_bits(0x3feb_2036_576a_fce6),
    f64::from_bits(0x3fe9_c2d1_63a1_aa2d),
    f64::from_bits(0x3fe8_86e6_0378_41ed),
    f64::from_bits(0x3fe7_67dc_f553_4862),
];
/// `logc[i]`: `ln` of that centre, so that `ln x = logc[i] + ln(z * invc[i])` plus `k ln 2`.
const LOGC: [f64; 16] = [
    f64::from_bits(0xbfd5_7bf7_808c_aade),
    f64::from_bits(0xbfd2_bef0_a7c0_6ddb),
    f64::from_bits(0xbfd0_1eae_7f51_3a67),
    f64::from_bits(0xbfcb_31d8_a682_24e9),
    f64::from_bits(0xbfc6_574f_0ac0_7758),
    f64::from_bits(0xbfc1_aa2b_c79c_8100),
    f64::from_bits(0xbfba_4e76_ce8c_0e5e),
    f64::from_bits(0xbfb1_973c_5a61_1ccc),
    f64::from_bits(0xbfa2_52f4_38e1_0c1e),
    f64::from_bits(0x0000_0000_0000_0000),
    f64::from_bits(0x3faa_a5aa_5df2_5984),
    f64::from_bits(0x3fbc_5e53_aa36_2eb4),
    f64::from_bits(0x3fc5_26e5_7720_db08),
    f64::from_bits(0x3fcb_c286_0d22_4770),
    f64::from_bits(0x3fd1_058b_c8a0_7ee1),
    f64::from_bits(0x3fd4_0430_57b6_ee09),
];

/// The body of [`super::logf`], step by step as part 1, 4.5 writes it.
pub(super) fn logf(x: f32) -> f32 {
    let mut ix = x.to_bits();
    // Step 1: exactly zero, not the small value the polynomial would give.
    if ix == 0x3f80_0000 {
        return 0.0;
    }
    // Step 2: zero, subnormal, infinite, negative or NaN.
    if ix.wrapping_sub(0x0080_0000) >= 0x7f80_0000 - 0x0080_0000 {
        if ix.wrapping_mul(2) == 0 {
            return f32::NEG_INFINITY;
        }
        if ix == 0x7f80_0000 {
            return f32::INFINITY;
        }
        if ix & 0x8000_0000 != 0 || ix.wrapping_mul(2) >= 0xff00_0000 {
            // A fixed NaN, so the result does not depend on how a CPU makes one.
            return f32::NAN;
        }
        // A subnormal: scaled by 2^23 (exact) to a normal number, and the exponent taken back.
        ix = (x * f32::from_bits(0x4b00_0000)).to_bits();
        ix = ix.wrapping_sub(23 << 23);
    }
    // Step 3: x = 2^k * z with z in [0x3f330000, 2 * 0x3f330000), and i the subinterval z lies in.
    let tmp = ix.wrapping_sub(0x3f33_0000);
    let i = ((tmp >> 19) % 16) as usize;
    let k = (tmp as i32) >> 23;
    let iz = ix.wrapping_sub(tmp & 0xff80_0000);
    let z = f64::from(f32::from_bits(iz));
    // Step 4, unfused, each operation rounded in f64 in the order written.
    let r = z * INVC[i] - 1.0;
    let y0 = LOGC[i] + f64::from(k) * LN2;
    let r2 = r * r;
    let y = A[1] * r + A[2];
    let y = A[0] * r2 + y;
    let y = y * r2 + (y0 + r);
    y as f32
}

#[cfg(test)]
mod tests {
    use super::{A, INVC, LN2, LOGC};

    /// A hexadecimal `f64` literal such as `-0x1.57bf7808caadep-2`, read exactly: at most 13 fraction digits, so the
    /// significand fits in 53 bits and the scaling by a power of two is exact for these normal values.
    fn hex_f64(literal: &str) -> f64 {
        let (negative, rest) = match literal.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, literal),
        };
        let rest = rest.strip_prefix("0x").expect("a 0x prefix");
        let (significand, exponent) = rest.split_once('p').expect("a binary exponent");
        let (whole, fraction) = significand.split_once('.').unwrap_or((significand, ""));
        let digits = u64::from_str_radix(&format!("{whole}{fraction}"), 16).expect("hex digits");
        let exponent: i32 =
            exponent.parse::<i32>().expect("an exponent") - 4 * fraction.len() as i32;
        let magnitude = if digits == 0 {
            0.0
        } else {
            assert!(
                (-1022..=1023).contains(&exponent),
                "{literal}: scale out of range"
            );
            // Exact: `digits` has at most 53 significant bits, and the scale is a power of two.
            digits as f64 * f64::from_bits(((exponent + 1023) as u64) << 52)
        };
        if negative { -magnitude } else { magnitude }
    }

    #[test]
    fn the_constants_are_the_specifications_literals() {
        assert_eq!(LN2.to_bits(), hex_f64("0x1.62e42fefa39efp-1").to_bits());
        let a = [
            "-0x1.00ea348b88334p-2",
            "0x1.5575b0be00b6ap-2",
            "-0x1.ffffef20a4123p-2",
        ];
        for (constant, literal) in A.iter().zip(a) {
            assert_eq!(constant.to_bits(), hex_f64(literal).to_bits(), "{literal}");
        }
        let table = [
            ("0x1.661ec79f8f3bep+0", "-0x1.57bf7808caadep-2"),
            ("0x1.571ed4aaf883dp+0", "-0x1.2bef0a7c06ddbp-2"),
            ("0x1.49539f0f010bp+0", "-0x1.01eae7f513a67p-2"),
            ("0x1.3c995b0b80385p+0", "-0x1.b31d8a68224e9p-3"),
            ("0x1.30d190c8864a5p+0", "-0x1.6574f0ac07758p-3"),
            ("0x1.25e227b0b8eap+0", "-0x1.1aa2bc79c81p-3"),
            ("0x1.1bb4a4a1a343fp+0", "-0x1.a4e76ce8c0e5ep-4"),
            ("0x1.12358f08ae5bap+0", "-0x1.1973c5a611cccp-4"),
            ("0x1.0953f419900a7p+0", "-0x1.252f438e10c1ep-5"),
            ("0x1p+0", "0x0p+0"),
            ("0x1.e608cfd9a47acp-1", "0x1.aa5aa5df25984p-5"),
            ("0x1.ca4b31f026aap-1", "0x1.c5e53aa362eb4p-4"),
            ("0x1.b2036576afce6p-1", "0x1.526e57720db08p-3"),
            ("0x1.9c2d163a1aa2dp-1", "0x1.bc2860d22477p-3"),
            ("0x1.886e6037841edp-1", "0x1.1058bc8a07ee1p-2"),
            ("0x1.767dcf5534862p-1", "0x1.4043057b6ee09p-2"),
        ];
        for (i, (invc, logc)) in table.into_iter().enumerate() {
            assert_eq!(INVC[i].to_bits(), hex_f64(invc).to_bits(), "invc[{i}]");
            assert_eq!(LOGC[i].to_bits(), hex_f64(logc).to_bits(), "logc[{i}]");
        }
    }

    #[test]
    fn the_literal_reader_is_exact() {
        assert_eq!(hex_f64("0x1p+0"), 1.0);
        assert_eq!(hex_f64("-0x1.8p+1"), -3.0);
        assert_eq!(hex_f64("0x0p+0").to_bits(), 0);
        assert_eq!(hex_f64("0x1.0000000000001p+0"), 1.0 + f64::EPSILON);
    }
}
