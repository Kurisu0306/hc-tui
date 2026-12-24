//! Pane event handling: attach-actor reports, stream output in wire
//! order, failure/retry parking, and the writer wake paths.
use super::*;
impl Pane {
    /// An attach actor or writer reported something; stale generations
    /// are dropped so a slow open can never paint the wrong terminal.
    /// Parked-lease-drain generations route to their own wire — first,
    /// so a parked attach whose generation still equals the current
    /// one (no respawn yet) is never mistaken for live output.
    pub fn on_event(&mut self, ev: PaneEv, now: Instant) {
        let _ = self.on_event_applied(ev, now);
    }

    /// Processes a pane event and reports whether an `Output::Data` chunk
    /// applied bytes to the visible VT (as opposed to remaining held in
    /// staging or synchronized output, or belonging to a parked route).
    pub(crate) fn on_event_applied(&mut self, ev: PaneEv, now: Instant) -> bool {
        let mut applied = false;
        match ev {
            PaneEv::Out { generation, out } if self.parked_has(generation) => {
                self.on_parked_out(generation, out)
            }
            PaneEv::Ended { generation } if self.parked_has(generation) => {
                self.remove_parked(generation)
            }
            PaneEv::WriterProgress { generation } if self.parked_has(generation) => {
                // Queued parked releases retry in order.
                if let Some(parked) = self.parked.iter_mut().find(|p| p.route == generation) {
                    parked
                        .writer_progress
                        .store(false, std::sync::atomic::Ordering::Release);
                    while let Some(bytes) = parked.pending_reply.pop_front() {
                        if let Err(error) = parked.out.try_send(Out::Reply(bytes)) {
                            if let Out::Reply(bytes) = error.into_inner() {
                                parked.pending_reply.push_front(bytes);
                            }
                            break;
                        }
                    }
                    flush_parked_out(parked);
                }
            }
            PaneEv::WriterFailed { generation, why } if self.parked_has(generation) => {
                // A dead wire's failure belongs to its terminal — never
                // to the pane's current target.
                let served = self
                    .parked
                    .iter()
                    .find(|p| p.route == generation)
                    .map(|p| p.terminal.as_str());
                if served == self.target() {
                    self.close_error = Some(format!(
                        "Input route failed: {}",
                        crate::sidebar::clean(&why)
                    ));
                }
                self.remove_parked(generation)
            }
            PaneEv::Opened { generation, attach } if generation == self.generation => {
                self.on_opened(attach)
            }
            PaneEv::Out { generation, out } if generation == self.generation => {
                applied = self.on_output(out, now)
            }
            PaneEv::Failed {
                generation,
                why,
                unsupported,
            } if generation == self.generation => self.on_failed(why, unsupported, now),
            PaneEv::Ended { generation } if generation == self.generation => self.on_ended(now),
            PaneEv::WriterProgress { generation } if generation == self.generation => {
                // Parked replies retry first — automatic answers the
                // program waits on take precedence over human input.
                if let State::Live(live) = &mut self.state {
                    live.writer_progress
                        .store(false, std::sync::atomic::Ordering::Release);
                    while let Some(reply) = live.pending_reply.pop_front() {
                        match live.out.try_send(Out::Reply(reply)) {
                            Ok(()) => {}
                            Err(mpsc::error::TrySendError::Full(out))
                            | Err(mpsc::error::TrySendError::Closed(out)) => {
                                if let Out::Reply(reply) = out {
                                    live.pending_reply.push_front(reply);
                                }
                                break;
                            }
                        }
                    }
                }
                self.flush_pending();
                self.push_controls();
            }
            PaneEv::RouteClosed { route, error } => {
                // The drain may finish after a retarget: its failure
                // only surfaces while the pane still serves the terminal
                // the drained wire belonged to.
                let served = self
                    .closing
                    .iter()
                    .find(|c| c.route == route)
                    .map(|c| c.terminal.as_str());
                if error.is_some() && served == self.target() {
                    self.close_error = error;
                }
                self.closing.retain(|c| c.route != route);
            }
            PaneEv::WriterFailed { generation, why } if generation == self.generation => {
                if let State::Live(live) = &self.state {
                    let spec = live.spec.clone();
                    leave_live(live);
                    self.arm_down(
                        spec,
                        format!("input: {}", crate::sidebar::clean(&why)),
                        0,
                        now,
                    );
                }
            }
            _ => {} // stale generation: a newer switch owns the pane
        }
        // Paint/state transitions move the paced flag: a completed
        // `?9001` release arms pacing, a Down/Gone disarms it.
        self.sync_pacing();
        applied
    }

    /// One parked-lease-drain stream event: DATA feeds that wire's VT
    /// (a post-switch `CSI =0u` really does change what a later release
    /// encodes) and credit flows; automatic replies still answer — all
    /// isolated from the active paint, cursor, focus and geometry.
    /// A closed/failed wire ends the route.
    fn on_parked_out(&mut self, route: u64, out: Output) {
        match out {
            Output::Data(bytes) => {
                let Some(parked) = self.parked.iter_mut().find(|p| p.route == route) else {
                    return;
                };
                parked.vt.feed(&bytes);
                if parked.attach.consume(bytes.len()).is_err() {
                    self.remove_parked(route);
                    return;
                }
                match parked.vt.take_replies() {
                    Ok(replies) if !replies.is_empty() => {
                        if let Err(error) = parked.out.try_send(Out::Reply(replies)) {
                            let pending_bytes: usize =
                                parked.pending_reply.iter().map(Vec::len).sum();
                            if let Out::Reply(bytes) = error.into_inner() {
                                if parked.pending_reply.len() < 32
                                    && pending_bytes + bytes.len() <= PENDING_MAX_BYTES
                                {
                                    parked.pending_reply.push_back(bytes);
                                } else {
                                    self.close_error = Some(
                                        "Automatic replies exceeded a parked input route's bound"
                                            .into(),
                                    );
                                }
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        self.close_error = Some(format!("Parked terminal reply failed: {error}"))
                    }
                }
                self.pending_bells = self
                    .pending_bells
                    .saturating_add(parked.vt.take_bell_count());
                // Only a live wire's copies are forwarded.
                parked.vt.take_clipboard_writes();
            }
            Output::Closed(_) | Output::Failed(_) => self.remove_parked(route),
            Output::Resize { .. } | Output::SizeControl { .. } | Output::Control { .. } => {}
        }
    }

    /// Decode in wire order; only the complete mode barrier releases queued input.
    /// Returns `true` when visible output or state changed.
    pub(super) fn on_output(&mut self, out: Output, now: Instant) -> bool {
        // A warm attach whose promised screen never arrived (the observer
        // failed, was evicted, or belongs to another incarnation) would
        // apply a screen-only paint to nothing and lose the scrollback it
        // was meant to keep. The cached VT is in doubt: reopen cold.
        if matches!(out, Output::Data(_))
            && self.await_warm
            && self.vt.is_none()
            && let State::Live(live) = &self.state
            && !live.paint_started
        {
            let spec = live.spec.clone();
            let open_size = live.open_size;
            self.wire_lost();
            self.teardown(false);
            self.spawn(
                spec,
                OpenIntent {
                    wire: WireOpen::Recovery,
                    size: open_size,
                },
                0,
            );
            return true;
        }
        if let Output::Data(bytes) = out {
            return self.on_data(&bytes, now) == sync_output::FeedOutcome::Applied;
        }
        let State::Live(live) = &mut self.state else {
            return false;
        };
        match out {
            Output::Data(_) => unreachable!("handled above"),
            Output::Resize { cols, rows } => {
                // Core grid news ahead of replacement paint — apply it
                // before the bytes arrive.
                let grid = (cols.max(1), rows.max(1));
                if live.spec.role == Role::Observe
                    && !live.paint_gate.await_paint()
                    && let Some(vt) = &mut self.vt
                {
                    if let Some(repaint) = &mut live.repaint {
                        repaint.interrupt(vt, now);
                    } else {
                        match repaint::Repaint::new(vt, now) {
                            Ok(repaint) => live.repaint = Some(repaint),
                            Err(error) => {
                                live.vt_broken = Some(format!("appearance snapshot: {error}"))
                            }
                        }
                    }
                }
                live.core_grid = grid;
                let expected = live.resize_echoes.reported(grid);
                if live.spec.role != Role::Observe
                    && !expected
                    && !live.resize_echoes.waiting()
                    && grid != live.registered_grid
                {
                    live.size_owned = false;
                    if live.desired_focus == Some(true) {
                        live.desired_focus = None;
                    }
                }
                self.vt_grid = grid;
                if let Some(vt) = &mut self.vt
                    && !live.paint_gate.await_paint()
                    && let Err(e) = vt.resize(grid.0, grid.1)
                {
                    live.vt_broken = Some(format!("resize: {e}"));
                }
            }
            Output::Closed(reason) => {
                // The core ended this stream (detach, exit, holder
                // loss): park until the next attempt — the inventory
                // view reconciles lost/finished from its side.
                use hc_proto::client::CloseReason;
                let spec = live.spec.clone();
                let why = match reason {
                    CloseReason::Empty => "the core closed the attach".to_string(),
                    CloseReason::Json(v) => {
                        let reason = v.get("reason").and_then(|r| r.as_str()).unwrap_or("closed");
                        format!("closed: {}", crate::sidebar::clean(reason))
                    }
                    CloseReason::Raw(bytes) => {
                        let text = String::from_utf8_lossy(&bytes);
                        format!("closed: {}", crate::sidebar::clean(&text))
                    }
                };
                leave_live(live);
                self.arm_down(spec, why, 0, now);
            }
            Output::Failed(reason) => {
                let spec = live.spec.clone();
                let why = format!("failed: {}", crate::sidebar::clean(&reason));
                leave_live(live);
                self.arm_down(spec, why, 0, now);
            }
            Output::SizeControl { cols, rows, leads } => {
                // Ordered grid and leadership notice before subsequent DATA.
                // Ordinary resizes do not trigger replacement paints; apply
                // the grid in place to preserve soft wraps.
                let grid = (cols.max(1), rows.max(1));
                live.core_grid = grid;
                live.resize_echoes.reported(grid);
                if live.spec.role != Role::Observe {
                    live.size_owned = leads;
                    if leads {
                        live.registered_grid = grid;
                    } else if live.desired_focus == Some(true) {
                        live.desired_focus = None;
                    }
                }
                self.vt_grid = grid;
                if live.paint_gate.await_paint() {
                    if let Some(staging::Staging::Cold(cold)) = &mut live.staging
                        && cold.vt.size() != Ok(grid)
                        && let Err(e) = cold.vt.resize(grid.0, grid.1)
                    {
                        live.vt_broken = Some(format!("resize: {e}"));
                    }
                } else if let Some(vt) = &mut self.vt
                    && vt.size() != Ok(grid)
                    && let Err(e) = vt.resize(grid.0, grid.1)
                {
                    live.vt_broken = Some(format!("resize: {e}"));
                }
            }
            Output::Control { .. } => {}
        }
        true
    }

    /// Queues an automatic reply; a Full writer parks it (bounded) and
    /// WriterProgress retries — replies are never silently dropped.
    pub(super) fn push_reply(&mut self, bytes: Vec<u8>) {
        const REPLY_MAX: usize = 32;
        let State::Live(live) = &mut self.state else {
            return;
        };
        match live.out.try_send(Out::Reply(bytes)) {
            Ok(()) => {}
            Err(e) => {
                if live.pending_reply.len() >= REPLY_MAX {
                    live.vt_broken = Some("automatic replies overflowed".into());
                    return;
                }
                if let Out::Reply(bytes) = e.into_inner() {
                    live.pending_reply.push_back(bytes);
                }
            }
        }
    }
}

/// Applies late probed host facts to an existing VT and its host baseline.
/// libghostty preserves program OSC overrides until the program resets them.
pub(super) fn apply_host_facts(
    vt: &mut Vt,
    initial: &mut Option<hc_vt::Colors>,
    host: &HostFacts,
) -> Result<(), hc_vt::Error> {
    let Some(initial) = initial.as_mut() else {
        return Ok(());
    };
    if let Some((width, height)) = host.cell_px {
        vt.set_cell_px(width, height);
    }
    let mut baseline = initial.clone();
    if let Some(fg) = host.theme.foreground {
        baseline.foreground = fg;
    }
    if let Some(bg) = host.theme.background {
        baseline.background = bg;
    }
    for (index, color) in host.theme.palette.iter().enumerate() {
        if let Some(color) = color {
            baseline.palette[index] = *color;
        }
    }
    vt.set_default_colors(
        host.theme.foreground,
        host.theme.background,
        Some(&baseline.palette),
    )?;
    *initial = baseline;
    Ok(())
}

/// Seeds a fresh VT with the probed host facts — the cell pixel pitch
/// for XTWINOPS answers and the host's default colors so a program's
/// `CellColor::Default` resolves against the host palette.
pub(super) fn seed_host(vt: &mut Vt, host: &crate::host::HostFacts) -> Option<hc_vt::Colors> {
    let (w, h) = host.cell_px.unwrap_or((8, 16));
    vt.set_cell_px(w, h);
    let palette = vt
        .colors()
        .ok()
        .filter(|_| host.theme.palette.iter().any(Option::is_some))
        .map(|colors| {
            let mut p = colors.palette;
            for (index, color) in host.theme.palette.iter().enumerate() {
                if let Some(color) = color {
                    p[index] = *color;
                }
            }
            p
        });
    if vt
        .set_default_colors(
            host.theme.foreground,
            host.theme.background,
            palette.as_ref(),
        )
        .is_err()
    {
        return None;
    }
    vt.colors().ok()
}

/// Keep switch-time focus behind accepted input and before later releases.
pub(super) fn flush_parked_out(parked: &mut Parked) {
    while let Some(out) = parked.pending_input.pop_front() {
        if let Err(error) = parked.out.try_send(out) {
            parked.pending_input.push_front(error.into_inner());
            break;
        }
    }
}
