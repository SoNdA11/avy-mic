use crossbeam_queue::ArrayQueue;

/// Bounded jitter buffer for PCM frames.
pub struct JitterBuffer {
    queue: ArrayQueue<f32>,
}

impl JitterBuffer {
    /// Create a buffer with capacity in frames.
    pub fn new(capacity: usize) -> Self {
        Self {
            queue: ArrayQueue::new(capacity),
        }
    }

    /// Push a frame if space is available.
    pub fn push(&self, frame: f32) -> bool {
        self.queue.push(frame).is_ok()
    }

    /// Pop a frame if available.
    pub fn pop(&self) -> Option<f32> {
        self.queue.pop()
    }

    /// Number of buffered frames.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}
