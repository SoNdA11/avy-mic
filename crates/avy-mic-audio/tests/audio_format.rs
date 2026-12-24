use avy_mic_audio::{
    AudioFormat, AudioFormatError, ChannelCount, MAX_CHANNELS, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE,
    SampleFormat, SampleRate,
};

#[test]
fn sample_rate_accepts_supported_bounds() {
    assert_eq!(
        SampleRate::new(MIN_SAMPLE_RATE),
        Ok(SampleRate::new(8_000).unwrap())
    );
    assert_eq!(SampleRate::new(MAX_SAMPLE_RATE).unwrap().get(), 384_000);
    assert_eq!(SampleRate::new(48_000).unwrap(), SampleRate::HZ_48K);
    assert_eq!(SampleRate::HZ_48K.to_string(), "48000 Hz");
}

#[test]
fn sample_rate_rejects_out_of_range_values() {
    for rejected in [0, MIN_SAMPLE_RATE - 1, MAX_SAMPLE_RATE + 1, u32::MAX] {
        assert!(matches!(
            SampleRate::new(rejected),
            Err(AudioFormatError::SampleRateOutOfRange { value, min: MIN_SAMPLE_RATE, max: MAX_SAMPLE_RATE })
                if value == rejected
        ));
    }
}

#[test]
fn channel_count_accepts_bounds_and_rejects_invalid_values() {
    assert_eq!(ChannelCount::new(1), Ok(ChannelCount::MONO));
    assert_eq!(ChannelCount::new(2), Ok(ChannelCount::STEREO));
    assert_eq!(ChannelCount::new(MAX_CHANNELS).unwrap().get(), MAX_CHANNELS);

    for rejected in [0, MAX_CHANNELS + 1, u16::MAX] {
        assert!(matches!(
            ChannelCount::new(rejected),
            Err(AudioFormatError::ChannelCountOutOfRange { value, max: MAX_CHANNELS })
                if value == rejected
        ));
    }
}

#[test]
fn format_size_calculations_match_sample_layout() {
    let stereo_f32 = AudioFormat::new(SampleRate::HZ_48K, ChannelCount::STEREO, SampleFormat::F32);
    assert_eq!(stereo_f32.bytes_per_frame(), 8);
    assert_eq!(stereo_f32.bytes_per_second(), 384_000);

    let mono_i16 = AudioFormat::new(
        SampleRate::new(16_000).unwrap(),
        ChannelCount::MONO,
        SampleFormat::I16,
    );
    assert_eq!(mono_i16.bytes_per_frame(), 2);
    assert_eq!(mono_i16.bytes_per_second(), 32_000);
}

#[test]
fn values_serialize_as_transparent_primitives() {
    let rate = SampleRate::new(48_000).unwrap();
    assert_eq!(serde_json::to_string(&rate).unwrap(), "48000");
    assert_eq!(serde_json::to_string(&ChannelCount::STEREO).unwrap(), "2");

    let format = AudioFormat::new(rate, ChannelCount::STEREO, SampleFormat::F32);
    let json = serde_json::to_string(&format).unwrap();
    assert_eq!(
        json,
        r#"{"sample_rate":48000,"channels":2,"sample_format":"f32"}"#
    );
    assert_eq!(serde_json::from_str::<AudioFormat>(&json).unwrap(), format);
    assert_eq!(u32::from(rate), 48_000);
    assert_eq!(u16::from(ChannelCount::MONO), 1);
}

#[test]
fn deserialization_rejects_invalid_values() {
    assert!(serde_json::from_str::<SampleRate>("7999").is_err());
    assert!(serde_json::from_str::<SampleRate>("0").is_err());
    assert!(serde_json::from_str::<ChannelCount>("0").is_err());
    assert!(serde_json::from_str::<ChannelCount>("33").is_err());
    assert!(
        serde_json::from_str::<AudioFormat>(
            r#"{"sample_rate":48000,"channels":2,"sample_format":"f32","extra":1}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<AudioFormat>(
            r#"{"sample_rate":48000,"channels":2,"sample_format":"f64"}"#
        )
        .is_err()
    );
}
