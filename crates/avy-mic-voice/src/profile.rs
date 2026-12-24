/// Voice processing profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceProfile {
    /// Adaptive profile.
    Adaptive,
    /// Natural profile.
    Natural,
    /// Podcast profile.
    Podcast,
    /// Gaming profile.
    Gaming,
    /// Studio profile.
    Studio,
    /// Custom profile.
    Custom,
}

/// Quality mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityMode {
    /// Low latency mode.
    LowLatency,
    /// Balanced mode.
    Balanced,
    /// High quality mode.
    HighQuality,
}
