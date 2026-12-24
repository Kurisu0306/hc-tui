//! Audio playback state machine and injectable backend seam for the Quick
//! Preview modal.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::file_preview_audio::LoadedAudio;

/// UI animation cadence while audio is actively playing (~8 Hz, zero idle ticks).
const AUDIO_TICK_INTERVAL: Duration = Duration::from_millis(120);

/// Parameters describing one seekable PCM playback start request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaybackRequest {
    pub pcm_path: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm_bytes: u64,
    pub start_ms: u64,
}

/// Non-blocking liveness status returned by an active [`AudioPlayerHandle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlaybackPoll {
    Running,
    Finished,
    Failed(String),
}

/// Running host playback backend handle (reaped deterministically on stop/drop).
pub(crate) trait AudioPlayerHandle: Send {
    fn poll_status(&mut self) -> PlaybackPoll;
    fn stop(&mut self);
}

/// Injectable playback spawner hook (production uses host tools; tests use stubs).
pub(crate) type AudioPlayerSpawner =
    Arc<dyn Fn(PlaybackRequest) -> Result<Box<dyn AudioPlayerHandle>, String> + Send + Sync>;

/// Live playback state stored inside `FilePreviewStatus::Audio`.
pub(crate) struct AudioPreviewState {
    // Declared before `loaded` so Drop always kills the child before unlinking the PCM file.
    handle: Option<Box<dyn AudioPlayerHandle>>,
    pub loaded: LoadedAudio,
    playing: bool,
    finished: bool,
    base_position_ms: u64,
    started_at: Option<Instant>,
    next_tick: Option<Instant>,
    pub playback_error: Option<String>,
}

impl AudioPreviewState {
    pub(crate) fn new(loaded: LoadedAudio) -> Self {
        Self {
            handle: None,
            loaded,
            playing: false,
            finished: false,
            base_position_ms: 0,
            started_at: None,
            next_tick: None,
            playback_error: None,
        }
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.playing
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.finished
    }

    pub(crate) fn next_tick(&self) -> Option<Instant> {
        self.playing.then_some(self.next_tick).flatten()
    }

    pub(crate) fn position_ms(&self, now: Instant) -> u64 {
        let pos = if self.playing
            && let Some(started) = self.started_at
        {
            self.base_position_ms
                .saturating_add(now.saturating_duration_since(started).as_millis() as u64)
        } else {
            self.base_position_ms
        };
        pos.min(self.loaded.duration_ms)
    }

    pub(crate) fn play(&mut self, now: Instant, spawner: &AudioPlayerSpawner) {
        if self.loaded.pcm_bytes == 0 {
            self.playing = false;
            self.finished = true;
            self.next_tick = None;
            return;
        }
        if self.finished
            || (self.loaded.duration_ms > 0 && self.base_position_ms >= self.loaded.duration_ms)
        {
            self.base_position_ms = 0;
            self.finished = false;
        }
        self.stop_handle();
        let req = PlaybackRequest {
            pcm_path: self.loaded.pcm_path().to_path_buf(),
            sample_rate: self.loaded.sample_rate,
            channels: self.loaded.channels,
            pcm_bytes: self.loaded.pcm_bytes,
            start_ms: self.base_position_ms,
        };
        match spawner(req) {
            Ok(handle) => {
                self.handle = Some(handle);
                self.playing = true;
                self.finished = false;
                self.started_at = Some(now);
                self.next_tick = Some(now + AUDIO_TICK_INTERVAL);
                self.playback_error = None;
            }
            Err(err) => {
                self.playing = false;
                self.started_at = None;
                self.next_tick = None;
                self.playback_error = Some(err);
            }
        }
    }

    pub(crate) fn pause(&mut self, now: Instant) {
        if !self.playing {
            return;
        }
        self.base_position_ms = self.position_ms(now);
        self.playing = false;
        self.started_at = None;
        self.next_tick = None;
        self.stop_handle();
    }

    pub(crate) fn toggle_play_pause(&mut self, now: Instant, spawner: &AudioPlayerSpawner) {
        if self.playing {
            self.pause(now);
        } else {
            self.play(now, spawner);
        }
    }

    pub(crate) fn seek_to(&mut self, target_ms: u64, now: Instant, spawner: &AudioPlayerSpawner) {
        let clamped = target_ms.min(self.loaded.duration_ms);
        let was_playing = self.playing;
        self.stop_handle();
        self.base_position_ms = clamped;
        self.started_at = None;
        self.next_tick = None;
        self.playing = false;
        self.finished = self.loaded.duration_ms > 0 && clamped >= self.loaded.duration_ms;
        if was_playing && !self.finished {
            self.play(now, spawner);
        }
    }

    pub(crate) fn seek_by(&mut self, delta_ms: i64, now: Instant, spawner: &AudioPlayerSpawner) {
        let cur = self.position_ms(now);
        let target = if delta_ms < 0 {
            cur.saturating_sub(delta_ms.unsigned_abs())
        } else {
            cur.saturating_add(delta_ms as u64)
        };
        self.seek_to(target, now, spawner);
    }

    pub(crate) fn restart(&mut self, now: Instant, spawner: &AudioPlayerSpawner) {
        self.stop_handle();
        self.base_position_ms = 0;
        self.started_at = None;
        self.next_tick = None;
        self.finished = false;
        self.playing = false;
        self.play(now, spawner);
    }

    pub(crate) fn stop(&mut self) {
        self.playing = false;
        self.started_at = None;
        self.next_tick = None;
        self.stop_handle();
    }

    /// Polls playback liveness and advances the progress animation timer.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        if !self.playing {
            self.next_tick = None;
            return false;
        }
        let status = self
            .handle
            .as_mut()
            .map(|h| h.poll_status())
            .unwrap_or(PlaybackPoll::Finished);
        match status {
            PlaybackPoll::Running => {
                self.next_tick = Some(now + AUDIO_TICK_INTERVAL);
                true
            }
            PlaybackPoll::Finished => {
                self.playing = false;
                self.finished = true;
                self.base_position_ms = self.loaded.duration_ms;
                self.started_at = None;
                self.next_tick = None;
                self.handle = None;
                true
            }
            PlaybackPoll::Failed(err) => {
                self.base_position_ms = self.position_ms(now);
                self.playing = false;
                self.started_at = None;
                self.next_tick = None;
                self.handle = None;
                self.playback_error = Some(err);
                true
            }
        }
    }

    fn stop_handle(&mut self) {
        if let Some(mut handle) = self.handle.take() {
            handle.stop();
        }
    }
}

impl Drop for AudioPreviewState {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Builds the default host audio spawner (`cfg(test)` uses a silent no-op handle).
pub(crate) fn default_audio_player_spawner() -> AudioPlayerSpawner {
    #[cfg(test)]
    {
        Arc::new(|_req| Ok(Box::new(FinishedHandle)))
    }
    #[cfg(not(test))]
    {
        Arc::new(super::file_preview_player_host::spawn_host_audio_player)
    }
}

pub(super) struct FinishedHandle;

impl AudioPlayerHandle for FinishedHandle {
    fn poll_status(&mut self) -> PlaybackPoll {
        PlaybackPoll::Finished
    }

    fn stop(&mut self) {}
}

/// Computes the frame-aligned `(byte_offset, remaining_bytes)` PCM slice for `req`.
pub(super) fn pcm_slice_range(req: &PlaybackRequest) -> (u64, u64) {
    let frame_bytes = u64::from(req.channels.max(1)) * 2;
    let start_frame = req.start_ms.saturating_mul(u64::from(req.sample_rate)) / 1000;
    let raw_offset = start_frame.saturating_mul(frame_bytes).min(req.pcm_bytes);
    let offset = raw_offset - (raw_offset % frame_bytes);
    let remaining = req.pcm_bytes.saturating_sub(offset);
    (offset, remaining)
}

/// Builds a standard 44-byte RIFF PCM WAV header for `s16le` audio data.
pub(super) fn build_wav_header(sample_rate: u32, channels: u16, data_bytes: u32) -> [u8; 44] {
    let block_align = channels.saturating_mul(2);
    let byte_rate = sample_rate.saturating_mul(u32::from(block_align));
    let riff_size = data_bytes.saturating_add(36);
    let mut hdr = [0u8; 44];
    hdr[0..4].copy_from_slice(b"RIFF");
    hdr[4..8].copy_from_slice(&riff_size.to_le_bytes());
    hdr[8..12].copy_from_slice(b"WAVE");
    hdr[12..16].copy_from_slice(b"fmt ");
    hdr[16..20].copy_from_slice(&16u32.to_le_bytes());
    hdr[20..22].copy_from_slice(&1u16.to_le_bytes());
    hdr[22..24].copy_from_slice(&channels.to_le_bytes());
    hdr[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    hdr[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    hdr[32..34].copy_from_slice(&block_align.to_le_bytes());
    hdr[34..36].copy_from_slice(&16u16.to_le_bytes());
    hdr[36..40].copy_from_slice(b"data");
    hdr[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    hdr
}

/// Formats millisecond durations as `MM:SS` (or `H:MM:SS` for >= 1 hour).
pub(crate) fn format_audio_time(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Formats sample rates cleanly (`44.1 kHz`, `48 kHz`, `22.05 kHz`).
pub(crate) fn format_sample_rate(hz: u32) -> String {
    if hz >= 1000 {
        let khz = hz / 1000;
        let rem = hz % 1000;
        if rem == 0 {
            format!("{khz} kHz")
        } else if rem.is_multiple_of(100) {
            format!("{khz}.{} kHz", rem / 100)
        } else {
            format!("{:.2} kHz", f64::from(hz) / 1000.0)
        }
    } else {
        format!("{hz} Hz")
    }
}
