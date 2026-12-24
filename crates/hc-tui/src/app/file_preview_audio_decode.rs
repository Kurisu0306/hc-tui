//! Pure-Rust audio decoding and waveform peak extraction via `symphonia`
//! (MP3, WAV/PCM, OGG/Vorbis, FLAC).

use std::io::{BufWriter, Cursor, Write};
use std::sync::Arc;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{
    CODEC_TYPE_FLAC, CODEC_TYPE_MP3, CODEC_TYPE_NULL, CODEC_TYPE_VORBIS, CodecType, DecoderOptions,
};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use super::file_preview_audio::{LoadedAudio, WAVEFORM_BINS, create_private_temp_file};
use super::file_preview_image::format_byte_size;

/// Upper bound on decoded `s16le` PCM written to the temporary playback file.
const MAX_DECODED_PCM_BYTES: u64 = 256 * 1024 * 1024;

pub(super) fn decode_audio_bytes(
    bytes: Vec<u8>,
    file_bytes: usize,
    hint_ext: Option<&str>,
) -> Result<LoadedAudio, String> {
    if bytes.is_empty() {
        return Err("Audio file is empty".into());
    }
    let mut hint = Hint::new();
    if let Some(ext) = hint_ext {
        hint.with_extension(ext);
    }
    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|err| format!("Unsupported or corrupted audio file: {err}"))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .or_else(|| {
            format
                .tracks()
                .iter()
                .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        })
        .ok_or_else(|| "No supported audio track found".to_owned())?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let format_label = audio_format_label(codec_params.codec, hint_ext);
    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|err| format!("Unsupported audio codec: {err}"))?;

    let (temp_file, raw_file) = create_private_temp_file("pcm")?;
    let mut writer = BufWriter::with_capacity(64 * 1024, raw_file);
    let mut sample_buf: Option<SampleBuffer<i16>> = None;
    let mut sample_rate = codec_params.sample_rate.unwrap_or(0);
    let mut out_channels: u16 = 0;
    let mut total_frames: u64 = 0;
    let mut pcm_bytes: u64 = 0;
    let mut block_peaks: Vec<u16> = Vec::new();
    let mut block_peak: u16 = 0;
    let mut block_frames: u32 = 0;
    let mut scratch: Vec<u8> = Vec::with_capacity(16 * 1024);

    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                if total_frames > 0 {
                    break;
                }
                return Err(format!("Failed to read audio stream: {err}"));
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(buf) => buf,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(err) => {
                if total_frames > 0 {
                    break;
                }
                return Err(format!("Failed to decode audio packet: {err}"));
            }
        };
        let spec = *decoded.spec();
        let src_channels = spec.channels.count();
        if src_channels == 0 || spec.rate == 0 {
            continue;
        }
        if out_channels == 0 {
            sample_rate = spec.rate;
            out_channels = if src_channels == 1 { 1 } else { 2 };
        }
        let needed = decoded.capacity() as u64;
        let sbuf = match sample_buf.as_mut() {
            Some(buf) if buf.capacity() >= decoded.capacity() * src_channels => buf,
            _ => sample_buf.insert(SampleBuffer::<i16>::new(needed, spec)),
        };
        sbuf.copy_interleaved_ref(decoded);
        let samples = sbuf.samples();
        let frames_per_block = (sample_rate / 100).max(1);
        scratch.clear();

        for frame in samples.chunks_exact(src_channels) {
            let (peak, frame_bytes) = if out_channels == 1 {
                let s = frame[0];
                scratch.extend_from_slice(&s.to_le_bytes());
                (s.unsigned_abs(), 2u64)
            } else if src_channels == 1 {
                let s = frame[0];
                scratch.extend_from_slice(&s.to_le_bytes());
                scratch.extend_from_slice(&s.to_le_bytes());
                (s.unsigned_abs(), 4u64)
            } else {
                let (l, r) = downmix_stereo(frame);
                scratch.extend_from_slice(&l.to_le_bytes());
                scratch.extend_from_slice(&r.to_le_bytes());
                (l.unsigned_abs().max(r.unsigned_abs()), 4u64)
            };
            pcm_bytes = pcm_bytes.saturating_add(frame_bytes);
            if pcm_bytes > MAX_DECODED_PCM_BYTES {
                return Err(format!(
                    "Decoded audio exceeds {} limit",
                    format_byte_size(MAX_DECODED_PCM_BYTES as usize)
                ));
            }
            total_frames = total_frames.saturating_add(1);
            block_peak = block_peak.max(peak);
            block_frames += 1;
            if block_frames >= frames_per_block {
                block_peaks.push(block_peak);
                block_peak = 0;
                block_frames = 0;
            }
        }
        writer
            .write_all(&scratch)
            .map_err(|err| format!("Failed to buffer decoded audio: {err}"))?;
    }
    writer
        .flush()
        .map_err(|err| format!("Failed to finalize decoded audio: {err}"))?;
    drop(writer);

    if total_frames == 0 || sample_rate == 0 || out_channels == 0 {
        return Err("Audio file contains no playable samples".into());
    }
    if block_frames > 0 {
        block_peaks.push(block_peak);
    }
    let duration_ms = total_frames.saturating_mul(1000) / u64::from(sample_rate);
    let waveform = build_waveform_bins(&block_peaks, WAVEFORM_BINS);
    Ok(LoadedAudio::new(
        format_label,
        sample_rate,
        out_channels,
        duration_ms,
        file_bytes,
        pcm_bytes,
        waveform,
        Arc::new(temp_file),
    ))
}

fn downmix_stereo(frame: &[i16]) -> (i16, i16) {
    if frame.len() == 2 {
        return (frame[0], frame[1]);
    }
    let mut left_sum = 0i32;
    let mut right_sum = 0i32;
    let mut left_n = 0i32;
    let mut right_n = 0i32;
    for (idx, &sample) in frame.iter().enumerate() {
        if idx.is_multiple_of(2) {
            left_sum += i32::from(sample);
            left_n += 1;
        } else {
            right_sum += i32::from(sample);
            right_n += 1;
        }
    }
    let l = (left_sum / left_n.max(1)).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    let r = (right_sum / right_n.max(1)).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    (l, r)
}

fn build_waveform_bins(peaks: &[u16], bins: usize) -> Vec<u8> {
    if bins == 0 {
        return Vec::new();
    }
    let max_peak = peaks.iter().copied().max().unwrap_or(0);
    if peaks.is_empty() || max_peak == 0 {
        return vec![0; bins];
    }
    let denom = f64::from(max_peak);
    (0..bins)
        .map(|bin| {
            let start = bin * peaks.len() / bins;
            let end = ((bin + 1) * peaks.len() / bins)
                .max(start + 1)
                .min(peaks.len());
            let local_max = peaks[start..end].iter().copied().max().unwrap_or(0);
            let norm = (f64::from(local_max) / denom).clamp(0.0, 1.0).powf(0.65);
            (norm * 255.0).round().clamp(0.0, 255.0) as u8
        })
        .collect()
}

pub(super) fn path_extension(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then_some(ext)
}

fn audio_format_label(codec: CodecType, hint_ext: Option<&str>) -> &'static str {
    if codec == CODEC_TYPE_MP3 {
        return "MP3";
    }
    if codec == CODEC_TYPE_FLAC {
        return "FLAC";
    }
    if codec == CODEC_TYPE_VORBIS {
        return "OGG";
    }
    if let Some(ext) = hint_ext {
        if ext.eq_ignore_ascii_case("wav") {
            return "WAV";
        }
        if ext.eq_ignore_ascii_case("mp3") {
            return "MP3";
        }
        if ext.eq_ignore_ascii_case("ogg") {
            return "OGG";
        }
        if ext.eq_ignore_ascii_case("flac") {
            return "FLAC";
        }
    }
    "AUDIO"
}
