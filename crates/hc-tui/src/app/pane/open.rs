//! Initial attach state and verified program identity.
use super::*;

impl Pane {
    /// The attach landed: the writer spawns and buffered input stays
    /// parked — the retained screen still shows until the first DATA
    /// builds a fresh VT at the reply's authoritative grid (input
    /// encodes under that fresh VT, not the old modes). A
    /// A claiming attach (`SizeIntent::Claim`) claims the allocated size when
    /// the core grid disagrees; a passive attach (`SizeIntent::Passive`) never
    /// synthesizes ownership activity — a differing grid is surfaced instead.
    pub(super) fn on_opened(&mut self, attach: Arc<Attach>) {
        let State::Opening {
            generation,
            spec,
            task,
            out,
            out_rx,
            intent,
            requested_grid,
            requested_history,
            ..
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            return;
        };
        let passive = intent.size == SizeIntent::Passive;
        let term = attach.terminal();
        let incarnation = (term.created_ms, term.pid);
        // The cached screen must belong to the terminal this reply
        // describes. A restarted terminal has the same address and a new
        // incarnation: its predecessor's scrollback is not its own, so
        // the promised warmth is withdrawn and the attach reopens cold
        // with history while preserving the original sizing intent.
        let warm_mismatch = self
            .warm_expect
            .take()
            .is_some_and(|warm| warm.incarnation != incarnation);
        if warm_mismatch {
            self.wire_lost();
            self.vt = None;
            self.render_cache = None;
            self.initial = None;
            drop(attach);
            self.spawn(
                spec,
                OpenIntent {
                    wire: WireOpen::Recovery,
                    size: intent.size,
                },
                0,
            );
            return;
        }
        if self.incarnation.is_some_and(|old| old != incarnation) {
            self.discard_pending_incarnation();
        }
        self.incarnation = Some(incarnation);
        let core_grid = (term.cols.max(1), term.rows.max(1));
        self.vt_grid = core_grid;
        let negotiated = attach.resize_notifications();
        let size_control = attach.size_control();
        let desired_facts = if spec.role != Role::Observe {
            if size_control && passive && requested_grid != self.allocated {
                Some(self.display_facts_with_size())
            } else {
                self.display_facts(size_control)
            }
        } else {
            None
        };
        let writer_progress = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = tokio::spawn(writer_task(
            attach.clone(),
            out_rx,
            self.ev.clone(),
            generation,
            writer_progress.clone(),
        ));
        let silent = spec.role != Role::Active;
        let size_owned = !passive || self.allocation_changed_disconnected;
        self.state = State::Live(Box::new(Live {
            held: held::Held::default(),
            spec,
            attach,
            out,
            reader: task,
            writer,
            core_grid,
            negotiated,
            size_control,
            paint_gate: paint_gate::PaintGate::new(requested_history, self.scrollback_bytes),
            paint_fallback: None,
            paint_started: false,
            staging: None,
            repaint: None,
            registered_grid: requested_grid,
            open_size: intent.size,
            size_owned,
            force_size_claim: false,
            resize_echoes: Default::default(),
            desired_size: None,
            desired_focus: if silent || !size_owned {
                None
            } else {
                Some(self.outer_focus.unwrap_or(true))
            },
            positive_focus_sent: false,
            desired_facts,
            sent_facts: None,
            pending_reply: VecDeque::new(),
            writer_progress,
            vt_broken: None,
        }));
        // The inventory reports an attach's grid later than the reply does.
        // A claiming attach expects its requested grid, which a relayed reply
        // can predate. A passive attach claims nothing, so expect the reply's
        // grid. Until the report lands, the older inventory grid must not look
        // like another viewer.
        if let State::Live(live) = &mut self.state
            && live.spec.role == Role::Active
        {
            // A negotiated path reports through the stream, so the
            // inventory is no baseline there.
            let reported = if live.negotiated || live.size_control {
                live.core_grid
            } else {
                self.inventory_grid.unwrap_or(live.core_grid)
            };
            let expected = if passive {
                live.core_grid
            } else {
                requested_grid
            };
            live.resize_echoes.sent(expected, reported, Instant::now());
        }
        // Only a claiming attach — or an authorized local resize that arrived
        // while opening — claims our allocation when the grid differs.
        if size_owned
            && let State::Live(live) = &mut self.state
            && live.spec.role != Role::Observe
            && (live.core_grid != self.allocated || requested_grid != self.allocated)
        {
            live.desired_size = Some(self.allocated);
            if requested_grid == self.allocated {
                live.force_size_claim = true;
            }
        }
        self.stage_initial_controls();
        self.focus_changed_disconnected = false;
        self.allocation_changed_disconnected = false;
        self.flush_pending();
    }
}
