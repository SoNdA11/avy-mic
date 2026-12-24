/// Simple de-esser.
#[derive(Debug, Clone, Copy)]
pub struct DeEsser {
    threshold: f32,
    reduction: f32,
}

impl DeEsser {
    /// Create a de-esser.
    pub fn new(threshold_db: f32, reduction_db: f32) -> Self {
        Self {
            threshold: 10.0f32.powf(threshold_db / 20.0),
            reduction: 10.0f32.powf(-reduction_db / 20.0),
        }
    }

    /// Process one sample.
    pub fn process(&self, x: f32) -> f32 {
        if x.abs() > self.threshold {
            x * self.reduction
        } else {
            x
        }
    }
}
