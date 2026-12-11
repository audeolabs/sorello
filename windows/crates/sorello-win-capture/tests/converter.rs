//! The mix format table and the converter: decode, average the channels, resample to 16 kHz. Carries over the Mac's
//! `AudioConversionTests` where they apply.

use sorello_win_capture::{
    Converter, ExtensibleFields, FormatError, GuidFields, MixFormat, Packet, PacketError,
    SUBTYPE_IEEE_FLOAT, SUBTYPE_PCM, SampleEncoding, WAVE_FORMAT_EXTENSIBLE,
    WAVE_FORMAT_IEEE_FLOAT, WAVE_FORMAT_PCM, WaveFormatFields,
};

fn fields(tag: u16, channels: u16, rate: u32, bits: u16) -> WaveFormatFields {
    WaveFormatFields {
        tag,
        channels,
        samples_per_sec: rate,
        block_align: channels * bits / 8,
        bits_per_sample: bits,
        extensible: None,
    }
}

fn extensible(
    channels: u16,
    rate: u32,
    bits: u16,
    valid: u16,
    sub_format: GuidFields,
) -> WaveFormatFields {
    WaveFormatFields {
        extensible: Some(ExtensibleFields {
            valid_bits_per_sample: valid,
            sub_format,
        }),
        ..fields(WAVE_FORMAT_EXTENSIBLE, channels, rate, bits)
    }
}

fn convert_all(format: MixFormat, packets: &[Vec<u8>]) -> Vec<f32> {
    let mut converter = Converter::new(format);
    let mut out = Vec::new();
    for packet in packets {
        converter.push(Packet::Audio(packet), &mut out).unwrap();
    }
    converter.finish(&mut out);
    out
}

/// `seconds` of a 440 Hz sine at 0.5, interleaved in `channels` identical channels, in 10 ms packets, encoded by
/// `encode`.
fn tone_packets(
    rate: u32,
    channels: u16,
    seconds: f64,
    encode: fn(f64) -> Vec<u8>,
) -> Vec<Vec<u8>> {
    let total = (f64::from(rate) * seconds) as usize;
    let step = rate as usize / 100;
    (0..total)
        .step_by(step)
        .map(|start| {
            (start..(start + step).min(total))
                .flat_map(|n| {
                    let value = 0.5
                        * (2.0 * std::f64::consts::PI * 440.0 * n as f64 / f64::from(rate)).sin();
                    std::iter::repeat_n(encode(value), usize::from(channels)).flatten()
                })
                .collect()
        })
        .collect()
}

fn f32_le(value: f64) -> Vec<u8> {
    (value as f32).to_le_bytes().to_vec()
}

fn i16_le(value: f64) -> Vec<u8> {
    ((value * 32_767.0) as i16).to_le_bytes().to_vec()
}

/// Upward zero crossings per second at 16 kHz: the tone's frequency.
fn frequency(samples: &[f32]) -> f64 {
    let crossings = samples
        .windows(2)
        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .count();
    crossings as f64 / (samples.len() as f64 / 16_000.0)
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
}

// MARK: The format table

#[test]
fn the_formats_the_converter_reads() {
    let accepted = [
        (fields(WAVE_FORMAT_PCM, 1, 48_000, 16), SampleEncoding::I16),
        (fields(WAVE_FORMAT_PCM, 2, 44_100, 24), SampleEncoding::I24),
        (fields(WAVE_FORMAT_PCM, 2, 48_000, 32), SampleEncoding::I32),
        (
            fields(WAVE_FORMAT_IEEE_FLOAT, 2, 48_000, 32),
            SampleEncoding::F32,
        ),
        (
            fields(WAVE_FORMAT_IEEE_FLOAT, 1, 96_000, 64),
            SampleEncoding::F64,
        ),
        (
            extensible(2, 48_000, 32, 32, SUBTYPE_IEEE_FLOAT),
            SampleEncoding::F32,
        ),
        (
            extensible(4, 48_000, 64, 64, SUBTYPE_IEEE_FLOAT),
            SampleEncoding::F64,
        ),
        (
            extensible(2, 48_000, 16, 16, SUBTYPE_PCM),
            SampleEncoding::I16,
        ),
        (
            extensible(2, 48_000, 24, 24, SUBTYPE_PCM),
            SampleEncoding::I24,
        ),
        (
            extensible(2, 48_000, 24, 20, SUBTYPE_PCM),
            SampleEncoding::I24,
        ),
        (
            extensible(2, 48_000, 32, 32, SUBTYPE_PCM),
            SampleEncoding::I32,
        ),
        (
            extensible(8, 48_000, 32, 24, SUBTYPE_PCM),
            SampleEncoding::I32,
        ),
        (
            extensible(1, 16_000, 16, 12, SUBTYPE_PCM),
            SampleEncoding::I16,
        ),
    ];
    for (fields, encoding) in accepted {
        let format =
            MixFormat::from_fields(&fields).unwrap_or_else(|error| panic!("{fields:?}: {error:?}"));
        assert_eq!(format.encoding(), encoding, "{fields:?}");
        assert_eq!(format.rate(), fields.samples_per_sec);
        assert_eq!(format.channels(), fields.channels);
        assert_eq!(format.frame_bytes(), usize::from(fields.block_align));
    }
}

#[test]
fn the_formats_the_converter_refuses() {
    const SUBTYPE_OTHER: GuidFields = (
        0x0000_0092,
        0,
        0x0010,
        [0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71],
    );
    let refused = [
        (
            fields(0x0055, 2, 48_000, 16),
            FormatError::UnsupportedTag(0x0055),
        ),
        (
            WaveFormatFields {
                extensible: None,
                ..fields(WAVE_FORMAT_EXTENSIBLE, 2, 48_000, 32)
            },
            FormatError::UnsupportedTag(WAVE_FORMAT_EXTENSIBLE),
        ),
        (
            extensible(2, 48_000, 16, 16, SUBTYPE_OTHER),
            FormatError::UnsupportedSubFormat,
        ),
        (
            fields(WAVE_FORMAT_PCM, 2, 48_000, 8),
            FormatError::UnsupportedBits {
                container: 8,
                valid: 8,
            },
        ),
        (
            fields(WAVE_FORMAT_IEEE_FLOAT, 2, 48_000, 16),
            FormatError::UnsupportedBits {
                container: 16,
                valid: 16,
            },
        ),
        (
            extensible(2, 48_000, 32, 24, SUBTYPE_IEEE_FLOAT),
            FormatError::UnsupportedBits {
                container: 32,
                valid: 24,
            },
        ),
        (
            extensible(2, 48_000, 16, 24, SUBTYPE_PCM),
            FormatError::UnsupportedBits {
                container: 16,
                valid: 24,
            },
        ),
        (
            extensible(2, 48_000, 24, 0, SUBTYPE_PCM),
            FormatError::UnsupportedBits {
                container: 24,
                valid: 0,
            },
        ),
        (
            fields(WAVE_FORMAT_PCM, 0, 48_000, 16),
            FormatError::NoChannels,
        ),
        (
            fields(WAVE_FORMAT_PCM, 2, 7_999, 16),
            FormatError::RateOutOfRange(7_999),
        ),
        (
            fields(WAVE_FORMAT_PCM, 2, 384_001, 16),
            FormatError::RateOutOfRange(384_001),
        ),
        (
            WaveFormatFields {
                block_align: 6,
                ..fields(WAVE_FORMAT_PCM, 2, 48_000, 16)
            },
            FormatError::BlockAlignMismatch,
        ),
    ];
    for (fields, error) in refused {
        assert_eq!(MixFormat::from_fields(&fields), Err(error), "{fields:?}");
    }
}

#[test]
fn every_rate_from_8_to_384_khz_is_a_format_the_converter_reads() {
    for rate in 8_000..=384_000 {
        assert!(
            MixFormat::from_fields(&fields(WAVE_FORMAT_IEEE_FLOAT, 2, rate, 32)).is_ok(),
            "{rate}"
        );
    }
}

// MARK: Decoding and the downmix

fn mono16(encoding_fields: WaveFormatFields, bytes: &[u8]) -> Vec<f32> {
    convert_all(
        MixFormat::from_fields(&encoding_fields).unwrap(),
        &[bytes.to_vec()],
    )
}

#[test]
fn each_encoding_decodes_to_its_value_in_minus_one_to_one() {
    let i16_bytes: Vec<u8> = [i16::MIN, -16_384, 0, 16_384]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        mono16(fields(WAVE_FORMAT_PCM, 1, 16_000, 16), &i16_bytes),
        [-1.0, -0.5, 0.0, 0.5]
    );

    // 24-bit: 0x800000 is -1, 0xC00000 is -0.5, 0x400000 is 0.5.
    let i24_bytes = [
        0x00, 0x00, 0x80, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40,
    ];
    assert_eq!(
        mono16(fields(WAVE_FORMAT_PCM, 1, 16_000, 24), &i24_bytes),
        [-1.0, -0.5, 0.0, 0.5]
    );

    let i32_bytes: Vec<u8> = [i32::MIN, -(1 << 30), 0, 1 << 30]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        mono16(fields(WAVE_FORMAT_PCM, 1, 16_000, 32), &i32_bytes),
        [-1.0, -0.5, 0.0, 0.5]
    );

    // 24 valid bits in a 32-bit container: the padding byte at the bottom does not change the value read.
    let padded: Vec<u8> = [0x4000_0000_i32, 0x4000_00FF]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let decoded = mono16(extensible(1, 16_000, 32, 24, SUBTYPE_PCM), &padded);
    assert_eq!(decoded[0], 0.5);
    assert!((decoded[1] - 0.5).abs() < 1e-6);

    let f32_bytes: Vec<u8> = [-0.75_f32, 0.125]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        mono16(fields(WAVE_FORMAT_IEEE_FLOAT, 1, 16_000, 32), &f32_bytes),
        [-0.75, 0.125]
    );

    let f64_bytes: Vec<u8> = [-0.75_f64, 0.125]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        mono16(fields(WAVE_FORMAT_IEEE_FLOAT, 1, 16_000, 64), &f64_bytes),
        [-0.75, 0.125]
    );
}

#[test]
fn every_channel_is_averaged_into_one() {
    // Stereo frames (0.5, -0.5), (0.5, 0.25); then four channels.
    let stereo: Vec<u8> = [0.5_f32, -0.5, 0.5, 0.25]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        mono16(fields(WAVE_FORMAT_IEEE_FLOAT, 2, 16_000, 32), &stereo),
        [0.0, 0.375]
    );
    let quad: Vec<u8> = [1.0_f32, 0.0, 0.0, 0.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        mono16(fields(WAVE_FORMAT_IEEE_FLOAT, 4, 16_000, 32), &quad),
        [0.25]
    );
}

#[test]
fn sixteen_khz_mono_float_passes_through_unchanged() {
    let samples: Vec<f32> = (0..1_600)
        .map(|n| ((n * 37) % 200) as f32 / 100.0 - 1.0)
        .collect();
    let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
    let out = mono16(fields(WAVE_FORMAT_IEEE_FLOAT, 1, 16_000, 32), &bytes);
    assert!(
        out.iter()
            .zip(&samples)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert_eq!(out.len(), samples.len());
}

#[test]
fn a_silent_packet_is_that_many_frames_of_silence() {
    let format = MixFormat::from_fields(&fields(WAVE_FORMAT_IEEE_FLOAT, 2, 16_000, 32)).unwrap();
    let mut converter = Converter::new(format);
    let mut out = Vec::new();
    converter
        .push(Packet::Silent { frames: 480 }, &mut out)
        .unwrap();
    converter.finish(&mut out);
    assert_eq!(out, vec![0.0; 480]);
}

#[test]
fn a_packet_that_is_not_whole_frames_is_refused_and_changes_nothing() {
    let format = MixFormat::from_fields(&fields(WAVE_FORMAT_PCM, 2, 48_000, 16)).unwrap();
    let packets = tone_packets(48_000, 2, 0.1, i16_le);
    let mut converter = Converter::new(format);
    let mut out = Vec::new();
    for (index, packet) in packets.iter().enumerate() {
        if index == 3 {
            let before = out.len();
            assert_eq!(
                converter.push(Packet::Audio(&packet[..7]), &mut out),
                Err(PacketError::PartialFrame {
                    len: 7,
                    frame_bytes: 4
                })
            );
            assert_eq!(out.len(), before);
        }
        converter.push(Packet::Audio(packet), &mut out).unwrap();
    }
    converter.finish(&mut out);
    assert_eq!(out, convert_all(format, &packets));
}

// MARK: The whole conversion

#[test]
fn forty_eight_khz_stereo_becomes_16_khz_mono_with_the_same_tone_and_level() {
    let format = MixFormat::from_fields(&fields(WAVE_FORMAT_IEEE_FLOAT, 2, 48_000, 32)).unwrap();
    let samples = convert_all(format, &tone_packets(48_000, 2, 1.0, f32_le));
    assert_eq!(samples.len(), 16_000);
    assert!((frequency(&samples) - 440.0).abs() < 3.0);
    assert!((peak(&samples) - 0.5).abs() < 0.03);
}

#[test]
fn forty_four_point_one_khz_16_bit_interleaved_becomes_16_khz_float() {
    let format = MixFormat::from_fields(&fields(WAVE_FORMAT_PCM, 2, 44_100, 16)).unwrap();
    let samples = convert_all(format, &tone_packets(44_100, 2, 1.0, i16_le));
    assert_eq!(samples.len(), 16_000);
    assert!((frequency(&samples) - 440.0).abs() < 3.0);
    assert!((peak(&samples) - 0.5).abs() < 0.03);
}

#[test]
fn finish_delivers_the_tail_so_the_total_is_exact() {
    let format = MixFormat::from_fields(&fields(WAVE_FORMAT_IEEE_FLOAT, 1, 48_000, 32)).unwrap();
    let mut converter = Converter::new(format);
    let mut before = Vec::new();
    for packet in tone_packets(48_000, 1, 0.5, f32_le) {
        converter.push(Packet::Audio(&packet), &mut before).unwrap();
    }
    let mut tail = Vec::new();
    converter.finish(&mut tail);
    assert!(!tail.is_empty());
    assert_eq!(before.len() + tail.len(), 8_000);
}

#[test]
fn the_output_does_not_depend_on_how_frames_were_split_into_packets() {
    let format = MixFormat::from_fields(&fields(WAVE_FORMAT_PCM, 2, 44_100, 16)).unwrap();
    let packets = tone_packets(44_100, 2, 0.3, i16_le);
    let whole: Vec<u8> = packets.concat();
    let regrouped: Vec<Vec<u8>> = whole.chunks(4 * 37).map(<[u8]>::to_vec).collect();
    let a = convert_all(format, &[whole]);
    let b = convert_all(format, &regrouped);
    let c = convert_all(format, &packets);
    assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()) && a.len() == b.len());
    assert!(a.iter().zip(&c).all(|(x, y)| x.to_bits() == y.to_bits()) && a.len() == c.len());
}
