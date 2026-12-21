//! Pane state types: role/spec identity, open/sizing intent, attach
//! generations, and the Idle→Opening→Live→Down→Gone machine the runtime drives.
use super::*;

/// What the pane is allowed to do — fixed for the attach's life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The focused terminal: types, resizes, reports focus.
    Active,
    /// A visible pane size holder: never sends human input or focus.
    SizeLease,
    /// Persistent presentation or preview: never types or claims size.
    Observe,
}

/// Whether an attach continues an unbroken viewer transition or recovers from
/// wire/program loss (where a cached VT may have missed bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WireOpen {
    /// Normal transition: eligible for warm VT reuse (`history: 0`) when a
    /// live current VT is handed over or promised.
    Fresh,
    /// Wire retry, stream close/end, or incarnation recovery: must replay
    /// history and never continue a cached VT.
    Recovery,
}

/// Whether an attach or allocation may claim PTY size ownership from the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SizeIntent {
    /// Deliberate local interaction: `resumed: false`, may claim size and
    /// report positive focus on `Active` attach.
    Claim,
    /// Passive registration: `resumed: true`, skips synthetic `FOCUS(true)`
    /// and eager `RESIZE`; preserves warm VT reuse when `WireOpen::Fresh`.
    Passive,
}

/// Combined attach intent separating warm-VT eligibility from size ownership.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OpenIntent {
    pub wire: WireOpen,
    pub size: SizeIntent,
}

impl OpenIntent {
    /// Deliberate local switch or open: warm-eligible, claims size.
    pub const LOCAL: Self = Self {
        wire: WireOpen::Fresh,
        size: SizeIntent::Claim,
    };
    /// Passive fresh open (e.g. viewing an unowned terminal or remote layout
    /// update): warm-eligible, does not claim size.
    pub const PASSIVE: Self = Self {
        wire: WireOpen::Fresh,
        size: SizeIntent::Passive,
    };
    /// Wire recovery after drop/restart: cold history replay, does not claim size.
    pub const RECOVERY: Self = Self {
        wire: WireOpen::Recovery,
        size: SizeIntent::Passive,
    };
}

// VT scrollback budgets come from `[advanced] scrollback_limit_bytes` —
// Herdr's own key, default 10 MB. The focused viewer and every cached
// observer get the *same* budget so a tab switch back finds the history
// it left; libghostty prunes at page granularity with a ~2-standard-page
// floor, so a small configured cap still retains at least that floor.
// `Pane::set_scrollback_bytes` carries it; `Role::SizeLease` never builds
// a VT — its DATA is consumed inside the attach actor.

/// Which terminal, in which role. Size/resume are per-attach details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// The localized terminal address (`t7` or `host-b/t7`).
    pub terminal: String,
    /// Active viewer or observer.
    pub role: Role,
}

/// An attach-actor or writer report, tagged with its attach generation.
pub enum PaneEv {
    /// The attach negotiated; the `Attach` rides back for the owner.
    Opened {
        generation: u64,
        attach: Arc<Attach>,
    },
    /// A stream event, in wire order.
    Out { generation: u64, out: Output },
    /// The open itself failed (connect, hello, or a refused attach).
    /// `unsupported` marks a `CallError::Unsupported`: the core has no
    /// `terminal.attach` — the feature is disabled visibly, never
    /// retried into a hot loop.
    Failed {
        generation: u64,
        why: String,
        unsupported: bool,
    },
    /// The stream drained after Close/Failed — the wire is over.
    Ended { generation: u64 },
    /// The writer completed a send — pending work may now fit.
    WriterProgress { generation: u64 },
    /// A writer send failed; the stream is dead or refusing.
    WriterFailed { generation: u64, why: String },
    /// A parked route's ordered close finished — its `Closing` entry
    /// retires now, while idle, not on the next `unpark`.
    RouteClosed { route: u64, error: Option<String> },
}

impl PaneEv {
    pub(crate) fn route(&self) -> u64 {
        match self {
            Self::Opened { generation, .. }
            | Self::Out { generation, .. }
            | Self::Failed { generation, .. }
            | Self::Ended { generation }
            | Self::WriterProgress { generation }
            | Self::WriterFailed { generation, .. } => *generation,
            Self::RouteClosed { route, .. } => *route,
        }
    }
}

impl Pane {
    pub(crate) fn owns_route(&self, route: u64) -> bool {
        route == self.generation
            || self.parked_has(route)
            || self.closing.iter().any(|c| c.route == route)
    }
}

/// How an attach connection is opened — `Attach::connect` in production,
/// `Attach::open` over injected wires in tests.
pub type OpenAttach =
    Arc<dyn Fn(AttachParams) -> crate::app::BoxFut<Result<Attach, AttachError>> + Send + Sync>;

/// Human input queued while a pane attaches or its writer is full.
pub(super) enum Pending {
    /// Ordered viewer control, including state sync before initial input.
    Control(Out),
    /// A key needing the live VT for encoding — the TerminalKey's
    /// text/shifted metadata travels with it until the fresh post-paint
    /// VT does the encode (one route, never a key-plus-text double send).
    Key(crate::app::input::TerminalKey),
    /// Paste text needing the VT's bracketed-paste mode.
    Paste(Vec<u8>),
    /// Mouse event encoded only after the selected wire's fresh paint lands.
    Mouse(u64, hc_vt::MouseInput),
    /// Already-encoded input bytes (a writer queue retry) — bound to
    /// the attach generation that encoded them; never replayed.
    Encoded(Vec<u8>, Option<u64>, bool),
    /// Frozen key encoding retains semantic teardown tracking on writer retry.
    Prepared(Vec<u8>, crate::app::input::TerminalKey),
}

/// A negotiated attach being used.
pub(super) struct Live {
    pub(super) held: held::Held,
    pub(super) spec: Spec,
    pub(super) attach: Arc<Attach>,
    pub(super) out: mpsc::Sender<Out>,
    pub(super) reader: JoinHandle<()>,
    pub(super) writer: JoinHandle<Result<(), String>>,
    /// Core grid (attach reply → RESIZE events → inventory).
    pub(super) core_grid: (u16, u16),
    /// The reply's `resize_notifications` — the whole path sends
    /// ordered RESIZE-before-paint. Without it the core grid comes
    /// from inventory sizes (legacy: no cross-connection ordering).
    pub(super) negotiated: bool,
    /// The reply confirmed ordered `size_control` (kind 7 notices,
    /// `FACTS.size`, and core-owned mode 2048 geometry replies).
    pub(super) size_control: bool,
    /// First-paint gate: the retained screen still shows and input
    /// waits until `?9001` or the bounded fallback releases it —
    /// encoding under the old VT's modes would be wrong.
    pub(super) paint_gate: paint_gate::PaintGate,
    /// Why a paint wait released without `?9001`, when it did — a
    /// status-line diagnostic, never the red error card.
    pub(super) paint_fallback: Option<&'static str>,
    pub(super) paint_started: bool,
    /// Offscreen initial-paint buffer held until `paint_gate` releases.
    pub(super) staging: Option<staging::Staging>,
    pub(super) repaint: Option<repaint::Repaint>,
    /// The size currently registered with the core for this viewer wire
    /// (attach request → accepted `RESIZE` sends). Differs from `allocated`
    /// after passive local allocation changes.
    pub(super) registered_grid: (u16, u16),
    /// Original open sizing intent, preserved if a promised warm VT never
    /// arrives and the pane must reopen cold.
    pub(super) open_size: SizeIntent,
    /// Whether this client currently owns PTY size on this wire (true after a
    /// claiming open, authorized resize, explicit takeover, or human input;
    /// cleared when a foreign core size report arrives).
    pub(super) size_owned: bool,
    /// Bypasses same-size deduplication on an explicit takeover or initial
    /// claiming mismatch without erasing `registered_grid`.
    pub(super) force_size_claim: bool,
    /// Our resize requests the core grid has not reported back yet.
    pub(super) resize_echoes: resize_echo::ResizeEchoes,
    /// Latest authorized size awaiting a send (coalesced on Full).
    pub(super) desired_size: Option<(u16, u16)>,
    /// Focus awaiting a send (coalesced on Full).
    pub(super) desired_focus: Option<bool>,
    /// Whether positive host focus (`Out::Focus(true)`) was sent on this wire
    /// without a subsequent focus loss.
    pub(super) positive_focus_sent: bool,
    /// Measured display facts coalesce independently of size ownership.
    pub(super) desired_facts: Option<hc_proto::terminal::Display>,
    pub(super) sent_facts: Option<hc_proto::terminal::Display>,
    /// Automatic replies the writer queue couldn't take yet.
    pub(super) pending_reply: VecDeque<Vec<u8>>,
    /// Coalesces `WriterProgress` wakes so at most one is in flight on `ev`.
    pub(super) writer_progress: Arc<std::sync::atomic::AtomicBool>,
    /// A VT failure worth surfacing (never fatal).
    pub(super) vt_broken: Option<String>,
}

/// The pane's attach state.
pub(super) enum State {
    /// Nothing selected.
    Idle,
    /// Open in flight; input already buffers. The `out` channel waits
    /// here for the writer task that `Opened` spawns. `attempts` keeps
    /// the backoff count across the attempt itself; `intent` separates
    /// wire recovery from attach size-claiming intent.
    Opening {
        generation: u64,
        spec: Spec,
        task: JoinHandle<()>,
        out: mpsc::Sender<Out>,
        out_rx: mpsc::Receiver<Out>,
        attempts: u32,
        intent: OpenIntent,
        requested_grid: (u16, u16),
        requested_history: u64,
    },
    /// Attached.
    Live(Box<Live>),
    /// Attach/stream failed; a retry is armed at `retry_at`.
    Down {
        spec: Spec,
        reason: String,
        retry_at: Instant,
        attempts: u32,
    },
    /// The target is not attachable (lost, finished, removed): waiting
    /// on the inventory, no retry.
    Gone {
        spec: Spec,
        reason: String,
        /// `true` when nothing on the wire can fix this (the core has
        /// no `terminal.attach`): view publishes must not reattach.
        permanent: bool,
    },
}

/// A swapped-out attach parked to drain forwarded input leases: the
/// program saw presses on this wire, so physical key-up releases must
/// return to it. Its tasks keep running — output events stay routed to
/// this struct by generation so its VT tracks live modes (a post-switch
/// `CSI =0u` resets what a release encodes) and credit keeps flowing —
/// while paint, cursor, focus and replies stay isolated to this wire.
pub(super) struct Parked {
    pub(super) held: held::Held,
    /// The attach generation this route binds — a terminal reincarnation
    /// gets a new generation, so an old wire is never confused with a
    /// replacement for the same address.
    pub(super) route: u64,
    /// The terminal this wire served — its failures surface only while
    /// the pane still targets that terminal.
    pub(super) terminal: String,
    pub(super) attach: Arc<Attach>,
    pub(super) out: mpsc::Sender<Out>,
    /// The live VT for this wire — fed parked DATA so releases encode
    /// under the program's current modes.
    pub(super) vt: Vt,
    /// Input accepted but held behind a Full writer — close drains it
    /// in order before the wire drops; bounded like a live queue.
    pub(super) pending_input: VecDeque<Out>,
    pub(super) pending_reply: VecDeque<Vec<u8>>,
    pub(super) writer_progress: Arc<std::sync::atomic::AtomicBool>,
    pub(super) reader: JoinHandle<()>,
    pub(super) writer: JoinHandle<Result<(), String>>,
}

/// A parked route mid-close, owned whole: the `done` task performs the
/// ordered shutdown — pending input through the writer's channel in
/// order, `out` dropped, writer awaited, the transport-write fence
/// crossed, the wire detached, and a `RouteClosed` wake sent. The
/// writer's `AbortHandle` stays here — `done` owns the JoinHandle it
/// awaits, so aborting `done` mid-await would only detach a blocked
/// writer; `writer_abort` cancels it for real.
pub(super) struct Closing {
    /// The parked generation being closed — `RouteClosed` retires
    /// exactly this entry while idle.
    pub(super) route: u64,
    /// The terminal this drain served — its failure reports only while
    /// the pane still targets that terminal, never onto a retarget.
    pub(super) terminal: String,
    pub(super) done: JoinHandle<Result<(), String>>,
    pub(super) writer_abort: tokio::task::AbortHandle,
    pub(super) reader_abort: tokio::task::AbortHandle,
}

impl Drop for Closing {
    fn drop(&mut self) {
        self.writer_abort.abort();
        self.reader_abort.abort();
        self.done.abort();
    }
}
