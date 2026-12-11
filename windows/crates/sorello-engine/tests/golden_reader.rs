//! The golden-data reader reads what the specifications say is there: a check of the test support itself, before
//! any stage is compared with it.

mod support;

use sorello_engine::Precision;
use support::golden::Golden;
use support::synth;

/// Part 2, 6.4's check values of the position divisors.
#[test]
fn the_tables_hold_the_specified_position_divisors() {
    let Some(golden) = Golden::open("the_tables_hold_the_specified_position_divisors") else {
        return;
    };
    let divisors = golden.tables().f32("pos_div");
    assert_eq!(divisors.shape, [512]);
    for (i, bits) in [
        (0, 0x3f80_0000),
        (1, 0x3f7b_6f9e),
        (27, 0x3f1d_8208),
        (176, 0x3d2c_ba15),
        (511, 0x38d5_859c),
    ] {
        assert_eq!(divisors.data[i].to_bits(), bits, "div[{i}]");
    }
    assert_eq!(golden.tables().index()["punctuation"], "!%',-./:?¡¿");
}

/// Part 3, 10.6: `synth(13, 1)` as the decoder-only set stores it, and its projection's check values.
#[test]
fn the_decoder_only_set_holds_the_specified_synthetic_frames() {
    let Some(golden) = Golden::open("the_decoder_only_set_holds_the_specified_synthetic_frames")
    else {
        return;
    };
    let set = golden.decoder_synth(13, 1);
    let frames = set.f32("enc");
    assert_eq!(frames.shape, [13, 1024]);
    let expected = synth(13, 1);
    assert!(
        frames
            .data
            .iter()
            .zip(&expected)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    let projection = set.f32("proj");
    assert_eq!(projection.shape, [13, 640]);
    assert_eq!(projection.row(0)[0].to_bits(), 0x4069_f093);
    assert_eq!(projection.row(0)[1].to_bits(), 0x40af_9a95);
    assert_eq!(projection.row(12)[0].to_bits(), 0xbf1b_6ecc);
}

/// A clip's WAV file is its `samples_in` when no padding was needed, and the shapes follow its index.
#[test]
fn a_clips_audio_and_tensors_agree_with_its_index() {
    let Some(golden) = Golden::open("a_clips_audio_and_tensors_agree_with_its_index") else {
        return;
    };
    let clip = golden.clip(Precision::I8x2, "short");
    let index = clip.index();
    let (n, frames, encoded) = (
        index["n"].as_u64(),
        index["F"].as_u64(),
        index["T"].as_u64(),
    );
    let audio = golden.audio("short");
    let samples = clip.f32("samples_in");
    assert_eq!(Some(audio.len() as u64), n);
    assert!(
        audio
            .iter()
            .zip(&samples.data)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert_eq!(
        clip.f32("features").shape.first().map(|&f| f as u64),
        frames
    );
    assert_eq!(
        clip.f32("encoder_out").shape,
        [encoded.unwrap_or(0) as usize, 1024]
    );
    let one = golden.clip(Precision::I8x1, "short");
    assert_eq!(one.f32("encoder_out").shape, clip.f32("encoder_out").shape);
    assert!(
        golden
            .clips(Precision::I8x1)
            .contains(&"bias_names".to_owned())
    );
}
