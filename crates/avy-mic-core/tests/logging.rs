use avy_mic_core::{LoggingConfig, LoggingError, init_logging};

// Kept as the only test in this integration test binary: the tracing subscriber
// is process-global and cannot be installed twice.
#[test]
fn init_logging_installs_global_subscriber_once() {
    init_logging(&LoggingConfig::default()).expect("first initialization must succeed");

    let error =
        init_logging(&LoggingConfig::default()).expect_err("second initialization must fail");
    assert_eq!(error, LoggingError::AlreadyInitialized);
    assert_eq!(
        error.to_string(),
        "global logging subscriber is already initialized"
    );
}
