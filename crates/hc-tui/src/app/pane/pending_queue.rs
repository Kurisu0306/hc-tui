//! Semantic input and viewer controls retain one event order under backpressure.
use super::*;

impl Pane {
    fn queue_control(&mut self, out: Out) -> Result<(), Out> {
        let same_kind = |a: &Out, b: &Out| {
            matches!(
                (a, b),
                (Out::Facts(_), Out::Facts(_)) | (Out::Resize(..), Out::Resize(..))
            )
        };
        if let Some(Pending::Control(last)) = self.pending.back_mut()
            && same_kind(last, &out)
        {
            *last = out;
            return Ok(());
        }
        if self.pending.len() >= PENDING_MAX_ITEMS + 8 {
            return Err(out);
        }
        self.pending.push_back(Pending::Control(out));
        Ok(())
    }

    /// A fresh connection synchronizes its current viewer state before input
    /// can use restored modes. Live event controls append after earlier input.
    pub(super) fn stage_initial_controls(&mut self) {
        let mut held = std::mem::take(&mut self.pending);
        // Recovery state supersedes controls from the old transport. Human
        // input accepted after loss stays behind this fresh state snapshot.
        held.retain(|item| !matches!(item, Pending::Control(_)));
        self.push_controls();
        self.pending.extend(held);
    }

    pub(super) fn push_controls(&mut self) {
        let State::Live(live) = &mut self.state else {
            return;
        };
        if live.spec.role == Role::Observe {
            return;
        }
        let facts = live.desired_facts.take();
        let size = live.desired_size.take();
        let force_size = std::mem::take(&mut live.force_size_claim);
        let focus = live.desired_focus.take();
        let sent_facts = live.sent_facts.clone();
        let registered_grid = live.registered_grid;
        if let Some(facts) = facts {
            let previous = self
                .pending
                .iter()
                .rev()
                .find_map(|item| match item {
                    Pending::Control(Out::Facts(facts)) => Some(facts),
                    _ => None,
                })
                .or(sent_facts.as_ref());
            if previous != Some(&facts)
                && let Err(Out::Facts(facts)) = self.queue_control(Out::Facts(facts))
                && let State::Live(live) = &mut self.state
            {
                live.desired_facts = Some(facts);
            }
        }
        if let Some(size) = size {
            let previous = self
                .pending
                .iter()
                .rev()
                .find_map(|item| match item {
                    Pending::Control(Out::Resize(cols, rows)) => Some((*cols, *rows)),
                    _ => None,
                })
                .or(Some(registered_grid));
            if (force_size || previous != Some(size))
                && let Err(Out::Resize(cols, rows)) =
                    self.queue_control(Out::Resize(size.0, size.1))
                && let State::Live(live) = &mut self.state
            {
                live.desired_size = Some((cols, rows));
                live.force_size_claim = force_size;
            }
        }
        if let Some(focus) = focus
            && self.queue_control(Out::Focus(focus)).is_err()
            && let State::Live(live) = &mut self.state
        {
            live.desired_focus = Some(focus);
        }
        self.flush_pending();
    }

    pub(super) fn flush_pending(&mut self) {
        let State::Live(live) = &mut self.state else {
            return;
        };
        if live.spec.role == Role::Observe {
            return;
        }
        while let Some(front) = self.pending.front() {
            if !matches!(front, Pending::Control(_))
                && (live.paint_gate.await_paint() || self.vt.is_none())
            {
                break;
            }
            let item = self.pending.pop_front().expect("front exists");
            let cost = charge(&item);
            match item {
                Pending::Control(out) => match live.out.try_send(out.clone()) {
                    Ok(()) => match out {
                        Out::Facts(facts) => live.sent_facts = Some(facts),
                        Out::Focus(focused) => live.positive_focus_sent = focused,
                        Out::Resize(cols, rows) => {
                            live.registered_grid = (cols, rows);
                            live.size_owned = true;
                            if live.spec.role == Role::Active {
                                live.resize_echoes.sent(
                                    (cols, rows),
                                    live.core_grid,
                                    Instant::now(),
                                );
                            }
                            if !live.size_control
                                && !live.paint_gate.await_paint()
                                && let Some(vt) = &mut self.vt
                                && let Err(error) = vt.resize(cols, rows)
                            {
                                live.vt_broken = Some(error.to_string());
                            }
                        }
                        _ => {}
                    },
                    Err(error) => {
                        self.pending
                            .push_front(Pending::Control(error.into_inner()));
                        break;
                    }
                },
                item => {
                    if matches!(&item,Pending::Mouse(route,_) if *route != self.generation) {
                        self.pending_bytes = self.pending_bytes.saturating_sub(cost);
                        continue;
                    }
                    let vt = self.vt.as_ref().expect("fresh VT required above");
                    let encoded = input::encode_pending(vt, &item);
                    self.pending_bytes = self.pending_bytes.saturating_sub(cost);
                    match encoded {
                        Ok(bytes) if bytes.is_empty() => {
                            held::Held::forget_parked(&mut self.parked, &item, self.generation);
                            live.held.track(&item);
                        }
                        Ok(bytes) => {
                            let claiming = !Out::is_release(&item);
                            let needs_resize = live.registered_grid != self.allocated
                                || (!live.size_owned && live.core_grid != self.allocated);
                            if claiming && needs_resize {
                                let (cols, rows) = self.allocated;
                                match live.out.try_send(Out::Resize(cols, rows)) {
                                    Ok(()) => {
                                        live.registered_grid = (cols, rows);
                                        live.size_owned = true;
                                        if live.spec.role == Role::Active {
                                            live.resize_echoes.sent(
                                                (cols, rows),
                                                live.core_grid,
                                                Instant::now(),
                                            );
                                        }
                                        if !live.size_control
                                            && !live.paint_gate.await_paint()
                                            && let Some(vt) = &mut self.vt
                                            && let Err(error) = vt.resize(cols, rows)
                                        {
                                            live.vt_broken = Some(error.to_string());
                                        }
                                    }
                                    Err(_) => {
                                        let frozen = freeze_pending(item, bytes);
                                        self.pending_bytes += charge(&frozen);
                                        self.pending.push_front(frozen);
                                        break;
                                    }
                                }
                            }
                            if claiming
                                && !live.positive_focus_sent
                                && self.outer_focus == Some(true)
                            {
                                match live.out.try_send(Out::Focus(true)) {
                                    Ok(()) => live.positive_focus_sent = true,
                                    Err(_) => {
                                        let frozen = freeze_pending(item, bytes);
                                        self.pending_bytes += charge(&frozen);
                                        self.pending.push_front(frozen);
                                        break;
                                    }
                                }
                            }
                            match live.out.try_send(Out::human(&item, bytes)) {
                                Ok(()) => {
                                    if claiming {
                                        live.size_owned = true;
                                    }
                                    held::Held::forget_parked(
                                        &mut self.parked,
                                        &item,
                                        self.generation,
                                    );
                                    live.held.track(&item);
                                    if let Some(id) = dispatch_id(&item) {
                                        record_dispatch(&mut self.dispatched, id, self.generation);
                                    }
                                }
                                Err(error) => {
                                    if let Out::Input(bytes) | Out::Release(bytes) =
                                        error.into_inner()
                                    {
                                        let frozen = freeze_pending(item, bytes);
                                        self.pending_bytes += charge(&frozen);
                                        self.pending.push_front(frozen);
                                    }
                                    break;
                                }
                            }
                        }
                        Err(error) => live.vt_broken = Some(error),
                    }
                }
            }
        }
    }
}

fn freeze_pending(item: Pending, bytes: Vec<u8>) -> Pending {
    match item {
        Pending::Key(key) | Pending::Prepared(_, key) => Pending::Prepared(bytes, key),
        other => {
            let quiet = Out::is_release(&other);
            Pending::Encoded(bytes, dispatch_id(&other), quiet)
        }
    }
}

/// The byte charge of a pending item — keys count their real payload
/// (generated text + raw sequence + base), so the 256KiB bound still
/// limits the bytes actually retained.
pub(super) fn charge(item: &Pending) -> usize {
    match item {
        Pending::Control(_) => 0,
        Pending::Mouse(_, _) => 32,
        Pending::Key(k) => 32 + k.text_commit.as_deref().map_or(0, str::len) + k.vt_bytes.len(),
        Pending::Paste(t) | Pending::Encoded(t, ..) => t.len(),
        Pending::Prepared(bytes, key) => bytes.len() + charge(&Pending::Key(key.clone())),
    }
}

pub(super) fn dispatch_id(item: &Pending) -> Option<u64> {
    match item {
        Pending::Key(key) if key.input.action == hc_vt::Action::Press && key.dispatch_id != 0 => {
            Some(key.dispatch_id)
        }
        Pending::Encoded(_, id, _) => *id,
        Pending::Prepared(_, key) => dispatch_id(&Pending::Key(key.clone())),
        _ => None,
    }
}
pub(super) fn record_dispatch(records: &mut VecDeque<(u64, u64)>, id: u64, generation: u64) {
    if records.len() >= PENDING_MAX_ITEMS {
        records.pop_front();
    }
    records.push_back((id, generation));
}
