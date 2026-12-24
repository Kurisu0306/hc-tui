// Derived from herdr src/raw_input.rs (Apache-2.0).
//! Complete-chunk draining, kept separate from stream framing.

use super::*;

impl RawInputByteFramer {
    pub(super) fn drain_available_chunks(&mut self) -> Vec<Vec<u8>> {
        let mut chunks = Vec::new();

        loop {
            if let Some(prefix) = &self.timed_out_mouse_prefix {
                match classify_sgr_mouse_continuation(prefix, &self.buffer) {
                    SgrMouseContinuation::Incomplete => break,
                    SgrMouseContinuation::Complete(len) => {
                        self.buffer.drain(..len);
                    }
                    SgrMouseContinuation::Invalid => {}
                }
                self.timed_out_mouse_prefix = None;
            }

            if self.lone_escape_recently_flushed {
                if starts_with_incomplete_orphaned_sgr_mouse_tail(&self.buffer) {
                    break;
                }
                if discard_complete_orphaned_sgr_mouse_tail(&mut self.buffer) {
                    self.lone_escape_recently_flushed = false;
                    continue;
                }
                self.lone_escape_recently_flushed = false;
            }

            if let Some(family) = self.discard_until {
                if family == ControlStringFamily::HostReplyCsi {
                    if discard_host_reply_csi_tail(&mut self.buffer, &mut self.discarded_tail_bytes)
                    {
                        self.discard_until = None;
                        self.discarded_tail_bytes = 0;
                        continue;
                    }
                    break;
                }
                let Some(terminator_len) =
                    control_string_terminator_for_family(&self.buffer, family)
                else {
                    break;
                };
                self.buffer.drain(..terminator_len);
                self.discard_until = None;
                self.discarded_tail_bytes = 0;
                continue;
            }

            // Kitty key reports carry Alt in their modifiers and are
            // never Alt-prefixed, so ESC before a complete report is
            // its own key. WezTerm sends an Escape press as bare ESC
            // and the release as a report, and a quick tap delivers
            // both together (#1266).
            if self.buffer.starts_with(b"\x1b\x1b")
                && (self.split_coalesced_escape || starts_with_kitty_key_report(&self.buffer[1..]))
            {
                chunks.push(vec![ESC]);
                self.buffer.drain(..1);
                continue;
            }

            let Some((event, consumed)) = crate::raw_events::extract_one_event(&self.buffer) else {
                break;
            };
            use crate::host::HostReply as H;
            if matches!(event, Decoded::Reply(H::KittyGraphics(_))) {
                if !self.host_graphics_reply_awaited {
                    // Outside its window a graphics APC is not a host
                    // reply; consume it instead of letting the chunk
                    // decode again as one.
                    self.held_pending_host_reply_esc = false;
                    self.buffer.drain(..consumed);
                    continue;
                }
                self.host_graphics_reply_awaited = false;
            } else if matches!(event, Decoded::Reply(H::PrimaryDeviceAttributes)) {
                // The DA canary ends the probe: a host that did not
                // answer before it does not support graphics.
                self.host_graphics_reply_awaited = false;
            }
            if matches!(
                event,
                Decoded::Reply(H::Foreground(_) | H::Background(_) | H::Palette(..))
            ) {
                self.host_color_replies_awaited = self.host_color_replies_awaited.saturating_sub(1);
            } else if matches!(event, Decoded::Reply(H::CellSize { .. })) {
                self.host_cell_size_replies_awaited =
                    self.host_cell_size_replies_awaited.saturating_sub(1);
            } else if self.host_appearance_query_on_focus
                && matches!(event, Decoded::Ui(crate::app::UiEvent::Focus(true)))
            {
                self.host_appearance_query_sent();
            } else if matches!(event, Decoded::Reply(H::Dark | H::Light)) {
                self.host_appearance_reply_awaited = false;
                if self.host_color_scheme_change_tracking {
                    self.host_color_query_sent();
                }
            }
            if is_host_reply_event(&event) && self.host_reply_activity_at.is_some() {
                // Long reply bursts (256 palette entries) stay protected.
                self.host_reply_activity_at = Some(Instant::now());
            }
            self.held_pending_host_reply_esc = false;
            chunks.push(self.buffer[..consumed].to_vec());
            self.buffer.drain(..consumed);
        }

        chunks
    }
}
