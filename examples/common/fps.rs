#![allow(dead_code)]

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub struct FrameRateTracker {
    last_frame: Option<Instant>,
    frame_times: VecDeque<Duration>,
    capacity: usize,
    total_frames: u64,
}

impl FrameRateTracker {
    /// Creates a tracker that keeps the last `window_size` frame intervals.
    /// A window of 60–120 frames works well for smooth UI/game telemetry.
    pub fn new(window_size: usize) -> Self {
        let capacity = window_size.max(1);
        Self {
            last_frame: None,
            frame_times: VecDeque::with_capacity(capacity),
            capacity,
            total_frames: 0,
        }
    }

    /// Records the end of a frame and returns the elapsed `Duration` since the previous frame.
    pub fn tick(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let delta = self
            .last_frame
            .map(|prev| now.saturating_duration_since(prev));
        self.last_frame = Some(now);
        self.total_frames += 1;

        if let Some(dt) = delta {
            if self.frame_times.len() == self.capacity {
                self.frame_times.pop_front();
            }
            self.frame_times.push_back(dt);
        }

        delta
    }

    /// Resets timing history while keeping the configured window capacity.
    pub fn reset(&mut self) {
        self.last_frame = None;
        self.frame_times.clear();
        self.total_frames = 0;
    }

    /// Average frame duration across the rolling window.
    pub fn average_frame_time(&self) -> Option<Duration> {
        if self.frame_times.is_empty() {
            return None;
        }
        let sum: Duration = self.frame_times.iter().copied().sum();
        Some(sum / (self.frame_times.len() as u32))
    }

    /// Smoothed frames per second derived from the rolling window average.
    pub fn fps(&self) -> Option<f64> {
        let avg = self.average_frame_time()?.as_secs_f64();
        if avg > 0.0 { Some(1.0 / avg) } else { None }
    }

    /// Most recent instant FPS from the latest frame delta.
    pub fn instant_fps(&self) -> Option<f64> {
        let latest = self.frame_times.back()?.as_secs_f64();
        if latest > 0.0 {
            Some(1.0 / latest)
        } else {
            None
        }
    }

    /// Worst (longest) frame time in the current window.
    pub fn max_frame_time(&self) -> Option<Duration> {
        self.frame_times.iter().copied().max()
    }

    /// Approximate 1% low FPS based on the slowest frames in the window.
    pub fn one_percent_low_fps(&self) -> Option<f64> {
        if self.frame_times.is_empty() {
            return None;
        }
        let mut sorted: Vec<Duration> = self.frame_times.iter().copied().collect();
        sorted.sort_unstable();

        // Take at least the single slowest frame for small windows.
        let slow_count = (sorted.len() / 100).max(1);
        let slow_sum: Duration = sorted.iter().rev().take(slow_count).copied().sum();
        let slow_avg = (slow_sum / (slow_count as u32)).as_secs_f64();

        if slow_avg > 0.0 {
            Some(1.0 / slow_avg)
        } else {
            None
        }
    }

    pub fn total_frames(&self) -> u64 {
        self.total_frames
    }
}
