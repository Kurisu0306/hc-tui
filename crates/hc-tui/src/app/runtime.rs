// Derived from herdr src/client/shell/input.rs and composition.rs (Apache-2.0).
use super::wake::{self, WakeKind};
use super::*;

impl App {
    /// Draw once the scheduler permits. Backend errors propagate so the
    /// caller's RAII restores the terminal instead of silently
    /// continuing a broken frame loop.
    pub(super) fn maybe_draw<B: Backend + crate::ansi::FrameCursor>(
        &mut self,
        term: &mut Terminal<B>,
        now: Instant,
    ) -> Result<(), B::Error> {
        if !self.sched.due_now(now) {
            return Ok(());
        }
        // The host terminal still owes earlier output (it stopped reading
        // its pty): composing another frame would only queue stale cells.
        // Keep handling input and draw the latest state once it drains.
        if crate::host_out::defer_until_drained() {
            self.sched.park();
            return Ok(());
        }
        // A queued write was lost: the host no longer matches the last
        // frame, so the next one repaints from scratch.
        if crate::host_out::take_write_failed() {
            term.clear()?;
        }
        let before = self
            .probe
            .terminal_bytes
            .load(std::sync::atomic::Ordering::Relaxed);
        let size = term.size()?;
        self.sync_tiled_geometry(size.width, size.height);
        // The same lifecycle ratatui's `try_draw` runs, except the
        // resolved host cursor is handed to the backend between compose
        // and apply, so `flush` can emit it inside the synchronized
        // block — `term.draw` would expose no hook between them.
        term.autoresize()?;
        {
            let mut frame = term.get_frame();
            draw::draw(self, &mut frame, now);
        }
        let frame_links = std::mem::take(&mut self.frame_hyperlinks);
        if term.backend().clear_owed() {
            self.emitted_hyperlinks.clear();
        }
        let link_repaints: Vec<(u16, u16, ratatui::buffer::Cell)> = {
            let buf = term.current_buffer_mut();
            frame_links
                .changed_coords(&self.emitted_hyperlinks)
                .into_iter()
                .filter_map(|(x, y)| {
                    let cell = buf.cell((x, y))?;
                    (cell.diff_option != ratatui::buffer::CellDiffOption::Skip)
                        .then(|| (x, y, cell.clone()))
                })
                .collect()
        };
        term.backend_mut()
            .set_frame_hyperlinks(frame_links.clone(), link_repaints);
        let graphics = self.frame_graphics(term.backend().clear_owed());
        term.backend_mut().set_frame_graphics(graphics);
        term.backend_mut()
            .set_frame_cursor(self.resolve_host_cursor());
        term.apply_buffer_with_cursor(None)?;
        self.emitted_hyperlinks = frame_links;
        if term.backend().emitted() {
            self.sched.drew(now);
            if self.pace_vscode {
                let after = self
                    .probe
                    .terminal_bytes
                    .load(std::sync::atomic::Ordering::Relaxed);
                self.sched.pace_vscode(now, after.saturating_sub(before));
            }
            self.probe
                .draws
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        } else {
            self.sched.unarm();
            self.probe
                .elided_draws
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }

    /// The kitty graphics commands that bring the host's images in line
    /// with the composed frame. `host_cleared` is true when the frame
    /// clears the host screen, which drops its images.
    pub(super) fn frame_graphics(&mut self, host_cleared: bool) -> Vec<u8> {
        let enabled = self.host_graphics_enabled();
        let mut graphics = std::mem::take(&mut self.graphics);
        let mut commands = Vec::new();
        let wanted = std::mem::take(&mut self.graphics_frame);
        let occlusion = std::mem::take(&mut self.graphics_occlusion);
        if host_cleared || !enabled {
            graphics.release_all_into(&mut commands);
        }
        if enabled {
            graphics.encode_into(&mut commands, &wanted, &occlusion, |want, visit| {
                if want.pane == file_preview::PREVIEW_GRAPHICS_PANE {
                    if let Some((info, bytes)) = self.preview_image_pixels(want.image.id)
                        && info == want.image
                    {
                        visit(info, bytes);
                    }
                    return;
                }
                let Some(vt) = self.displayed_pane(&want.pane).and_then(|p| p.vt_ref()) else {
                    return;
                };
                // The program may have replaced the picture since this frame
                // read its details: wait for the next frame.
                vt.with_kitty_image_bytes(want.image.id, |info, bytes| {
                    if info == want.image {
                        visit(info, bytes);
                    }
                });
            });
        }
        self.graphics = graphics;
        commands
    }

    /// Frees the images this client uploaded to the host terminal.
    pub(super) fn release_host_images(&mut self) {
        let images = self.graphics.release_all();
        if !images.is_empty() {
            let _ = (self.host_control)(&images);
        }
    }

    /// Resolves the frame's cursor wish into the host-cursor state the
    /// backend emits inside the synchronized block — the reference's
    /// `resolve_host_cursor_state` (protocol/render_ansi.rs): a visible
    /// position updates the hidden-cursor memory, an explicit anchor
    /// keeps it, and with neither the memory (or bottom-right) applies
    /// with the terminal's own shape.
    pub(super) fn resolve_host_cursor(&mut self) -> crate::ansi::HostCursor {
        let wish = self.want_cursor;
        let (width, height) = self.area;
        let clamp = |(x, y): (u16, u16)| {
            (
                x.min(width.saturating_sub(1)),
                y.min(height.saturating_sub(1)),
            )
        };
        let shape = || crate::ansi::cursor_shape_param(wish.shape, wish.blinking);
        if let Some(position) = wish.pos.map(clamp) {
            self.last_visible_cursor = Some(position);
            return crate::ansi::HostCursor {
                x: position.0,
                y: position.1,
                visible: true,
                shape: shape(),
            };
        }
        if let Some(position) = wish.anchor.map(clamp) {
            return crate::ansi::HostCursor {
                x: position.0,
                y: position.1,
                visible: false,
                shape: shape(),
            };
        }
        let (x, y) = self
            .last_visible_cursor
            .map(clamp)
            .unwrap_or((width.saturating_sub(1), height.saturating_sub(1)));
        crate::ansi::HostCursor {
            x,
            y,
            visible: false,
            shape: 0,
        }
    }

    /// The loop: await input, watcher publishes, pane events and the
    /// one-shot deadline — nothing else wakes it. A draw backend error
    /// ends the run so the caller's RAII restores the terminal.
    pub async fn run<B: Backend + crate::ansi::FrameCursor>(
        &mut self,
        term: &mut Terminal<B>,
        events: &mut mpsc::Receiver<UiEvent>,
        replies: &mut mpsc::Receiver<crate::host::HostReply>,
    ) -> Result<(), B::Error> {
        self.seen = self.watcher.version();
        // The real terminal size seeds `area` — a `^B b` pressed before
        // the first Resize event must still see the true width.
        self.area = term
            .size()
            .map(|s| (s.width, s.height))
            .unwrap_or(self.area);
        self.on_view();
        self.sched.mark_dirty(Instant::now());
        let mut replies_open = true;
        let mut seen_open = true;
        let mut waiting_open = true;
        let mut branch_open = true;
        let mut pane_open = true;
        let mut image_read_done_open = true;
        let mut update_open = true;
        let mut file_preview_open = true;
        let mut need_pane_sync = true;
        // Set by an input turn, cleared by a pane turn: see `yield_input`.
        let mut pane_owed = false;
        let mut pending_event: Option<UiEvent> = None;
        let mut consecutive_mouse_turns: u8 = 0;
        while !self.quitting {
            let wake = self.wake_deadline();
            self.probe
                .wakeups
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if wake.is_some() {
                self.probe
                    .timers
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.sched.armed_timer();
            }
            let marks = self.sched.marks();
            // A wakeup alone is never a draw reason — each arm reports
            // whether it changed state the frame can show. `on_view`,
            // `on_operation` and `show_notice` mark the scheduler
            // themselves (seen-ack, published projection, notices).
            let mut dirty = false;
            let mut serviced_pane = false;
            let mut yield_after = false;
            let mut kind = WakeKind::None;
            // Input outranks pane events, but after an input turn it
            // yields once to queued attach reports. Under a key flood (a
            // paste the host sent unbracketed, one key per char) `biased`
            // would otherwise never poll `pane_rx`: the writer parks on
            // its progress report, stops draining, and pending input
            // overflows its bound after a few hundred keys. The input
            // turn's own `yield_now` below is the other half.
            let yield_input = pane_owed && pane_open && !self.pane_rx.is_empty();
            tokio::select! {
                biased;
                // A continuous pane stream must not starve the one repaint
                // owed to a host that has resumed reading.
                _ = crate::host_out::drained() => {
                    dirty = self.sched.unpark(Instant::now());
                    kind = WakeKind::Deadline;
                },
                ev = wake::recv_event(&mut pending_event, events), if !yield_input => match ev {
                    Some(ev) => {
                        let batch = self.drain_input_batch(
                            ev,
                            wake,
                            events,
                            &mut pending_event,
                            &mut pane_open,
                            &mut consecutive_mouse_turns,
                        );
                        dirty |= batch.dirty;
                        serviced_pane = batch.serviced_pane;
                        yield_after = batch.yield_after;
                        kind = WakeKind::Input;
                    }
                    None => break, // input source ended: clean exit
                },
                reply = replies.recv(), if replies_open => match reply {
                    Some(first) => {
                        let batch = wake::drain_replies(replies, first, &mut replies_open);
                        dirty |= self.on_host_replies(batch);
                        kind = WakeKind::Replies;
                    }
                    None => replies_open = false,
                },
                _ = self.watcher.changed_since(self.seen) => {
                    self.on_view();
                    kind = WakeKind::View;
                },
                result = Self::operation_result(&mut self.operations) => {
                    self.on_operation(result);
                    kind = WakeKind::View;
                },
                report = Self::core_start_report(&mut self.core_start) => {
                    self.on_core_start(report);
                    kind = WakeKind::View;
                },
                report = Self::update_check_report(&mut self.update_check) => {
                    self.on_update_check(report);
                    kind = WakeKind::View;
                },
                ev = self.update_rx.recv(), if update_open => match ev {
                    Some(first) => {
                        self.on_update_event(first);
                        while let Ok(ev) = self.update_rx.try_recv() {
                            self.on_update_event(ev);
                        }
                        dirty = true;
                        kind = WakeKind::View;
                    }
                    None => update_open = false,
                },
                resp = self.file_preview_rx.recv(), if file_preview_open => match resp {
                    Some(first) => {
                        self.on_file_preview_response(first);
                        while let Ok(resp) = self.file_preview_rx.try_recv() {
                            self.on_file_preview_response(resp);
                        }
                        dirty = true;
                        kind = WakeKind::View;
                    }
                    None => file_preview_open = false,
                },
                seen = self.seen_rx.recv(), if seen_open => match seen {
                    Some(first) => {
                        self.on_seen_result(first);
                        while let Ok(seen) = self.seen_rx.try_recv() {
                            self.on_seen_result(seen);
                        }
                        kind = WakeKind::Seen;
                    }
                    None => seen_open = false,
                },
                outcome = self.waiting_rx.recv(), if waiting_open => match outcome {
                    Some(first) => {
                        self.on_waiting_result(first);
                        while let Ok(outcome) = self.waiting_rx.try_recv() {
                            self.on_waiting_result(outcome);
                        }
                        kind = WakeKind::Waiting;
                    }
                    None => waiting_open = false,
                },
                reply = self.branch.rx.recv(), if branch_open => match reply {
                    Some(first) => {
                        self.on_branch_reply(first);
                        while let Ok(reply) = self.branch.rx.try_recv() {
                            self.on_branch_reply(reply);
                        }
                        kind = WakeKind::Waiting;
                    }
                    None => branch_open = false,
                },
                ev = self.pane_rx.recv(), if pane_open => match ev {
                    Some(first) => {
                        dirty |= self.drain_pane_events(
                            first,
                            wake,
                            events,
                            &pending_event,
                            !yield_input,
                            &mut pane_open,
                        );
                        kind = WakeKind::Pane;
                    }
                    None => pane_open = false,
                },
                done = self.image_read_done_rx.recv(), if image_read_done_open => match done {
                    Some(first) => {
                        self.on_image_read_done(first);
                        while let Ok(done) = self.image_read_done_rx.try_recv() {
                            self.on_image_read_done(done);
                        }
                        dirty = true;
                        kind = WakeKind::Input;
                    }
                    None => image_read_done_open = false,
                },
                _ = async {
                    match wake {
                        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
                        None => std::future::pending::<()>().await,
                    }
                }, if wake.is_some() => {
                    let now = Instant::now();
                    dirty |= self.pane_retry(now);
                    dirty |= self.expire_image_read(now);
                    dirty |= self.install_tick(now);
                    dirty |= self.tick_audio_preview(now);
                    kind = WakeKind::Deadline;
                }
            }
            self.probe.wake_kinds[kind as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            match kind {
                WakeKind::Input => {
                    pane_owed = true;
                    // The runtime is single-threaded and a queued event
                    // keeps this loop from ever parking: only this lets
                    // the writer and the wire's pump run before the
                    // next key piles up behind them.
                    if self.pane.writer_full() {
                        tokio::task::yield_now().await;
                    }
                }
                WakeKind::Pane => pane_owed = false,
                _ => {}
            }
            // A liveness-only wake maintains nothing; a deadline that
            // already passed is taken by the next select's arm.
            if matches!(kind, WakeKind::None) {
                continue;
            }
            if !matches!(kind, WakeKind::Input) {
                consecutive_mouse_turns = 0;
            }
            self.housekeeping(kind, wake, dirty, serviced_pane);
            self.maybe_draw(term, Instant::now())?;
            self.post_draw_sync(kind, &mut need_pane_sync);
            self.probe.dirty_marks[kind as usize].fetch_add(
                self.sched.marks() - marks,
                std::sync::atomic::Ordering::Relaxed,
            );
            if self.probe.publish_panes {
                self.publish_panes();
            }
            if self.pane.attaches > 0 {
                self.probe
                    .attaches
                    .store(self.pane.attaches, std::sync::atomic::Ordering::Relaxed);
            }
            if yield_after {
                tokio::task::yield_now().await;
            }
        }
        // The input source can end while a coalesced draw still waits
        // on the frame cap: paint it now so `run` returns only once
        // the last processed state is the drawn one. The host terminal may
        // already be gone (the window closed), so a failed paint must not
        // skip the releases and shutdown below or fail a clean exit.
        let now = Instant::now();
        self.sched.force_due(now);
        let _ = self.maybe_draw(term, now);
        // Detach/quitting while keys are held: the pane's program saw
        // presses and must see their releases before the attach dies.
        // The source server drains delivered presses on detach, independently
        // of client leases subsequently consumed by UI bindings.
        self.release_pane_mouse();
        // Stop any active audio preview and release its temporary PCM buffer.
        self.file_preview = None;
        // The host keeps uploaded images after this client leaves its
        // alternate screen: free them while the terminal is still ours.
        self.release_host_images();
        self.pane_rx.close();
        self.shutdown_panes().await;
        Ok(())
    }
}

impl App {
    /// An input drain failure is reported after terminal restoration on exit.
    pub fn failure(&self) -> Option<&str> {
        self.pane
            .close_failure()
            .or(self.background_failure.as_deref())
    }
}
