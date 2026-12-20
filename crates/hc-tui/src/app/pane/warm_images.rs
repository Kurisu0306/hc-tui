//! A screen replay from the core lands in a VT that may still hold the
//! program's images: a warm attach, and the repaint after a resize. The
//! replay erases the display with `ED2` and enters the alternate screen with
//! `?1049h`; both make libghostty delete the screen's images, and the replay
//! carries no pixels to bring them back. The program is still showing those
//! images, so the replay is rewritten to erase without touching them. Only
//! the core's own replay passes through here; an `ED2` the program sends
//! later still clears its images.
//!
//! Primary and alternate screen keep separate images. An in-place replay
//! on the alternate screen can skip re-entering it, keeping the cursor save
//! and mode `1049`. The core's replay usually resets the screen modes
//! first: it leaves the alternate screen, repaints the primary one, then
//! enters the alternate screen again. For a VT that was on the alternate
//! screen, that exit switches with `?47l` and the re-entry switches back
//! with `?47h`, resets the pen and erases only the text, so the app's paint
//! lands on the alternate screen and its images stay. libghostty keeps modes
//! 47, 1047 and 1049 as separate flags, so once the replay ends they are set
//! to what the core's replay means: 47 and 1047 off, 1049 on exactly when
//! the alternate screen shows. Apps that entered with `?47h` or `?1047h`
//! are replayed with `?1049h` too and keep their images the same way.

/// Home, then erase the display: what the core sends before every screen.
const HOME_ERASE_DISPLAY: &[u8] = b"\x1b[H\x1b[2J";
/// The same erase from the home position, which images survive.
const HOME_ERASE_BELOW: &[u8] = b"\x1b[H\x1b[0J";
/// Enter the alternate screen, clearing it and saving the cursor.
const ENTER_ALT_CLEARING: &[u8] = b"\x1b[?1049h";
/// The cursor save alone, when already on the alternate screen.
const SAVE_CURSOR: &[u8] = b"\x1b7";
/// Leave the alternate screen without clearing it or restoring the cursor.
const LEAVE_ALT_KEEPING: &[u8] = b"\x1b[?47l";
/// Return to the alternate screen the replay left: save the cursor like
/// `?1049h` and switch without clearing. `?47h` copies the primary screen's
/// pen, origin mode and margins, so a soft reset comes before the home and
/// erase; the erase then reaches every row with the default background and
/// spares the images.
const REENTER_ALT_KEEPING: &[u8] = b"\x1b7\x1b[?47h\x1b[!p\x1b[H\x1b[0J";
const PATTERNS: [&[u8]; 5] = [
    HOME_ERASE_DISPLAY,
    ENTER_ALT_CLEARING,
    b"\x1b[?1049l",
    b"\x1b[?1047l",
    b"\x1b[?47l",
];

/// Rewrites a replay that may arrive in pieces. The end of a piece that
/// could start a pattern waits for the next piece.
pub(super) struct ReplayRewriter {
    /// The VT was on the alternate screen when the replay began.
    keep_alt: bool,
    /// The replay has left that alternate screen and not re-entered it yet.
    left_alt: bool,
    carry: Vec<u8>,
}

impl ReplayRewriter {
    /// The rewriter for a replay into `vt`, or `None` when the VT stores no
    /// images and the replay can pass unchanged.
    pub(super) fn for_vt(vt: &hc_vt::Vt) -> Option<Self> {
        vt.kitty_graphics_enabled().then(|| Self {
            keep_alt: vt.alt_screen() == Ok(true),
            left_alt: false,
            carry: Vec::new(),
        })
    }

    /// The rewritten form of `bytes`, less a held-back tail.
    pub(super) fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut data = std::mem::take(&mut self.carry);
        data.extend_from_slice(bytes);
        let mut out = Vec::with_capacity(data.len());
        let mut rest = data.as_slice();
        while let Some(at) = rest.iter().position(|&byte| byte == b'\x1b') {
            out.extend_from_slice(&rest[..at]);
            rest = &rest[at..];
            if let Some(pattern) = PATTERNS
                .into_iter()
                .find(|pattern| rest.starts_with(pattern))
            {
                let replacement = match pattern {
                    HOME_ERASE_DISPLAY => HOME_ERASE_BELOW,
                    ENTER_ALT_CLEARING if self.keep_alt && self.left_alt => {
                        self.left_alt = false;
                        REENTER_ALT_KEEPING
                    }
                    ENTER_ALT_CLEARING if self.keep_alt => SAVE_CURSOR,
                    ENTER_ALT_CLEARING => pattern,
                    // Any exit leaves the alternate screen with its images
                    // in place, even across DATA chunks.
                    _ if self.keep_alt => {
                        self.left_alt = true;
                        LEAVE_ALT_KEEPING
                    }
                    _ => pattern,
                };
                out.extend_from_slice(replacement);
                rest = &rest[pattern.len()..];
            } else if PATTERNS.iter().any(|pattern| pattern.starts_with(rest)) {
                self.carry.extend_from_slice(rest);
                return out;
            } else {
                out.push(rest[0]);
                rest = &rest[1..];
            }
        }
        out.extend_from_slice(rest);
        out
    }

    /// The held-back tail, unchanged. A second replay may still follow,
    /// so the screen state the rewriter tracks stays.
    pub(super) fn flush(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.carry)
    }

    /// Ends the replay in `vt`: feeds the held-back tail, then sets the
    /// screen-mode flags the rewrite left as the core's replay means them.
    pub(super) fn finish(&mut self, vt: &mut hc_vt::Vt) {
        vt.feed(&self.flush());
        settle_screen_modes(vt);
    }
}

/// Modes 47 and 1047 off and 1049 on exactly when the alternate screen
/// shows, without the side effects of feeding the sequences.
fn settle_screen_modes(vt: &mut hc_vt::Vt) {
    let alt = vt.alt_screen() == Ok(true);
    for (mode, value) in [(47, false), (1047, false), (1049, alt)] {
        // The flag only reports state; a VT that refuses it keeps working.
        let _ = vt.set_mode_flag(mode, value);
    }
}

/// Feeds a whole replay into `vt` in a form that keeps the screen's images.
pub(super) fn feed_keeping_images(vt: &mut hc_vt::Vt, replay: &[u8]) {
    let Some(mut rewriter) = ReplayRewriter::for_vt(vt) else {
        vt.feed(replay);
        return;
    };
    vt.feed(&rewriter.push(replay));
    rewriter.finish(vt);
}

/// A whole replay in a form that keeps the screen's images.
#[cfg(test)]
fn keep_images(vt: &hc_vt::Vt, replay: &[u8]) -> Vec<u8> {
    let Some(mut rewriter) = ReplayRewriter::for_vt(vt) else {
        return replay.to_vec();
    };
    let mut out = rewriter.push(replay);
    out.extend(rewriter.flush());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use hc_vt::Vt;

    fn graphics_vt() -> Vt {
        let mut vt = Vt::new(80, 24, 0);
        vt.enable_kitty_graphics().unwrap();
        vt
    }

    #[test]
    fn erase_stops_deleting_images_and_entering_the_alt_screen_is_kept() {
        let vt = graphics_vt();
        let replay = b"\x18\x1b[!p\x1b[?1049h\x1b[H\x1b[2Jtext\x1b[H\x1b[2J";
        assert_eq!(
            keep_images(&vt, replay),
            b"\x18\x1b[!p\x1b[?1049h\x1b[H\x1b[0Jtext\x1b[H\x1b[0J"
        );
    }

    #[test]
    fn a_vt_already_on_the_alt_screen_only_saves_the_cursor() {
        let mut vt = graphics_vt();
        vt.feed(b"\x1b[?1049h");
        assert_eq!(
            keep_images(&vt, b"\x1b[?1049h\x1b[H\x1b[2J"),
            b"\x1b7\x1b[H\x1b[0J"
        );
    }

    #[test]
    fn a_replay_that_leaves_alt_returns_to_it_keeping_images_across_chunks() {
        let mut vt = graphics_vt();
        vt.feed(ENTER_ALT_CLEARING);
        for leave in [b"\x1b[?1049l".as_slice(), b"\x1b[?1047l", b"\x1b[?47l"] {
            let replay = [leave, ENTER_ALT_CLEARING, HOME_ERASE_DISPLAY, b"editor"].concat();
            let expected = [
                LEAVE_ALT_KEEPING,
                REENTER_ALT_KEEPING,
                HOME_ERASE_BELOW,
                b"editor",
            ]
            .concat();
            for split in 0..=replay.len() {
                let mut rewriter = ReplayRewriter::for_vt(&vt).unwrap();
                let mut out = rewriter.push(&replay[..split]);
                out.extend(rewriter.push(&replay[split..]));
                out.extend(rewriter.flush());
                assert_eq!(out, expected, "split at {split}");
            }
        }
    }

    #[test]
    fn a_replay_without_rewrite_sequences_is_unchanged() {
        let vt = graphics_vt();
        let replay = b"\x18\x1b[!p\x1b[1;1Hrow";
        assert_eq!(keep_images(&vt, replay), replay);
    }

    #[test]
    fn a_vt_without_images_gets_the_replay_as_sent() {
        let vt = Vt::new(80, 24, 0);
        let replay = b"\x1b[H\x1b[2J";
        assert_eq!(keep_images(&vt, replay), replay);
    }

    #[test]
    fn a_pattern_split_across_pieces_is_still_rewritten() {
        let vt = graphics_vt();
        let replay = b"ab\x1b[?1049h\x1b[H\x1b[2Jcd\x1b[H\x1b[2J";
        let whole = keep_images(&vt, replay);
        for split in 0..=replay.len() {
            let mut rewriter = ReplayRewriter::for_vt(&vt).unwrap();
            let mut out = rewriter.push(&replay[..split]);
            out.extend(rewriter.push(&replay[split..]));
            out.extend(rewriter.flush());
            assert_eq!(out, whole, "split at {split}");
        }
    }
}
