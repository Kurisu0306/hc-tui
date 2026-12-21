// Derived from herdr-core crates/herdr-core/src/server.rs and viewers.rs (Apache-2.0).

//! A terminal attach: `terminal.attach` on a negotiated connection, then
//! framed stream I/O on the channel it returns.
//!
//! The attach rides the same ownership rules as the RPC client — one
//! shutdown for every end reason, a backend child killed and reaped when
//! the connection ends or a close is cancelled. [`Attach::connect`] gives
//! each attach its own connection; [`AttachConn`] carries many attaches
//! on one shared connection — one transport, one `hello` and a channel
//! table the reader routes through, ending only what ended. The reader
//! demultiplexes: channel 0 keeps RPC replies (the attach calls), stream
//! channels feed ordered bounded backlogs the consumer drains with
//! `recv` — a stalled consumer on one channel can never hide a CLOSE or
//! delay another channel or a channel-0 reply because the reader never
//! waits on it. `consume` is the only credit operation and it is
//! synchronous, so a cancelled caller can never lose or duplicate credit
//! bookkeeping while the stream lives.

mod calls;
mod conn;
mod diag;
mod error;
mod mux;
mod open;
mod output;
mod pump;
mod registry;
mod stream;
mod table;

pub use error::{AttachError, Ended};
pub use output::{CloseReason, Output};
#[doc(hidden)]
pub use registry::ConnectParts;
pub use registry::{AttachConn, AttachGauges};

use super::error::CallError;
use super::{call, lock};
use crate::frame::{Frame, Kind};
use crate::hello::HelloResult;
use crate::terminal::{Display, Terminal};
use crate::transport;
use conn::{Conn, Ticket};
use pump::DataQueue;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use stream::Stream;

/// How long `detach` waits for the core's CLOSE ack before closing anyway.
const DETACH_TIMEOUT: Duration = Duration::from_secs(10);
/// One input frame's payload: comfortably below the core's chunking.
const INPUT_CHUNK: usize = 16 * 1024;

/// One attached terminal: events via `recv`, bytes out via `send_input`,
/// credit via `consume`, an orderly end via `detach`. Dropping it ends the
/// stream: the channel still gets its CLOSE — on a shared connection a
/// silent drop would leak the viewer — and the connection ends only when
/// its last attach does.
pub struct Attach {
    shared: Arc<Shared>,
}

pub(super) struct Shared {
    /// The shared connection's validated `hello` result.
    hello: Arc<HelloResult>,
    /// The attached terminal's record — the authoritative initial grid.
    terminal: Terminal,
    /// The negotiated stream channel (never 0).
    channel: u32,
    observe: bool,
    /// `true` only when the whole path confirms RESIZE-before-paint.
    resize_notifications: bool,
    /// `true` only when request, hello, and attach reply all confirm `size_control`.
    size_control: bool,
    /// `true` only when both `hello` and the reply accept AUTOMATIC_INPUT.
    automatic_input: bool,
    /// Request, hello and attach reply all confirmed quiet human releases.
    quiet_human_release: bool,
    /// The connection's channel-0 control queue + dead latch.
    wire: Arc<call::Wire>,
    /// Inbound routing, backlog and credit for this channel.
    stream: Arc<Stream>,
    /// Queued stream input.
    data: Arc<DataQueue>,
    /// The connection this attach rides — its transport, tasks and table.
    conn: Arc<Conn>,
    /// The counted claim that shuts the connection down when the last
    /// attach leaves; `None` once `detach`/`Drop` released it.
    ticket: Mutex<Option<Ticket>>,
}

impl Attach {
    /// The attached terminal's record — the authoritative initial grid.
    pub fn terminal(&self) -> &Terminal {
        &self.shared.terminal
    }

    /// The negotiated stream channel.
    pub fn channel(&self) -> u32 {
        self.shared.channel
    }

    /// The validated handshake, for the core's identity and features.
    pub fn hello(&self) -> &HelloResult {
        &self.shared.hello
    }

    /// `true` when this attach is an observer — no input, resize, focus
    /// or facts can be sent.
    pub fn observe(&self) -> bool {
        self.shared.observe
    }

    /// `true` only when the entire path sends RESIZE before replacement
    /// paints — a confirmed `resize_notifications` result.
    pub fn resize_notifications(&self) -> bool {
        self.shared.resize_notifications
    }

    /// `true` only when request, `hello.features`, and the attach reply all
    /// confirmed ordered `SIZE_CONTROL` (kind 7) end to end.
    pub fn size_control(&self) -> bool {
        self.shared.size_control
    }

    /// `true` when both `hello.features` and the attach reply confirmed
    /// AUTOMATIC_INPUT — only then does `reply` use kind 6.
    pub fn automatic_input(&self) -> bool {
        self.shared.automatic_input
    }

    /// Whether this path confirmed quiet human releases end to end.
    pub fn quiet_human_release(&self) -> bool {
        self.shared.quiet_human_release
    }

    /// DATA bytes received but not yet consumed.
    pub fn unconsumed(&self) -> usize {
        self.shared.stream.unconsumed()
    }

    /// Whether the wire is known dead or the stream ended.
    pub fn is_closed(&self) -> bool {
        self.shared.stream.ended() || self.shared.wire.pending.is_dead()
    }

    /// Write-completion fence: resolves once every DATA frame queued so
    /// far has actually been written to the transport — the ordered
    /// local boundary a graceful close must cross, since `send_input`
    /// only enqueues and a CLOSE on the control queue would overtake
    /// unwritten input. `Err` when the writer is gone; the close still
    /// proceeds — the input was undeliverable either way.
    pub async fn drain_data(&self) -> Result<(), AttachError> {
        self.shared
            .data
            .wait_drained()
            .await
            .map_err(|()| AttachError::Closed)
    }

    /// Human input — DATA chunks of at most [`INPUT_CHUNK`] bytes. Empty
    /// input sends nothing. An observer is refused with
    /// [`AttachError::Observe`], an ended stream with [`AttachError::Closed`].
    pub async fn send_input(&self, bytes: &[u8]) -> Result<(), AttachError> {
        self.live()?;
        self.send_stream(Kind::Data, bytes).await
    }

    /// A human release tagged by the input source, never inferred from bytes.
    /// Unconfirmed paths use DATA, never AUTOMATIC_INPUT. This shares human
    /// input gating, chunking, ordering and drain fences with ordinary input.
    pub async fn send_release(&self, bytes: &[u8]) -> Result<(), AttachError> {
        self.live()?;
        let kind = if self.shared.quiet_human_release {
            Kind::QuietHumanRelease
        } else {
            Kind::Data
        };
        self.send_stream(kind, bytes).await
    }

    /// An automatic reply to the program's query — AUTOMATIC_INPUT only
    /// when both `hello` and the attach reply confirmed it, otherwise the
    /// legacy DATA fallback. Facts never masquerade as human input.
    pub async fn reply(&self, bytes: &[u8]) -> Result<(), AttachError> {
        self.live()?;
        let kind = if self.shared.automatic_input {
            Kind::AutomaticInput
        } else {
            Kind::Data
        };
        self.send_stream(kind, bytes).await
    }

    /// Chunks `bytes` into frames and queues them, waiting on bounded
    /// capacity. A cancelled send leaves queued whole frames to the writer.
    async fn send_stream(&self, kind: Kind, bytes: &[u8]) -> Result<(), AttachError> {
        if bytes.is_empty() {
            return Ok(());
        }
        for chunk in bytes.chunks(INPUT_CHUNK) {
            let frame = Frame::new(self.shared.channel, kind, chunk.to_vec());
            self.shared
                .data
                .push(frame)
                .await
                .map_err(|()| AttachError::Closed)?;
        }
        Ok(())
    }

    /// Active-viewer grid change. Never sent by an observer or on a
    /// closed stream.
    pub async fn resize(&self, cols: u16, rows: u16) -> Result<(), AttachError> {
        self.live()?;
        self.control(Frame::resize(self.shared.channel, cols, rows))
            .await
    }

    /// Reports focus to the core. Never sent by an observer or on a
    /// closed stream.
    pub async fn focus(&self, focused: bool) -> Result<(), AttachError> {
        self.live()?;
        self.control(Frame::focus(self.shared.channel, focused))
            .await
    }

    /// Reports the viewer's own display facts — never as human input.
    /// Rejects a serialization over [`crate::frame::MAX_PAYLOAD`] before
    /// encoding, so `Frame::encode` can never panic here.
    pub async fn facts(&self, display: &Display) -> Result<(), AttachError> {
        self.live()?;
        let payload = serde_json::to_vec(display).map_err(CallError::Shape)?;
        self.control(Frame::facts(self.shared.channel, payload))
            .await
    }

    /// A control frame onto the priority queue; the wire writes it whole.
    /// Payloads over `MAX_PAYLOAD` are refused before they ever encode.
    /// A send parked on a full queue still observes a latched stream end
    /// — an inbound CLOSE releases it instead of leaving it parked.
    async fn control(&self, frame: Frame) -> Result<(), AttachError> {
        if frame.payload.len() > crate::frame::MAX_PAYLOAD {
            return Err(CallError::TooLarge {
                size: frame.payload.len(),
            }
            .into());
        }
        tokio::select! {
            sent = self.shared.wire.tx.send(frame) => {
                sent.map_err(|_| AttachError::Closed)
            }
            _ = self.shared.stream.wait_ended() => Err(AttachError::Closed),
        }
    }

    /// Refuses observer writes and any write on an ended stream.
    fn live(&self) -> Result<(), AttachError> {
        if self.shared.observe {
            return Err(AttachError::Observe);
        }
        if self.shared.stream.ended() {
            return Err(AttachError::Closed);
        }
        Ok(())
    }

    /// Acknowledges `n` consumed DATA bytes as credit to the core. Only
    /// real DATA bytes count — never frame headers or control payloads.
    /// Synchronous, so nothing can cancel it mid-bookkeeping.
    pub fn consume(&self, n: usize) -> Result<(), AttachError> {
        self.shared
            .stream
            .consume(n)
            .map_err(|(asked, outstanding)| AttachError::OverCredit { asked, outstanding })
    }

    /// The next stream event, or `None` once the stream ended and its
    /// backlog drained.
    pub async fn recv(&self) -> Option<Output> {
        self.shared.stream.recv().await
    }

    /// Graceful end: sends CLOSE and waits for the core's CLOSE ack with a
    /// deadline, then shuts the connection down. A stream that already
    /// ended reports its stored reason without resending. The terminal is
    /// never killed.
    pub async fn detach(self) -> Result<Ended, AttachError> {
        let shared = Arc::clone(&self.shared);
        let reason = if shared.stream.ended() {
            shared.stream.close_reason()
        } else {
            // One deadline covers the CLOSE enqueue *and* the ack wait —
            // a full control queue behind a non-reading peer can never
            // park detach past its budget.
            let send = shared
                .wire
                .tx
                .send(Frame::close(shared.channel, Vec::new()));
            match tokio::time::timeout(DETACH_TIMEOUT, async {
                let _ = send.await;
                shared.stream.wait_ended().await;
            })
            .await
            {
                Ok(()) => shared.stream.close_reason(),
                Err(_) => None,
            }
        };
        // Channel-scoped cleanup before the first await after this: the
        // stream ends, its input queue closes and the channel's table
        // slot dies — the connection outlives this attach unless this
        // claim was the last, in which case `release` already ran the
        // shared shutdown and the backend close is awaitable.
        shared.stream.fail(None);
        shared.data.close();
        shared.conn.end_channel(shared.channel);
        let transport = if shared.release() {
            match shared.conn.close_report().await {
                Some(report) => report.map_err(with_transport_diag_detach)?,
                None => transport::Closed::default(),
            }
        } else {
            transport::Closed::default()
        };
        Ok(Ended { reason, transport })
    }
}

/// `detach`'s backend-close failure surfaces as an open-class error; the
/// wire is already down either way.
fn with_transport_diag_detach(e: transport::Error) -> AttachError {
    AttachError::Open(super::error::Error::Transport(e))
}

impl Shared {
    /// Ends this attach's claim on the connection: `true` when it was
    /// the last and the shared shutdown just ran.
    fn release(&self) -> bool {
        match lock(&self.ticket).take() {
            Some(ticket) => ticket.leave(),
            None => false,
        }
    }
}

impl Drop for Attach {
    /// Ends just this channel: queue the CLOSE synchronously — a silent
    /// drop on a shared connection would leak the viewer — fail the
    /// stream, close its input queue and mark the channel dead. The
    /// connection shuts down only when the released claim was the last.
    /// Synchronous, so waiters wake immediately.
    fn drop(&mut self) {
        if !self.shared.stream.ended() {
            mux::queue_close(&self.shared.wire, self.shared.channel);
        }
        self.shared.stream.fail(None);
        self.shared.data.close();
        self.shared.conn.end_channel(self.shared.channel);
        self.shared.release();
    }
}

impl std::fmt::Debug for Attach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attach")
            .field("terminal", &self.shared.terminal.address)
            .field("channel", &self.shared.channel)
            .field("observe", &self.shared.observe)
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}
