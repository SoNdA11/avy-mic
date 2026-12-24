use avy_mic_audio::SampleRate;
use avy_mic_core::{AppConfig, ConfigError, LogLevel, MAX_FRAMES_PER_BLOCK, MIN_FRAMES_PER_BLOCK};

#[test]
fn default_config_is_valid_and_round_trips() {
    let config = AppConfig::default();
    assert_eq!(config.logging.level, LogLevel::Info);
    assert_eq!(config.audio.sample_rate, SampleRate::HZ_48K);
    assert_eq!(config.audio.frames_per_block, 480);
    assert!(config.validate().is_ok());

    let encoded = config.to_toml_string().unwrap();
    let decoded = AppConfig::from_toml_str(&encoded).unwrap();
    assert_eq!(decoded, config);
}

#[test]
fn empty_and_partial_documents_use_defaults() {
    assert_eq!(AppConfig::from_toml_str("").unwrap(), AppConfig::default());

    let partial = AppConfig::from_toml_str("[audio]\nframes_per_block = 256\n").unwrap();
    assert_eq!(partial.logging, AppConfig::default().logging);
    assert_eq!(partial.audio.frames_per_block, 256);
    assert_eq!(partial.audio.sample_rate, SampleRate::HZ_48K);
}

#[test]
fn parses_complete_document() {
    let config = AppConfig::from_toml_str(
        r#"
        [logging]
        level = "debug"

        [audio]
        sample_rate = 44100
        frames_per_block = 1024
        "#,
    )
    .unwrap();

    assert_eq!(config.logging.level, LogLevel::Debug);
    assert_eq!(config.audio.sample_rate.get(), 44_100);
    assert_eq!(config.audio.frames_per_block, 1024);
}

#[test]
fn accepts_frames_per_block_bounds() {
    for value in [MIN_FRAMES_PER_BLOCK, MAX_FRAMES_PER_BLOCK] {
        let config =
            AppConfig::from_toml_str(&format!("[audio]\nframes_per_block = {value}\n")).unwrap();
        assert_eq!(config.audio.frames_per_block, value);
    }
}

#[test]
fn rejects_unknown_fields() {
    assert!(matches!(
        AppConfig::from_toml_str("[audio]\nunknown_key = 1\n"),
        Err(ConfigError::Parse(_))
    ));
    assert!(matches!(
        AppConfig::from_toml_str("unexpected = true\n"),
        Err(ConfigError::Parse(_))
    ));
}

#[test]
fn rejects_invalid_log_level() {
    assert!(matches!(
        AppConfig::from_toml_str("[logging]\nlevel = \"verbose\"\n"),
        Err(ConfigError::Parse(_))
    ));
}

#[test]
fn rejects_invalid_sample_rate() {
    for value in [0, 7_999, 384_001, 1_000_000] {
        assert!(
            matches!(
                AppConfig::from_toml_str(&format!("[audio]\nsample_rate = {value}\n")),
                Err(ConfigError::Parse(_))
            ),
            "sample rate {value} should be rejected"
        );
    }
}

#[test]
fn rejects_out_of_range_frames_per_block() {
    for value in [
        0,
        MIN_FRAMES_PER_BLOCK - 1,
        MAX_FRAMES_PER_BLOCK + 1,
        u32::MAX,
    ] {
        let error = AppConfig::from_toml_str(&format!("[audio]\nframes_per_block = {value}\n"))
            .expect_err("out-of-range frames_per_block must fail");
        assert!(matches!(
            error,
            ConfigError::FramesPerBlockOutOfRange { value: rejected, min: MIN_FRAMES_PER_BLOCK, max: MAX_FRAMES_PER_BLOCK }
                if rejected == value
        ));
    }
}

#[test]
fn serialization_refuses_invalid_configuration() {
    let mut config = AppConfig::default();
    config.audio.frames_per_block = MIN_FRAMES_PER_BLOCK - 1;
    assert!(matches!(
        config.to_toml_string(),
        Err(ConfigError::FramesPerBlockOutOfRange { .. })
    ));
    assert!(matches!(
        config.validate(),
        Err(ConfigError::FramesPerBlockOutOfRange { .. })
    ));
}
