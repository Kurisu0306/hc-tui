//! Host audio player process spawning (Linux/Unix WAV-over-stdin backends and
//! macOS `afplay`). Always compiled so clippy and cross-platform builds verify
//! it, while tests inject a silent stub spawner.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::file_preview_player::{
    AudioPlayerHandle, FinishedHandle, PlaybackPoll, PlaybackRequest, build_wav_header,
    pcm_slice_range,
};

#[cfg_attr(test, allow(dead_code))]
pub(super) fn spawn_host_audio_player(
    req: PlaybackRequest,
) -> Result<Box<dyn AudioPlayerHandle>, String> {
    let (offset, remaining) = pcm_slice_range(&req);
    if remaining == 0 {
        return Ok(Box::new(FinishedHandle));
    }
    #[cfg(target_os = "macos")]
    {
        spawn_macos_afplay(&req, offset, remaining)
    }
    #[cfg(not(target_os = "macos"))]
    {
        spawn_stdin_wav_player(&req, offset, remaining)
    }
}

struct HostProcessHandle {
    child: Option<Child>,
    stderr: Option<ChildStderr>,
    cancelled: Arc<AtomicBool>,
    player_name: &'static str,
    #[cfg(target_os = "macos")]
    _temp_wav: Option<super::file_preview_audio::TempAudioFile>,
}

impl AudioPlayerHandle for HostProcessHandle {
    fn poll_status(&mut self) -> PlaybackPoll {
        let Some(child) = self.child.as_mut() else {
            return PlaybackPoll::Finished;
        };
        match child.try_wait() {
            Ok(None) => PlaybackPoll::Running,
            Ok(Some(status)) => {
                self.child = None;
                if status.success() {
                    PlaybackPoll::Finished
                } else {
                    let detail = read_stderr_line(self.stderr.take())
                        .unwrap_or_else(|| format!("exited with {status}"));
                    PlaybackPoll::Failed(format!("{}: {detail}", self.player_name))
                }
            }
            Err(err) => {
                self.child = None;
                PlaybackPoll::Failed(format!("{}: {err}", self.player_name))
            }
        }
    }

    fn stop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.stderr = None;
    }
}

impl Drop for HostProcessHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn read_stderr_line(stderr: Option<ChildStderr>) -> Option<String> {
    let mut stderr = stderr?;
    let mut buf = Vec::new();
    let _ = stderr.by_ref().take(512).read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))]
fn spawn_macos_afplay(
    req: &PlaybackRequest,
    offset: u64,
    remaining: u64,
) -> Result<Box<dyn AudioPlayerHandle>, String> {
    let program = find_in_path("afplay")
        .or_else(|| {
            let sys = PathBuf::from("/usr/bin/afplay");
            sys.is_file().then_some(sys)
        })
        .ok_or_else(|| "No host audio player found (afplay missing)".to_owned())?;
    let (temp_wav, mut out) = super::file_preview_audio::create_private_temp_file("wav")?;
    let data_bytes = remaining.min(u64::from(u32::MAX - 36)) as u32;
    let header = build_wav_header(req.sample_rate, req.channels, data_bytes);
    out.write_all(&header)
        .map_err(|err| format!("Failed to prepare WAV playback buffer: {err}"))?;
    let mut src = std::fs::File::open(&req.pcm_path)
        .map_err(|err| format!("Failed to read decoded audio buffer: {err}"))?;
    src.seek(SeekFrom::Start(offset))
        .map_err(|err| format!("Failed to seek decoded audio buffer: {err}"))?;
    std::io::copy(&mut src.take(u64::from(data_bytes)), &mut out)
        .map_err(|err| format!("Failed to write WAV playback slice: {err}"))?;
    out.flush()
        .map_err(|err| format!("Failed to flush WAV playback slice: {err}"))?;
    drop(out);

    let mut child = Command::new(program)
        .arg(temp_wav.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("afplay: {err}"))?;
    let stderr = child.stderr.take();
    Ok(Box::new(HostProcessHandle {
        child: Some(child),
        stderr,
        cancelled: Arc::new(AtomicBool::new(false)),
        player_name: "afplay",
        _temp_wav: Some(temp_wav),
    }))
}

#[cfg(not(target_os = "macos"))]
#[cfg_attr(test, allow(dead_code))]
fn spawn_stdin_wav_player(
    req: &PlaybackRequest,
    offset: u64,
    remaining: u64,
) -> Result<Box<dyn AudioPlayerHandle>, String> {
    let Some((name, program, args)) = detect_stdin_wav_player() else {
        return Err(
            "No host audio player found (install pipewire, pulseaudio, ffmpeg, sox, or alsa-utils)"
                .into(),
        );
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("{name}: {err}"))?;
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{name}: failed to open audio input pipe"));
    };
    let stderr = child.stderr.take();
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel_thread = Arc::clone(&cancelled);
    let pcm_path = req.pcm_path.clone();
    let sample_rate = req.sample_rate;
    let channels = req.channels;
    let data_bytes = remaining.min(u64::from(u32::MAX - 36)) as u32;

    let _ = std::thread::Builder::new()
        .name("hc-audio-feed".into())
        .spawn(move || {
            let Ok(mut src) = std::fs::File::open(pcm_path) else {
                return;
            };
            if src.seek(SeekFrom::Start(offset)).is_err() {
                return;
            }
            let header = build_wav_header(sample_rate, channels, data_bytes);
            if stdin.write_all(&header).is_err() {
                return;
            }
            let mut left = usize::try_from(data_bytes).unwrap_or(0);
            let mut buf = [0u8; 16 * 1024];
            while left > 0 && !cancel_thread.load(Ordering::Relaxed) {
                let want = buf.len().min(left);
                match src.read(&mut buf[..want]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if stdin.write_all(&buf[..n]).is_err() {
                            break;
                        }
                        left -= n;
                    }
                }
            }
            let _ = stdin.flush();
        });

    Ok(Box::new(HostProcessHandle {
        child: Some(child),
        stderr,
        cancelled,
        player_name: name,
    }))
}

#[cfg(not(target_os = "macos"))]
#[cfg_attr(test, allow(dead_code))]
fn detect_stdin_wav_player() -> Option<(&'static str, PathBuf, &'static [&'static str])> {
    if pipewire_socket_present()
        && let Some(path) = find_in_path("pw-play")
    {
        return Some(("pw-play", path, &["-"]));
    }
    const CANDIDATES: &[(&str, &[&str])] = &[
        ("paplay", &[]),
        ("pw-play", &["-"]),
        (
            "ffplay",
            &["-nodisp", "-autoexit", "-loglevel", "error", "-i", "pipe:0"],
        ),
        ("play", &["-q", "-t", "wav", "-"]),
        ("aplay", &["-q", "-t", "wav", "-"]),
    ];
    for &(name, args) in CANDIDATES {
        if let Some(path) = find_in_path(name) {
            return Some((name, path, args));
        }
    }
    None
}

#[cfg(not(target_os = "macos"))]
#[cfg_attr(test, allow(dead_code))]
fn pipewire_socket_present() -> bool {
    if std::env::var_os("PIPEWIRE_REMOTE").is_some() {
        return true;
    }
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .is_some_and(|dir| dir.join("pipewire-0").exists())
}

#[cfg_attr(test, allow(dead_code))]
fn find_in_path(program: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(program);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
#[cfg_attr(test, allow(dead_code))]
fn is_executable_file(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && (meta.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
#[cfg_attr(test, allow(dead_code))]
fn is_executable_file(path: &std::path::Path) -> bool {
    path.is_file()
}
