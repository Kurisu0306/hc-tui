# Herdr parity

> This page is upstream hc-tui's, kept as it is. [What this fork changes](fork.md) lists where this
> build draws or behaves differently.

The acceptance target is official **herdr 0.9.5** (`v0.9.5`). With the same
configuration, terminal size, programs and states, matching surfaces must
produce the same cells, glyphs, colors and attributes, and react the same way
to keys and mouse input.

The fixtures below were recorded against herdr 0.9.5-followcat (source revision
`d00953e081389eb5f8ea006896fbf4a17b2f9dfc`). It differs from 0.9.5 in two
server-side status detections, which the TUI draws no differently, and in three
client features that hc-tui carries as its own additions, not as parity claims:
text selection kept in popups, the keyboard shortcut lock, and SSH clipboard
image paste.

Parity covers what the herdr TUI has. For hc concepts it never had (terminals
started with a parent, machines, keep, documents), the reference is the
official Herdr app; see [CONTRIBUTING.md](../CONTRIBUTING.md).

**Validation status:** the joint M2 review did **not** accept the shell as
indistinguishable. M2.1 tightens the harness and covers the default 64-column
mobile boundary. M2.2 adopts the reviewed C3 facts and validates the explicit
fixtures against pinned `hc 0.1.17-followcat.8`. Baseline, Git, layout, reload,
input and quiet-release results are recorded below; promisor policy differences
are retained, never passes. This is not a claim about every source feature. C3 will not supply
first-paint program appearance: M3a retains VTs
for cached switching and documents first attach, reconnect and eviction as
known limitations. A fixture with missing core facts is `pending-core-fact`,
never a pass. Earlier passes establish only their explicit captured fixtures.

## Source and configuration

Port the reference UI, config and input code directly, keeping source-file
attribution and Apache-2.0 notices. Relevant paths include `src/client/shell.rs`,
`src/client/shell/`, `src/ui/`, `src/config/`, `src/input/`, `src/raw_input.rs`
and `src/pane/input.rs`. Use the thin client's actual behavior at the pinned
revision when similarly named older server-side UI code differs.

The baseline configuration is herdr's `config.toml`, normally
`~/.config/herdr/config.toml`, with herdr's parsing and defaults. Reading it
does not migrate or rewrite it. Any hc-tui-specific override must overlay
that baseline. Parsing a binding does not make an action outside the current
milestone available.

## Milestone coverage

| Milestone | Required parity |
|---|---|
| M2 | Sidebar and endpoint rows, pane cells/attributes/cursor, titles, switching/navigation, resize, applicable mouse behavior, baseline configuration, scratch PTY harness |
| M3 | Herdr-app structure reader, shared splits/focus/zoom/tabs, complete default/configured bindings and lock |
| M5 | Copy mode, selection and clipboard behavior/visuals. Mouse selection (drag, double-click word, edge autoscroll, absolute rows), the reference selection highlight, OSC 52 copy on release/Ctrl+C under `ui.copy_on_select`, forwarding pane-emitted OSC 52 and clipboard image paste over remote endpoints, keyboard copy mode (`keys.copy_mode`, motions, search, visual/linewise selection, copy feedback toast) and popup mouse selection are implemented. |

The M2 joint review pause stays in place. Later milestones do not excuse
incorrect behavior on an M2 surface. Popups, confirmations and other actions
must be checked when their implementation milestone adds them.

## Status vocabulary

Core record authority and herdr's display priority are separate decisions;
see [sidebar semantics](sidebar.md). After choosing the authoritative record,
adapt its word to the reference presentation:

| Core record word | Reference presentation |
|---|---|
| `working` | Working |
| `blocked` | Blocked |
| `error` | Error (hc-tui extension: urgent red, ranks right after Blocked and before Done, so auxiliary `working`/`done`/`idle` records cannot hide a failure; `●` in dots style, `!` in symbols style) |
| `idle` | Idle when acknowledged; Done after an unacknowledged completion |
| `done` | Idle without an unseen authoritative completion marker; Done with one |
| `ready`, `finished` | Legacy display aliases do not establish completion without a core marker |
| An unfamiliar word | Unknown; the reference has no separate unfamiliar-word status |
| No report | No agent status inferred from terminal contents |

The record's raw word and extensions stay in the inventory. The reference
renderer supplies status glyphs, colors, text and aggregate priority. A
record name, `source`, progress or blocked kind does not introduce a new
badge format. Unknown words must not be guessed to mean working or blocked.

## Core facts and replacements

These are specific data adaptations. They do not allow arbitrary screen
differences, broad regions to be ignored, or available data to be omitted.
The final harness must identify the exact fact responsible for an allowed
difference.

| Reference fact | Core facts and required replacement |
|---|---|
| Workspace/tab/layout identities | M2 uses raw `herdr.space`/`herdr.tab` labels and endpoint/cwd fallback, with distinct unlabelled tabs. M3 reads the herdr-app document and shares hc-tui layout. Display clipping never changes identity. |
| Agent runtime state | Use the authoritative root/named status record and the vocabulary above. Core supplies status; hc-tui does not add screen detection. |
| Manual, reported and OSC titles | All are available: `herdr.title`, status `title`, terminal `title`. Keep separate source fields. The optional core terminal `name` supplies the source name field. Title loss or swapping is a bug. |
| Shared completion acknowledgement | C3 still supplies no shared acknowledgement or output-consumption fence. Local acknowledgement resets/baselines on activity `(core_id, epoch, scope)` changes; `revision` alone does not reset it or advance recency. It is not synchronized or persisted across clients. |
| Global state-change ordinal | Optional C3 `activity.records[""].state_ordinal` and `completion_ordinal` are retained with `core_id`, `epoch`, `scope`, `revision` and named records. The maximum present clock orders comparable members of each incoming batch only; display receipts are allocated before watcher coalescing. Changed/new agents allocate from max current cache, unchanged retain, absent prune; foreign counters are never compared. Delayed A10 after A20/B displays A10 > B > A20. No timestamp/turn inference or permanent domain queues. See [chronology](#completion-identity-and-chronology). |
| Workspace branch | C3 `repository.branch`, displayed only for `state == "ready"`. Pending/stale/unavailable and future states retain their full facts but hide Git presentation; absence means unsupported. Validated against the pinned `.8` fixtures. On a core that does not advertise `repository_facts` (official `hc`), the branch comes from hc-tui's own probe instead, which copies the Herdr app's command and cadence: `git -C <folder> rev-parse --path-format=absolute --show-toplevel --git-dir --git-common-dir --abbrev-ref HEAD` through `machine.exec` on the terminal's machine, blank when detached or on any failure (see [sidebar](sidebar.md#workspace-branch-without-repository-facts)). The probe never runs where the core's facts apply. |
| Git ahead/behind counts | Nullable C3 `repository.ahead_behind`, with checked u64-to-usize conversion. Unknown stays absent, distinct from observed `(0,0)`. Promisor configuration, including false/empty values, deliberately suppresses counts. On a core without `repository_facts`, the probe fills the counts from `git rev-list --left-right --count HEAD...@{upstream}` (see [sidebar](sidebar.md#workspace-branch-without-repository-facts)); no upstream or any failure stays absent. Source policy differences are recorded separately, never passes. Validated against the pinned `.8` fixtures. |
| Worktree identity and label | Logical C3 identity groups by `(repository.core_id, checkout.repository_key)` and distinguishes `checkout_key`; all keys/paths stay opaque. Ready facts retain names, root, linked and bare flags in neutral checkout metadata. Following the official Herdr app (`herdr-app`, `defaults/mods/sheet-side/spaces.js`), linked Git worktree nesting is derived dynamically from checkout facts (`repository_facts` on fork `hc` for non-bare checkouts, or `git rev-parse --path-format=absolute --show-toplevel --git-dir --git-common-dir` via `branch_probe` on official `hc`, keyed per endpoint/machine and `common_dir`; linked means `git_dir != common_dir`, so submodule and `--separate-git-dir` main checkouts stay main), without a custom `hc-tui` document membership schema. Tree glyphs, `Collapse`/`Expand` toggles, aggregated status, and branch-derived child labels apply whenever a repository has both a main checkout and at least one linked worktree open; standalone linked worktrees stay flat. Worktree creation/open/removal are implemented through `machine.exec` (issue #129). |
| Repository-root fallback label | C3 `checkout.repo_root` and `repository.auto_label` replace launch-cwd inference; explicit herdr-app/space/tab membership retains precedence. A plain-directory observation is distinct from an unsupported absent repository object. Validated against the pinned `.8` fixtures. |
| Workspace/agent tokens | No documented mapping for the source configurable token/context-usage values. Leave token collections empty. Unknown protocol extensions are retained without guessing their meaning. |
| Agent state labels | No documented equivalent for the source server's state-label collection. Leave it empty; core parent addresses or record sources are not state labels. |
| Worker relationship | Core `parent` is available and remains verbatim. The reference sidebar has no parent-note field; a worker uses an ordinary agent row with its own identity. Unknown parents do not hide it. `ui.nest_worker_terminals` (on by default) instead follows the Herdr app's agents and peek mods (nested rows, the worker's own name, `from <parent>`, keep into the parent's space): see Workers with no tab and the worker popup under Slice 5. |
| Endpoint state | Local connection/subscription state and remote `machine.list` states drive the reference endpoint enum. Offline snapshots remain listed. RPC-only loss retains streaming terminal reports and marks stale machine information; subscription loss makes the retained inventory stale. Use the source stale/dimming presentation. |
| Size-owner identity | Active/observe role, size and focus facts are available, but the tested protocol does not name another size owner. Preserve role and authoritative sizes, and omit an invented owner name. Visible ownership notices and explicit take-control behavior still require validation. |
| Hostname | Use optional `hello.core.hostname` only with `os_hostname`, and connected/fresh `MachineView.hostname` for remote endpoints. Both title and tab status use the fact; missing/unconfirmed/offline facts produce no hostname text. Never substitute configured `core.name` or a relay alias, or run discovery commands. Validated against the pinned `.8` fixtures. |
| Server clock and timezone | Core exposes no remote clock/timezone fact. Datetime tab status uses the client local clock with the source formatter and sanitization. Remote clock/timezone parity requires a protocol fact. |
| Earlier cursor-style request | The tested cores omit earlier DECSCUSR visual shape/explicitness from initial attach paint. Follow the precise limitation below. |
| Earlier program default-color/palette overrides | The same cores omit prior OSC 10/11/4 state from first paint. Use the measured host defaults/palette until live program updates arrive, as described below. |

The optional source fields above remain absent in the renderer's normal
absence paths. Core-specific connection and ownership notices must use the
source notice/error presentation; their final text and interaction remain
part of the pending M2 review.

## Endpoint-state mapping

The current data adapter uses the reference endpoint states below. Cached
terminal reports keep their own status while endpoint freshness changes.

| Core/watch facts | Reference endpoint state |
|---|---|
| Local subscription online or static, inventory fresh | Online |
| Local first connection attempt | Connecting |
| Local reconnect/offline or stale inventory | Reconnecting |
| Local watcher stopped | Disabled |
| Remote machine `connected`, transport metadata fresh | Online |
| Remote machine `connecting`, transport metadata fresh | Connecting |
| Other remote machine state, or an unlisted remote prefix | Attention (its badge differs, see [known differences](#known-differences)) |
| Subscription lost | Reconnecting for retained remote snapshots |
| Only RPC lost | Attention for retained remote snapshots; terminal reports continue |

Literal text, hostname and datetime tab-bar entries are projected using the
source spacing and sanitization. Command entries are parsed but their shell
execution belongs to M4; saved agent-view labels require the M3 structure
reader. These are scope boundaries, not unavailable-core exceptions or
permission to mask configured M2 output.

## Initial cursor-style limitation

This was measured against core revisions
`ec8adcdf0da38e539e8702f7c37801647da035f3` and
`3ed2e9170f7112c444661530044a98d7cd719ebf`. It is a statement about those
tested revisions, not every generation-1 implementation.

A scratch program requested each of: no cursor style, `CSI 2 SP q`,
`CSI 5 SP q`, and `CSI 5 SP q` followed by `CSI 0 SP q`. The first attach
paint contained no DECSCUSR sequence in any case. The blinking-bar request
only added `CSI ? 12 h`, which preserves blinking but cannot identify the
visual shape or distinguish an explicit request from the user default.

M3a retains observe-only VTs for every pane in the current tab, plus an LRU
of 32 off-tab panes. The focused terminal has a separate active input wire.
Rendering prefers the persistent observer's completed paint, so routine cached
switching preserves live cursor style, OSC 12 and OSC 4 state. The observer
connections send no input, resize, focus or display-fact claims. VT scrollback
is bounded by `[advanced] scrollback_limit_bytes` (Herdr's key, 10 MB default)
for the active pane and every cached observer alike; a cold attach asks for
`[advanced] attach_history_lines` (5000 default) and a switch onto a cached
screen asks for the screen only, adopting the observer's VT at the first
paint. The off-tab cache is a fixed 32-entry LRU. An observer evicted past the
LRU drops its attach at once — it receives no background output while
evicted — and a revisit reattaches and repaints from core history. Current-tab
panes are pinned, so memory also scales with the explicitly displayed layout.

Visible current-tab panes also hold silent size leases, including the focused
pane, so focus switches have no gap without a visible size owner. These
controllers send size and measured display facts, consume credit, allocate no
VT and send neither human input, focus nor automatic replies. Leaving the tab
keeps the controller for as long as the pane's observer stays in the LRU, so
the program keeps its size while hidden, as it does under Herdr, instead of
falling back to the core's headless size and redrawing on every switch.
A visible controller recovers with passive `resumed`; it never claims focus
or sends input. Transport recovery alone does not reclaim another viewer's size.
This user-approved rule supersedes the earlier blanket observe-only rule for
visible split panes. One displayed geometry supplies rendering and both size
requests, including observer-loading and alternate-screen transitions.

First attach, reconnect and LRU eviction remain known limitations: the earlier
appearance is absent from the tested core paint. C3 will not add this fact.
These cases cannot be counted as exact parity before a fresh live program
request supplies the state. Native cached-switch parity is a separate M3a gate.

A client attaching or reconnecting after such a request cannot recover
that earlier visual shape from this paint. Until a live request arrives,
use the reference user-default policy and retain the available cursor
visibility, position and blink facts. Live DECSCUSR, reset-to-default and
unconfigured-program behavior must still match the reference. Initial
default style must not be replaced by a guessed block or bar.

Underline kinds, wide and combining cells survive core paint. Explicit
truecolor styling and ModifyOtherKeys2 also survive. Loss of those
attributes or keyboard modes is a client bug, not this limitation.

## Initial program-color limitation

The same two core revisions above were tested with program requests made
before attach: OSC 10 foreground `#abcdef`, OSC 11 background `#102030`,
and OSC 4 palette entry 1 `#405060`. Readiness was confirmed through a
program-set OSC title before attaching, so these requests had already
reached core.

Neither first paint contained the prior OSC 10/11/4 state. In these pins,
`crates/ghostty-vt/src/lib.rs` configures the first-paint formatter with
palette serialization disabled. Decoding the complete paint with the same
host seed used for UI comparison showed the replacement precisely:

- A character using palette entry 1 used the decoder's host/baseline entry,
  rather than the program's `#405060` override.
- Default foreground/background used the host/baseline values, rather than
  the program's `#abcdef`/`#102030` requests.
- An explicitly styled truecolor character retained its exact `#010203`
  foreground.

Live OSC 10/11/4 updates were preserved byte for byte, and the native decoder
then applied their actual values. This gap is limited to program color
state established before initial/reconnect paint; terminal inventory also
provides no corresponding color fields. A fresh VT uses the measured host
defaults/palette, or the reference absence behavior for unreported host
facts, until a live program update supplies the missing state.

Live overrides and resets must remain correct: a late host reply must not
erase a program override or promote it into a host default. Resetting the
program's override must reveal the latest host value. A parity case for
this initial-state gap must still compare text, geometry, attributes and
unaffected colors; it must not mask a whole pane.

## Required harness and review evidence

The committed harness must run both programs through real PTYs at 80x24,
120x40 and 200x50. It must:

- Create unique owned herdr and hc scratch sessions with temporary HOME/XDG
  directories, neutral programs and explicit endpoints; never attach to an
  existing/default session.
- Use a private copy of the reference configuration and leave the original
  unchanged. Do not invoke unrelated custom commands during fixtures.
- Replay the same key and mouse scripts, including switching, navigation,
  divider dragging, applicable scrolling, focus and resize.
- Compare text, wide/spacer cells, colors, attributes and cursor state with
  the same native VT decoder and host foreground/background/palette seed.
- Replay resize events in order. Capture checkpoints before detach and keep
  teardown output separate; core paint can itself begin with alternate-screen
  reset sequences, so stripping bytes at those sequences is invalid.
- Verify actual program input, including the 25 legacy and 25 inner-Kitty cases
  for each of the zero-capability and confirmed-Kitty host profiles
  (100 captured cases), 23 held/layout/live-mode/orphan cases, seven focus
  cases, 35 functional-key cases and 225 mouse cases: 390 total, all from
  the pinned reference in `crates/hc-tui/tests/fixtures/`. With the reference
  manifest, both clients replay every fixture and their post-case/detach
  input is checked too. Only synthesized CSI-u release ordering in the
  detach tail is compared as a multiset: the reference drains a HashMap.
  Release contents/counts and all other bytes remain significant.
- Restore terminal modes, stop and reap owned processes, and retain recovery
  evidence if verified cleanup fails. Keep private captures/logs/keys outside
  the public repository.

Reference-derived expected bytes or cells must not be regenerated from the
candidate to make failures pass. Record each mismatch and its exact cause;
fix every available-fact mismatch. The M2 pause review must contain the
surface parity table, actual measurements, final check/CI results, precise
limitations and remaining joint-review questions.

## Completion identity and chronology

M3b consumes the C3 `.8` per-record activity contract. Completion is a
non-null `completion_ordinal` on a present root/named idle/done record, not
an observed Working transition or a turn change. Initial idle/done is
readiness. Baseline existing markers on first epoch observation and lifetime
changes; ordinary reconnect retains client-local acknowledgement. Only the
existing focused, composed, fresh visible-pane render gate acknowledges.

Within `(core_id, epoch, scope)`, state/completion ordinals order comparable
members of a new ingestion batch. They do not constrain historical display
rank: late A10 after A20/B receives the newest receipt. Bounded watcher metadata
preserves receipts before a slow reader coalesces views. Reconnect, metadata,
revision, turns, timestamps and acknowledgement do not advance unchanged facts;
absent agents are pruned and allocation uses max current cache. Saturated ranks
tie stably. No foreign counters or permanent domain queues order agents.
Existing activity-domain baselines retain their receipt; reference-compatible
epoch display rebuilding remains pending as a separate patch, including new
post-epoch work arriving before a draw. See [the precise ordering rule](sidebar.md#attention-seen-state-and-order).

There is no shared acknowledgement or ordered output-consumption fence.
Inventory can precede stalled stream output, so that race remains an explicit
limitation. Native chronology captures require fresh fixture output and stable
post-reconnect frames; they do not claim stall-race, initial/reconnect appearance
or cross-client Done parity.

## Release activity and size ownership

Pre-C3 cores treat human release DATA as activity, which can reclaim size.
M2.2 opts in to `quiet_human_release` and sends frame kind 7 only when the
hello feature, attach request and affirmative attach reply all confirm it.
Keys and mouse releases are tagged before encoding; bytes are never inspected
to classify a release. The human input gate, FIFO, chunking and drain fence
remain shared with ordinary input. Observe and silent size-holder paths
cannot send human releases. Missing/false confirmation uses DATA, never
AUTOMATIC_INPUT, retaining the older core's activity policy.

Parked releases stay on their original negotiated wire; graceful synthetic
releases drain before CLOSE. Dead-wire releases are not synthesized/replayed.
The owned phone/desktop harness now checks exact kind 7 payloads during the
release interval, delivery to the child and retention of the phone's size.
The `.8` native ownership run confirms all three negotiation signals, the
exact kind 7 release payload during its own interval, child delivery and
retention of the phone's 40x20 allocation. It also proves passive recovery
of five cut desktop connections, fresh observer output, automatic fallback
after phone detach and reclamation on real allocation change. Fake-core
request/hello/reply combinations retain the unconfirmed DATA fallback.


## First paint, input ordering and recovery

The two pinned cores terminate initial attach paint with `CSI ?9001h/l`,
after the restored keyboard and paste modes. Human input waits for that
marker, including when paint and marker span DATA chunks. The marker is
also the observer-resize repaint gate. A core that omits it cannot hold
either gate forever: the first DATA chunk arms a bounded fallback —
200 ms after paint starts, or 256 KiB scanned without the marker —
which releases queued input and the fresh surface state, flushes a
repaint's held tail as live bytes, and notes "paint marker omitted" on
the status line instead of the error card. Viewer state is
synchronized before initial input; live focus/resize/facts and human input
then share a FIFO. The writer crosses a DATA fence before priority controls
and CLOSE. An actual resize during fragmented paint is applied at the gate.

Input never crosses terminal/incarnation identity. A new attach reply's
`created_ms` and pid are checked even if inventory is late. An ambiguous
disconnected batch is rejected as a whole with a notice; a dropped prefix
must not leave a later Enter eligible for replay. An undispatched key tap
is cancelled with its queued repeats on key-up or focus loss. New semantic
input accepted after loss waits for the recovered paint.

A local resize known to be unsent is retained across recovery. Core has no
acknowledgement for a resize accepted before a transport died; a resumed
attach cannot distinguish that from another viewer's later claim. It does
not repeatedly resize merely because it reconnected. The ownership notice
and explicit take-control action remain available.

## Graceful detach and dead-wire releases

Like the reference server, hc-tui retains forwarded key presses separately
from client shortcuts, then releases the remaining presses on graceful
detach. A later UI-consumed press does not erase an earlier delivered press.
Unencodable Hyper/Meta chords still update the source-style held-key ledger.
Healthy parked routes retain their original generation and current modes.
A forwarded press replaces the same code across all routes, as in the
source server; a UI-consumed key does not. A switch retains outstanding
server-held presses until real release, replacement or actual detach.

There is one narrower transport limitation: the reference server owns native
key leases and can synthesize releases when a client disappears. Core's DATA
stream carries bytes and does not maintain those native leases. If a wire
dies after a press reached the program, hc-tui cannot deliver the later
release on that dead wire. It never sends it to a replacement incarnation
or another viewer to conceal the loss. Undispatched taps, ordinary key-up,
healthy switched routes and graceful detach are not covered by this gap.

## Title and teardown comparisons

The native decoder includes outer title and host modes as well as every
cell's resolved underline color. All title templates compare exactly,
including the default `{hostname}: {workspace}`. M2.2 removes the old
core-name/OS-hostname exemption. No cells are masked. Complete restored
frames, including cells, cursor, modes and retained title, are also compared
before a run can report success.

Detach must restore raw mode, cursor visibility, line wrap, keyboard flags,
alternate screen, paste, focus, mouse and scheme reporting. The tested
reference retains its last window title on exit, so hc-tui follows that
measured behavior rather than inventing a title reset.


## M2.1 harness and action coverage

The default plain-directory run includes 80x24, 120x40, 200x50, 65x24,
64x24 and 40x24. Source switches to mobile layout at **64** columns. Both
mobile widths exercise keyboard and mouse switching, every fixture status,
the full switcher menu and its Help action. Requested status glyph/color,
selection highlight and return to terminal mode are explicit readiness
conditions. Menu Help preserves Navigate/report-all while the switcher is
suspended, matching source, then resumes the appropriate mode on close.

Resize requires a unique child-generated marker, emitted only after its
actual PTY grid matches the expected allocation. Decoder dimensions alone
cannot satisfy it. Host checks include legacy mouse modes9/1000/1002/1005/
1015 and ModifyOtherKeys0/1/2. Teardown restores the simulated host's default
Block/steady cursor, not just visibility. Only fixture-listed synthesized
release segments permit unordered drain; their byte positions relative to
focus and every other event remain fixed. Late ordinary input fails before
detach; bounded quiescence is not proof about arbitrarily delayed traffic.

`--scenario repository` creates an owned local Git repository, a locally
tracked upstream branch with two commits ahead and one behind, a linked
worktree and an unlabelled terminal in `src`. No network fetch occurs.
The default desktop checkpoint requires both clients to show `fixture-main`,
`↑2 ↓1`, `fixture-linked` and `acme-shop`. Core repository/activity observations
must settle and pass independent field assertions before starting its UI.
Additional cases remove Git from the owned PATH, supply a nonexecutable Git,
detach HEAD, and set promisor configuration to true, false or empty. There
is no network fetch or viewer repository probing. At65/64/40 columns the
fixture compares the workspace picker and return with the same keys.

All raw differences fail, even with a core-policy annotation; policy annotations
never waive unrelated rendering, cursor, mode or title differences. An exact
surface match with an explicit semantic policy difference remains
`core-policy-difference` (`passed:false`, exit3), never a parity pass.
The pre-C3 66-difference/exit2 evidence is historical. The `.8` standard
repository fixture now matches exactly at all six sizes, including complete
post-detach frames. Missing Git, nonexecutable Git and detached HEAD also
match exactly at 120x40. All three promisor variants retain five raw cell
differences on the count segment, `passed:false`, exit1. Their complete source
frames equal the standard known-count source control; their complete candidate
frames equal herdr's missing-Git unknown-count control. No cells, cursor, modes
or title are masked. These are documented core-policy differences, not passes.

| Displayed binding/menu group | Current behavior and scope |
|---|---|
| Detach, Help, toggle sidebar, workspace picker | The four implemented M2 actions. Navigation inside the picker and mobile Help/Detach menu targets work. |
| User Alt+F popup/custom command | Parsed but direct commands are silently consumed, with no execution or notice. M4 command/popup scope; not a missing core fact. Fixture scripts never send Alt+F or execute its command. |
| Layout/tab navigation and lock | M3a implements indexed workspace/tab/agent selection, previous/next, directional pane focus/swap, cycle/last pane, zoom/resize and Ctrl+G lock with default/configured bindings. With multiple sidebar endpoints, previous/next workspace and previous/next/focus agent cross every Online machine in sidebar order (the reference's `handle_endpoint_navigation`); indexed workspace selection stays on the active endpoint and tab previous/next stays in the focused workspace. |
| Reload config binding/menu | M3a.1 rereads local herdr config, rebuilds bindings/theme/chrome and reallocates panes. Invalid sections keep their old values while valid siblings apply; parse/read failures retain the current config. Manual sidebar width and agent sorting survive. |
| Settings binding/menu | M4 implements the reference overlay: the five sections (theme, indicators, sound, toast, integrations), live theme preview, `write_edit` saves and the same config-reload path as the reload binding. The Integrations section has no `integration.list`/`integration.install` core methods in hc, so it renders the reference's empty state `no integration targets available` and applying it is inert — the reference renders its built-in target list instead, so that one checkpoint differs by the missing core methods (Known differences). |
| Mutation actions | M3a includes new tabs, both split axes, close tab/pane and rename tab/pane, with matching dialogs. M4s1 adds the right-click context menu (workspace/tab/pane targets, reference items/geometry/highlight), workspace new/rename/close including the mobile `+ new workspace` row, and machine dialogs (add/connect/rename/remove). The machine menu also carries `New workspace`, so a workspace can be created on any connected machine, including an empty one. Custom commands, notifications, scrollback editing/clear and remaining actions stay in later M4 slices or M5. |
| Copy mode/selection/clipboard help entries | M5 implements the binding (`keys.copy_mode`, default `prefix+[`), the copy cursor/mode bar/search prompt visuals, motions, search and visual/linewise selection, plus mouse and popup selection through OSC 52. The help overlay lists the same entries as the reference. |
| Create/open/remove worktree help entries | Listed for source help fidelity. All three act (issue #129): `new_worktree` (default `prefix+shift+g`) and `open_worktree` through the reference's overlays, `remove_worktree` through the reference's confirmation with herdr-app's safety checks, every git command via `machine.exec`. Read-only Git/worktree presentation remains required. |

The joint review accepted documented deferral of dead-wire held releases,
resize acknowledgement ambiguity, remote clock/timezone and currently unused
token metadata. C3 hostname, Git facts and quiet human release are implemented
and verified in the stated native fixtures. C3 does not supply first-paint appearance; the client cache handles routine switching.
M3b derives completion and recency from authoritative C3 counters. Acknowledgement stays client-local and
only follows a composed, completed visible paint while the client is focused.
There is no cross-connection completion/output fence yet: new inventory can
arrive while stream output is stalled, so a paint can be older than its status.
That stall race remains a documented limitation, not a proven acknowledgement
match. Reporter state labels remain deferred.


## Cross-viewer sizing and passive recovery

The tested core chooses the most recently active non-observe viewer. A phone
attaching to a pane visible on the desktop therefore takes size; desktop
observers follow the authoritative grid. A size holder and the input wire
reconnect with `resumed: true`, without focus or human-input activity. Merely
recovering the desktop transport does not displace the phone. When the phone
detaches, the remaining passive desktop viewers restore the desktop allocation.

Entering a tab creates size holders for panes that have none; a revisit reuses
the ones still cached, and a reused holder doesn't reclaim size from another
client by itself. Moving focus opens
that pane's active input wire, and a real allocation change sends a resize.
Those local activities, input and explicit take-control may reclaim sizing;
unchanged allocation or a mismatching core grid does not trigger a reclaim loop.
Alternating genuine activity can legitimately cause repeated reflows.

This differs from pinned herdr's direct-attach resize lock, which protects the
direct viewer from TUI layout resizes until detach. hc-tui follows hc's current
latest-activity policy and cannot promise that lock. A phone initially wins;
a desktop user returning can take size back. Exact lock parity would require
an explicit core ownership contract, not observer-side guessing. M3a.1's owned
proxy regression cuts only desktop transports, confirms live passive attach
replies plus fresh observer output, verifies phone size retention, automatic
fallback on phone detach and real desktop-allocation reclamation.

## Close identities and the remaining race

In the pinned pre-C3 core, canonical `t...` addresses are not recycled for a
new terminal within preserved core state. The serialized registry retains a
monotonic `next_id`; allocation refuses exhaustion instead of wrapping.
Names may be reassigned, but hc-tui closes canonical addresses. Thus normal
allocation cannot replace a closed record with a different terminal at the
same address between validation and kill. State replacement/reset and remote
origin redirection are outside that per-core identity guarantee.
See the [pinned terminal registry](https://github.com/herdrdev/herdr-core/blob/ec8adcdf0da38e539e8702f7c37801647da035f3/crates/herdr-core/src/terminals.rs#L211).

Displayed herdr-app membership authorizes an explicit user close; adopting the
terminal into an owned layout is not required. The foreign document remains
read-only. A concurrent move after the final membership reread can still race
`terminal.kill`, which has no conditional incarnation/membership guard. Kill
and layout writes are not atomic and group closes may partially succeed. An
absolute conditional-close guarantee remains a core follow-up.

## Cursor-color evidence

Native captures compare cursor position, visibility, shape and blink. M3a.1
also exports and compares any emitted host cursor-color override; the decoder
has an OSC12/set/reset regression. The pinned thin-client cached-switch capture
emits no host cursor-color override on either side (`null` in both captures).
That absence match is not native proof that the program's earlier OSC12 value
survived. Retained program OSC12 state is unit-tested only. Native indexed-cell
colors and OSC4 palette comparisons remain separate evidence. First attach,
reconnect and eviction appearance limitations remain unchanged.


## M2.2 native evidence

Core archive SHA256: `f2ec0f45b87a05dfaf63222f7c80db76231e09f8f68654526d397478ff5512a4`.
Extracted `.8` binary SHA256: `5f6cd86e61fdb90b703fb63a1398cf868c29acb107b0717de47a90c847da4b90`.
The archive was copied, verified and extracted without building or modifying core.
All runs used owned scratch sessions, temporary HOME/XDG roots and read-only
original configuration. Complete cells, attributes, cursor, host modes and titles
are compared; restored frames add one required checkpoint per run.

| Native profile | Matching checkpoints |
|---|---:|
| M2, six sizes | 154 |
| M2 host ModifyOtherKeys profile | 33 |
| Standard repository, six sizes | 18 |
| Explicit hostname tab status and title, 120x40 | 33 |
| Default layout/reload, six sizes | 256 |
| Configured layout/reload, six sizes | 280 |
| Previous-move-only layout | 45 |

Missing/nonexecutable Git and detached HEAD each add two matching checkpoints.
Three promisor cases are excluded from matching totals. All 390 paired immutable
input cases and 14 positioned detach tails match; four opt-in protocol integration
tests pass against `.8`. All 13 layout runs prove two-client convergence and both
reload rounds. M4's Settings overlay replaces the earlier `pending-feature`
notice path: the binding/menu entries now open the real overlay and the layout
scenario compares its cells directly. Original config and expected input bytes
are unchanged, owned resources clean up, and measured disk space stayed above
the 12 GiB floor.

Native validation corrected an automatic worktree grouping assumption: Git
checkout identity and Herdr-managed membership are different facts. It also fixed
one stale three-argument Settings comparison call after the title exemption was
removed. Earlier failed captures are retained outside the repository; they are
not acceptance passes. M3b chronology evidence is recorded separately below;
remote hostname qualification is unit-tested, while this native hostname profile
covers the local endpoint. Appearance, consumption-fence and deferred-action
limits above remain in force.

## M3b chronology evidence

The results below are historical coverage, not acceptance of the correction
round. M3b remains unaccepted. The receipt patch has model/watcher tests;
corrected alias, handoff and full native matrices still require later gates.

The pinned `.8` archive and `d00953e0` reference remain unchanged. Three
agents in named tabs acquire idle readiness, work, then finish in known core
completion order while another tab is visible. Native captures verify Done
priority, repeated-word stability, visit acknowledgement, another-tab attention
and mobile switcher ordering at all six sizes: 114 exact checkpoints. A
WezTerm host profile adds 19 exact checkpoints and proves ModifyOtherKeys1.

The historical restart capture retained the candidate UI across an owned core
restart but relaunched the reference client; it did not prove same-live-reference
UI recovery. The earlier assertion that the reference has no preserving restart
API was incorrect: pinned `server.live_handoff` preserves pane/program processes.
The actual later owned default-local probe replaced the server, then the reference
UI restored the terminal and printed the live-update shutdown error. Its individual
exit status was not saved, and no fresh post-handoff paired frame passed.

Pinned default-local source exits 1 for that shutdown. Candidate R1 still requires
same-live-UI reconnect; this necessary lifecycle distinction does not relax
steady-state local R0 surfaces. Saved-endpoint federation has a separate supported
reconnect path, with a genuinely healthy owned peer and matched topology required
for any paired frames. Its fixture/runtime gate, full-lifecycle reporter retention,
individual exit/liveness evidence and candidate recovery are still pending.
Protocol stdio-adapter evidence cannot establish native SSH acceptance. No client
relaunch is same-live-UI proof. Old captures/classifications remain unchanged.
First reconnect appearance and the stalled-output fence remain unproven.

M2/M2.2/M3a regressions retain their explicit coverage: 154 default, 33 host
MOK, 18 repository, 33 hostname/status and 581 layout checkpoints, plus six
exact Git fallback/detached checkpoints. All 13 layout runs retain shared
layout convergence and both reload rounds. The Settings overlay is ported in
M4 (the former `pending-feature` notice is gone); managed worktree groups
were resolved without a custom membership schema — fact-derived grouping
(#133) and the worktree actions (issue #129). Three promisor variants each retain five raw count-cell differences,
`passed: false` and nonzero exit; their full known/unknown control surfaces
explain core policy without masks. They are excluded from matching totals.

All 390 immutable paired input cases and 14 positioned detach tails match;
four opt-in `.8` protocol integrations pass. A fixed100ms tail sample once
captured only nine of eleven reference release packets. The harness now waits
up to five seconds for the unchanged positioned fixture and a stable interval;
missing, extra or malformed bytes still fail. Failed pilots remain excluded.
No expected bytes, original config or foreign structure is rewritten. Owned
sessions clean up and disk stays above the 12 GiB floor. Cross-machine counter
isolation and deterministic merge behavior have model tests, without a native
multi-machine chronology claim.

## Known differences

These are measured behavioral differences, not bugs waived by annotation.
Everything else on the compared surfaces still diffs normally.

- **Kitty graphics are host-probed and auto-enabled by default.** herdr 0.9.5 shows inline images by default and probes
  nothing: whenever its setting is on it always emits image commands at the host. hc-tui auto-enables them by default
  when `terminal.kitty_graphics` (or the legacy `experimental.kitty_graphics`) is unset or `true`, gated by a positive
  host probe — hc-tui asks the host for support at startup (`ESC_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA ESC\` before the
  primary-DA canary) and emits nothing before a positive answer or after a negative one, degrading silently unless the
  user explicitly set `kitty_graphics = true`. Setting `kitty_graphics = false` disables inline images even on capable
  hosts. Everything painted over the pane surface occludes the images behind it — popups, floating panes, menus, modals,
  notices, the mode bar and the copy-mode marks — by cropping each placement at cell boundaries, the same rule as
  herdr; only Unicode placeholder cells and per-client history remain open from the parity plan. It does not set
  `TERM_PROGRAM` for panes, which `hc` owns. Without host support or with `kitty_graphics = false`, a pane's VT stores
  no images and answers image queries as unsupported. See [runtime](runtime.md#inline-images-kitty-graphics).

- **Mobile placeholder row.** The active-machine banner (herdr
  `endpoint_notices.rs`) and the "Select a connected machine." placeholder
  (herdr `composition.rs`) match herdr 0.9.5 on desktop: with no snapshot the
  placeholder shows alone and the banner is not drawn, as in herdr's
  `compose_unavailable`. On mobile herdr paints the placeholder on row 0 of
  the pane area; hc-tui has a mobile header there, so the placeholder is on
  the first row of the pane area, right under the header. See
  [sidebar](sidebar.md#active-machine-banner-and-placeholder).
- **Agent list follows the focus.** The reference scrolls its agents list only
  on previous/next agent and endpoint-agent navigation; a tab switch, a
  workspace switch, a sidebar click, a pane-focus key or a core-driven focus
  change leaves the list where it was, so the focused row can sit out of view.
  hc-tui scrolls the focused agent's row into the visible part of whichever
  agents list is drawn — the plain agents panel or the aggregate
  `endpoint_agents` list — on every focus change, using the reference's own
  `list_scroll_start_to_reveal` so an already visible row moves nothing. A
  manual wheel or scrollbar scroll is left alone until the next focus change,
  and focusing a pane that is not an agent touches no scroll. This is a
  deliberate, user-requested addition beyond the pinned source; a parity
  checkpoint whose only difference is the list's position after a focus
  change is documented here rather than treated as a bug.
- **Chronology after a server restart.** hc keeps its activity domain across
  an owned restart (the epoch changes, existing markers baseline into the new
  epoch). Herdr's `server live-handoff` replaces the server but resets
  chronology to null. A fresh client therefore baselines retained completion
  facts one way in hc-tui and another in herdr, and equal-priority ordering
  after a restart can legitimately differ between the two.
- **Receipt order across machines.** Foreign `(core_id, epoch, scope)`
  domains are never compared with each other's counters; cross-machine agents
  keep their local ingestion order. Two clients watching cores restart or
  report in different sequences can show different equal-priority orders
  without either being wrong.
- **Stalled-output acknowledgement race.** There is no ordered
  output-consumption fence in core: inventory can publish a status while a
  stalled attach stream still holds older bytes, so a paint can be older
  than its status. Client-local acknowledgement follows a composed, fresh,
  focused visible paint; the race itself is a documented core limitation.
- **Reconnect overlay.** After a core restart, retained-pane screens keep
  their last paint while the fresh attach opens, so a brief "Reconnecting /
  Waiting for a fresh terminal paint" notice can appear where the reference
  shows nothing. It is transient — measured clearing in under one second
  after restart in the `.9` native runs — and the chronology checkpoint now
  waits it out and records the delay.
- **Machine state words (hc-tui only).** The reference badges every
  Attention machine the same way. hc-tui names the machine's own state:

  | Core `machine.list` state | Sidebar word | Colour |
  |---|---|---|
  | `connected` | `●` | green |
  | `connecting` | `◐ connecting` | yellow |
  | `needs_login` | `! needs login` | red |
  | `unreachable` | `· unreachable` | grey (`overlay0`) |
  | a state this client does not know | `· <state>`, `_` shown as a space | grey (`overlay0`) |
  | none: unlisted prefix, or `machine.list` is stale | `! error` | red |

  A sidebar too narrow for a state's words shows `! error` in red.
  Only the sidebar's machine row changes. The collapsed sidebar glyph, the
  active-machine banner, the placeholder and the mobile switcher still show
  these as Attention.
- **Machines popup (hc-tui only).** `prefix+m` lists the machines and runs
  `hc machine login` for the one picked when it is not online (`--via`
  machines are only connected); the reference has no such surface. See
  [keys](keys.md#machines).
- **Machine context menu and dialogs.** The reference TUI has no machine
  management surface: a right-click on a machine row falls through its
  dispatch and shows nothing. hc-tui opens a machine menu — the Local row
  offers `New workspace` and `Add machine`; a connected remote row offers
  `New workspace`, `Rename machine` and `Remove machine`; a disconnected one
  offers `Connect` in place of `New workspace`, since Connect does nothing on
  a machine that is already connected, plus `Log in` (not on a `--via`
  machine), which acts like `Enter` on it in the machines popup without
  opening the popup. `New workspace` creates on that
  machine (home or default cwd, like the `new workspace` action) so a
  workspace can be made on any connected machine, including an empty one.
  Add/Rename use the shared rename-dialog surface, Remove the shared confirm
  surface, and Connect needs no dialog. These rows and dialogs are an
  intentional extension, exercised on the fake core only — no parity
  checkpoint compares them and real machines are never added or removed in
  tests. The `new workspace` action itself follows a sidebar highlight (the
  Navigate/mobile picker's selected row) when one exists, else the active
  machine; the highlight is the only keyboard-reachable machine selection,
  so no context-menu key was added (the reference opens context menus by
  right-click only).
- **Default workspace.** As in herdr 0.9.5 (`ensure_default_workspace`), a
  session without workspaces gets one while a client is attached: at startup,
  after the last workspace is closed, and after its last shell exits. No name
  prompt appears. herdr's server creates it; the hc core leaves that to its
  clients, which leads to these differences:
  - It opens where `new workspace` on an empty core does, in the core's default
    folder. herdr uses the server's home, or `terminal.new_cwd`.
  - It is made on the connected core only, and only when no known machine has a
    workspace either. herdr fills each server on its own. `hc-tui` waits while a
    machine is still `connecting`, and does not wait for an unreachable one, nor
    on a core without `machine.list`.
  - A failed attempt shows one notice and is not repeated until a workspace has
    existed again. A default workspace that ends within two seconds is not
    replaced, so a shell that cannot start does not loop.
  - Several clients create one workspace between them (see
    [layout](layout.md)). Any of them may be the one, and the others show it at
    its size until they take control.
- **Global command menu.** The sidebar footer's `menu` launcher opens the
  reference's menu — `settings`, `keybinds`, `reload config`, an
  `update ready`/`what's new` row while an update or its notes are known,
  and `detach` — anchored above the footer, right-aligned with the
  launcher, opening and closing on a launcher press and driven by
  Up/Down/`k`/`j`, Enter, Esc and pointer move/click. Rows dispatch the same
  actions as their keybinds; the update row opens hc-tui's in-client update
  card instead of the reference's release-notes overlay, and the launcher's
  `●` dot keeps its accent (update) and green (pending restart) colours.
- **Agent context menu.** The reference TUI has no agent-row menu: a
  right-click on an agent row or chip falls through its dispatch. hc-tui
  opens an extension menu in the reference's style — `Send a line...`
  (a small text dialog → `terminal.send`), `Interrupt`
  (`terminal.interrupt`), `Mark read`/`Mark unread` (`herdr.seen` through
  the dedicated seen writer; unread writes `turn - 1` and is inert at turn
  0), `Keep`/`Park` (`terminal.keep`; park first clears the `herdr.space`/
  `herdr.tab` placement labels like herdr-app) and `Kill` behind the shared
  confirm dialog (`terminal.kill`). Every action re-reads the terminal's
  `created_ms` before acting, like the reference's rename/close flow.
  Exercised on the fake core only — no parity checkpoint compares these
  rows and no real agent is ever sent to, interrupted or killed in tests.
- **Worktree actions and context-menu items.** Grouped main-checkout
  workspaces offer `Collapse`/`Expand` (`ToggleGroup`) to fold or reveal
  their linked worktree children on both fork and official `hc`. `New
  worktree` and `Open worktree...` (and their `new_worktree`/`open_worktree`
  keybinds) act on any Git checkout the core's facts or the branch probe
  report, following herdr 0.9.5's overlays and herdr-app's git flow
  (issue #129): the create overlay pre-fills a generated
  `worktree/<adjective>-<noun>-<hex4>` branch, previews
  `<worktrees.directory>/<repo>/<branch-slug>`, checks out an existing
  branch or creates one from `HEAD`, and opens an auto-labeled workspace
  on the checkout; the open overlay lists `git worktree list --porcelain`
  checkouts (bare/prunable filtered, `open`/`detached`/`root` status
  labels, `/` filter, clamped Up/Down) and focuses the workspace already
  on a checkout or opens a new one. Every git command runs through
  `machine.exec` with `on` for the workspace's machine — the reference
  TUI runs git on its own server — and a core that does not offer or
  denies exec reports an `Unavailable` notice. Replacements: the
  mutation deadline is 120 s (herdr-app allows 600 s); the open overlay
  closes on submit while the workspace creation runs through the shared
  store (the reference waits for its server's `WorktreeOpened`); the
  open-checkout match prefers an exact checkout-root fact over
  herdr-app's deepest-checkout walk; the open list keeps
  `git worktree list` order (main first, registration order — herdr
  TUI's behavior; herdr-app's committerdate re-sort and its recency
  labels are not ported); git runs without the reference TUI's
  `LC_ALL=C` pin — `machine.exec` carries no environment — so a
  non-English dirty refusal fails open into the error line instead of
  force consent (the safe direction); non-Git and linked-source notices
  drop the reference's "Herdr" wording. `Delete worktree checkout...`
  (`remove_worktree`) opens the reference's confirmation on a linked
  worktree only, with herdr-app's safety checks: the prepare step reads
  dirty status, the worktree lock and submodule commits that exist
  nowhere else, and shows them as upfront warnings (the reference TUI
  only escalates after a dirty refusal; hc-tui also escalates a dirty
  refusal that appears after a clean prepare). Enter closes the space's
  terminals and waits up to 10 s for them to exit before
  `git worktree remove` — force only with the shown consent — and the
  branch stays; the fallback focus prefers the repo parent workspace.
  Replacements: the confirmation says "The workspace will close."
  (the reference: "The Herdr workspace will close."), long warnings
  wrap to the popup width, and the reference's leftover-unregistered-
  checkout recovery after a forced remove is not ported.
  Stricter than the reference (review of #137): the dirty check forces
  `--untracked-files=normal --ignore-submodules=none`, so a repo that
  hides untracked files or submodule edits in its own config cannot make
  `--force` delete them unseen; the confirmation names initialized
  submodules because git forces their removal. The remove prepare
  refuses a folder that resolves to the main checkout, and the re-check
  requires an exact, tracked (non-bare, non-prunable) `git worktree list`
  entry before any terminal closes. Submodule checks fail closed on
  timeouts, truncated output and unexpected git exits, and the walk is
  bounded (256 modules, depth 8). The action is bound to the core and
  endpoint it started on: a core change cancels it. A wait that times
  out disarms its deadline and removes nothing until the user presses
  Enter; a held Enter (key repeat) never confirms, and the delete button
  is absent when the terminal cannot show the path, the warnings and the
  buttons in full (at least 32 inner columns for the two buttons).
  The dirty check also asks every initialized submodule (nested ones
  too) for its own status with the same overrides, because a
  submodule's config can hide files from the parent's status. A
  submodule commit on no remote counts as unpushed even when the
  parent pins it: the parent records only the hash, so forced removal
  would destroy the only copy. Submodule names and paths from
  `.gitmodules` are validated before they build a path, and the nested
  `.gitmodules` probe is a positive `git ls-tree` query. The git
  removal waits for the close request to succeed as well as for the
  terminals to exit; a stale outcome never drives a newer action; the
  action keeps the machine it started on and ends when its workspace
  disappears.
- **Workspace rename persistence.** The reference stores workspace labels in
  its own client state; hc-tui persists the rename as an `adoptions` entry in
  the owned `hc-tui` document (`machine`, `space`, `name`, `custom_label`),
  CAS-written with opaque/concurrent fields preserved. It never writes the
  foreign `herdr-app` document, and owned adoptions override foreign labels
  for cwd-grouped workspaces too.
- **Navigate-mode binding tail.** In the reference's `route_navigate_key`, an
  unmatched key still resolves prefix-dispatch bindings — e.g. `z` executes
  `prefix+z` (Zoom) and leaves Navigate. hc-tui consumes unmatched Navigate
  keys without dispatch. Measured: while Navigate is held open, a plain `z`
  keeps the NAVIGATE bar in hc-tui where the reference exits to Terminal.
  Pane-focus/cycle bindings, the foreign-preview reject notice and the
  custom-command tail of that function are equally undispatched. Pre-dates
  M4s1 (M3a navigate surface); the M4s1 scenario exits Navigate with Escape
  before later checkpoints, and the gap stays open here rather than fixed
  inside this slice.
- **Synthesized notifications.** hc's core emits no notification events; the
  reference receives `SemanticNotification`s from its server. hc-tui derives
  alerts client-side by diffing each pane's effective status word on every
  reconcile — the herdr-app `alert` rule (blocked/error entries and busy
  exits; panes only, never sub-agents; unseen targets only; at most once per
  turn) — then runs the reference client pipeline unchanged (settle delay,
  completion-evidence validation, same-pane dedupe, queue, kind TTL). The
  visible card/banner, OSC 9/99 bytes and `prefix+o` focus are byte/frame
  identical; only the trigger evidence is a word diff instead of a server
  event.
- **Notification sound as a host bell.** The reference plays `done.mp3` /
  `request.mp3` (or configured paths) through an audio player; hc-tui has no
  audio surface and writes a single BEL to the outer terminal per accepted
  sound request. `[ui.sound]` gating, per-agent overrides and the
  `HERDR_DISABLE_SOUND`/`NEXTEST` kill-switches match the reference; the mp3
  path fields parse but are never opened.
- **Terminal bell accounting.** hc's core has no `TerminalBell` message, so
  hc-tui counts BEL bytes inside its VT emulator and forwards them to the
  host in 64-byte chunks. The wire effect is identical to the reference's
  server-counted `ServerMessage::TerminalBell` fanout; the counting point
  moved client-side.
- **Pane-emitted OSC 52 is forwarded by every attached hc-tui.** The
  reference's core detects OSC 52 writes inside a pane and sends
  `ServerMessage::Clipboard` to the foreground client only. hc's wire has
  no clipboard message, so hc-tui takes the write from the pane's own VT
  and re-emits it to the host. With two hc-tui clients on one core, both
  write. Only panes with a cached observer, and popups, are covered.
- **Copy-mode motions and search run client-side.** The reference asks
  its server through `pane.copy-motion`/`pane.copy-search` RPCs and
  streams matches back; hc's wire has neither method, so hc-tui ports
  the reference's own algorithms (`RetainedTextBuffer` word/paragraph
  atoms, literal case-aware search with the same 4096-byte query and
  1024-match limits) over the visible VT text. Cursor targets, match
  spans, count and highlight cells are identical; only the transport
  differs. Popup selection likewise reads the popup's own VT frame
  instead of a server surface snapshot, producing the same copied text.
- **No host clipboard read for the copy search prompt.** In the
  reference, `Ctrl+V`/`Ctrl+Shift+V` inside an open copy search prompt
  (or a focused overlay query) reads the host clipboard and inserts the
  text. hc-tui has no clipboard-read surface, so the key is consumed
  with no insert. Bracketed-paste events do reach the prompt's query
  through `insert_copy_search_text`, exactly like the reference's Paste
  arm; the image-paste key is also consumed inside copy mode rather
  than pasting into the pane.
- **`system` delivery falls back to terminal.** hc-tui has no desktop
  notification integration, so `delivery = "system"` writes the same OSC
  9/99 sequence as `terminal`. `off` still synthesizes (and suppresses
  output), `herdr` renders the card/banner.
- **`[ui.toast.clipboard]` and extra kinds.** The clipboard toast section
  is implemented: a successful nonempty copy shows the `copied to
  clipboard` card at the configured `position` for the reference's fixed
  two seconds, gated by `enabled`. The `UpdateInstalled`/`Custom`
  notification kinds still have no trigger in hc-tui and their keys are
  not parsed. `[ui.toast]` itself matches the reference, including the
  legacy `enabled` mapping and the 3600-second `delay_seconds` cap.
- **`herdr.seen` worker.** The label write and the turn rule are the
  reference's; hc-tui performs them on a dedicated channel worker so a
  failed write retries without touching layout operation results. The wire
  writes are the same `terminal.label` calls.
- **Toast capture timing.** Both sides anchor the same 5/8-second toast
  TTL at delivery, but each parity checkpoint decodes the two owners at
  different instants (the capture loops run one after the other and each
  waits for the pane marker plus host quiet). A live toast therefore
  straddles the pair of capture slots: one frame can hold the card while
  the other has already expired it, or vice versa — a timing artifact, not
  a render difference. The chronology and default profiles consequently
  keep `delivery = "off"` (the reference's default) so every checkpoint is
  deterministic; the card/banner, queue, TTL, suppression and OSC paths
  are covered by the fake-core tests instead.
- **Endpoint config diagnostic merge.** After a Settings save the reference
  pushes `ServerReloadConfig` to its server and merges the endpoint's
  `snapshot.config_diagnostic` into the config toast — identical local and
  endpoint summaries render as `client + endpoint: <summary>`. hc's hello
  has no `server.reload-config` method and no `config_diagnostic` field, so
  hc-tui's reload stays client-local and the toast renders only the local
  `config.toml …; herdr config check` summary. The underlying diagnostics,
  the summary text and the right-aligned yellow banner row are identical;
  the prefix and its extra width are not producible.
- **Integrations section content.** hc advertises no
  `integration.list`/`integration.install` methods, so the reference's
  built-in target list (`pi`, `claude`, … with found/not-found rows and
  install affordances) cannot be produced. hc-tui renders the section's
  reference empty state — `no integration targets available` — and applying
  the row is inert. The `settings-*-integrations` checkpoints therefore
  differ by exactly that section body (measured 209 cells at 80/65 columns,
  211 at 64/40, 1421 at 120/200 — the row count scales with the overlay
  height); every other Settings checkpoint, including the menu-opened path
  at mobile widths, is cell-identical.
- **Navigator footer identity fields.** The "Go to" overlay's selected-row
  footer renders the reference's `detail`/`meta` strings verbatim:
  `workspace / tab / pane_id` and the pane's `cwd`. Two fields carry
  per-run identity that no client-side render logic can unify: hc names
  panes `t<N>` where the reference core names them `w<W>:p<P>`, and each
  parity owner's scratch root is a separate `mkdtemp`, so the `cwd` path
  differs in its random segment (`/tmp/hctui-parity-<seed>/acme-shop`).
  Those cells differ on checkpoints where a pane row (id + path) or a
  workspace row (path) is selected — the two runs' random path segments
  have the same length, so the count varies with how many positions
  happen to share a character between them (twelve and eight at the
  documented capture, eleven and seven at a later one); every other
  navigator checkpoint — each filter, search-without-results, movement
  and close — is cell-identical. The row list, search, filters,
  scrolling, mouse handling and focus acceptance are unaffected.
- **Agent-panel sort default and remembered chrome choices.** Deliberate:
  hc-tui's `[ui] agent_panel_sort` defaults to `priority`, where the
  reference's configured default is `spaces`; an explicit `spaces`
  (or the `workspaces` alias) still selects space order. Like the
  reference, hc-tui persists the manually chosen chrome state —
  `agent_panel_sort`, `sidebar_width`, `sidebar_section_split`,
  `sidebar_collapsed`, `collapsed_groups`, `remote_collapsed_groups` —
  as one JSON file per endpoint under its own state root
  (`$XDG_STATE_HOME/hc-tui/client-shell/`, else
  `~/.local/state/hc-tui/client-shell/`), keyed by the local socket
  path or the remote target+session, written atomically through a temp
  file and rename. A saved choice wins over config at start and a
  config reload keeps it; a missing or malformed file is ignored and a
  failed write is a notice. `collapsed_endpoints` is not persisted —
  the reference does not persist it either. The file lives in hc-tui's
  state root, never herdr's. The parity config copy therefore selects
  herdr's own value (`agent_panel_sort = "spaces"`), which restores the
  reference header label and agent order; with the previous default the
  header said `priority` and the list followed status order.
- **Agent-panel space headers.** Opt-in: with `[ui]
  agent_panel_space_headers = true` and the panel sorted by space, a dim
  row with the space's name heads each run of that space's agents and a
  blank line separates the groups, as the herdr app's grouped agents list
  does. Off by default, so the space order matches the reference, which
  draws no headers; `priority` and filtered agent views stay flat. With
  machines added (`hc machine add`), each machine's spaces get their own
  headers without naming the machine, so a space of the same name on two
  machines heads two groups.
- **Agent-panel space folds.** hc-tui extends the grouped panel: each
  header shows `▾` or `▸`, a left click on its label line (never the blank
  gap above it) folds the space's agents away or brings them back, and the
  fold is remembered per machine across restarts, like the sidebar's
  workspace group collapses (`collapsed_agent_spaces`, plus one list per
  remote machine, in the same preferences file; older files load with
  nothing folded). Agent navigation — previous/next/indexed agent, the
  mobile switcher and the multi-machine walk — onto an agent of a folded
  space unfolds it first, only while the panel shows space headers (with
  them off, or sorted by priority, a saved fold is left as it is). Folding
  never renumbers agents: the agent order still lists every one. The flat
  and priority panels have no headers and ignore folds. Whether the Herdr
  app folds or persists its agent list is not verified.
- **Workers with no tab.** An hc concept that follows the Herdr app's
  agents and peek mods (read as shipped with app 0.1.18; the app itself was
  not driven for this page), under `[ui] nest_worker_terminals`, on by default. A worker — a terminal started from another
  terminal — with no `herdr.space` placement of its own gets no tab and no
  pane. Its agent row is the only place it shows, so a worker that is no
  reporter still gets one. What follows the app:
  - **Nesting.** In the grouped panel, with space headers or without them, a
    worker's row sits under its parent's, to any depth. A child with a
    sibling below draws `├`, the last child `└`, and `│` carries a branch
    past a deeper child, on the row's first line and on its later lines.
  - **Own name.** A worker's row reads as the worker's own name wherever it
    is shown, including the priority panel, where rows stay flat. The name
    takes the `workspace` slot of the configured rows, as the default rows
    have, else the `pane` and terminal-title slots, else `agent`. In the
    `workspace` slot the row's `tab` is empty, since it would be the
    parent's. A name shown in one slot is not repeated in the `agent` slot.
  - **Status.** For a worker with no pane, `done` reads as idle so a helper
    finishing does not mark its parent's tab as finished-unseen, while `error`
    reads as `error` (urgent red, ranking right behind `blocked`). The parent's
    tab and space dots take the most urgent status of the parent and its
    workers. In the priority panel, and in previous/next agent, a row ranks by
    the most urgent status among itself and its workers, at any depth. Whether
    the app's own tab and space dots count a child with no pane is not
    verified.
  - **Popup.** Clicking the row (or reaching it with previous/next agent or
    the mobile switcher) opens the worker in an interactive popup over the
    current tab, without changing focus. Its title bar shows the status
    (the same word the row shows), the name, `from <parent's name>`, or the
    parent's address when it has no name, `↗ keep` and `×`; prefix then
    `Esc` or `Enter` close or keep it from the keyboard.
  - **Keep.** `↗ keep`, and Peek's keep of such a worker, adds a tab in the
    parent's space, promoting a folder space that has no id of its own so
    the space keeps its readable label and holds both tabs. A space that
    already has an id is joined as it is: only the worker is labelled.
    Refused for a worker on another machine than the focused terminal.
    A worker that is no longer a worker when
    `↗ keep` is pressed (its parent left, or another client kept it) is
    refused with a notice.

  A worker whose parent is gone, closed or a popup falls back to its folder
  space as a tab, as without the setting. A finished worker with no
  placement is hidden; the app's tree likewise lists live children only.

  Differences from the app:
  - Nested only when the panel is sorted by space and no agent view filters
    it; `nest_worker_terminals = false` keeps workers as tabs.
  - Keep always uses the parent's space. The app uses the space on screen
    when it is on the worker's machine, and the nearest ancestor's only
    otherwise; the two differ only when the popup is opened from another
    space's tab.
  - A kept worker leaves the tree. The app shows a kept child once, still
    under its parent.
  - Keep is refused when the worker's own machine is not the focused machine
    (#77's machine check), wherever its parent is. A worker whose parent is
    on another machine still falls back to a tab here, where the app nests it.
  - An unnamed worker shows its address when the configured rows contain
    the `workspace` token, as the default rows do; the app tries its own
    template and program name first.
  - A worker whose parent has no agent row shows flat in its space; the app
    builds trees only under listed agents. One parent's workers do not fold.
  - The popup says `blocked` where the app's peek says `needs you`, and
    shows the mapped status: a raw `done` reads `idle` here, where the
    app's peek shows `finished`, and a raw `error` reads `error` in both.
- **Persistent float default for a shell popup.** Deliberate: an hc-tui
  `[[keys.command]]` with `type = "popup"` whose command is a bare
  interactive shell is the tab's persistent float unless the entry says
  `persistent = false`. The reference always runs a one-shot popup. The
  harness pins the audited Alt+F entry to `persistent = false` in the
  **candidate's private config copy only**: herdr treats the unknown key
  as a config diagnostic and draws a toast over row 0.
- **A shown float takes the navigation and lock chords.** Deliberate:
  while a popup is shown, every key except a `[[keys.command]]` popup
  chord goes to its program, including the `previous_tab`/`next_tab`/
  `previous_agent`/`next_agent` bindings and Ctrl+G, and a locked
  keyboard sends its keys to the popup. Plain page keys page the popup's
  own scrollback under the pane rule. The reference routes Ctrl+G and the
  lock before the popup and never pages a popup's scrollback. A worker
  popup (`nest_worker_terminals`) takes the lock and paging rules too, but
  keeps the four navigation bindings and runs its own prefix chord, and its
  popup-command chords reach the worker. Under the lock only the chord's
  exit remains, so the popup can always be closed: prefix then Esc.
- **Parity harness known differences.** The harness excuses exactly three
  things, each by position and content and recorded per checkpoint under
  `known_differences` with the reason: the running version badge (one
  contiguous `vX.Y.Z` run on row 0 where the reference is blank), the
  navigator footer's pane id (a candidate `t<N>` against a reference
  `w<W>:p<P>`, with nothing else on that row differing), and — only on the
  `pane-exit`/`pane-closed` checkpoints — a cursor shape/blink difference
  at an identical position and visibility, because the reference's core
  keeps reporting the closed Alt+P shell's last cursor shape for the
  visible pane. Nothing else is excused, no tolerance is widened and no
  checkpoint is skipped. Both clients also share one fixture directory,
  because the navigator prints the pane's cwd verbatim, and the neutral
  programs pin the host cursor shape in their first paint.
- **In-client update card and restart.** Deliberate hc-tui addition: the reference tells the user to detach and
  run `herdr update`. hc-tui adds the card from `prefix+u`, the header badge and the startup toast: the release notes of
  every newer stable release (cached in `update-check.json`), the official installer run locally with
  `HC_TUI_SKIP_CORE=1` into the running binary's directory, a `--version` check before `done`, and an in-place `exec`
  restart. The modal frame, typography, markdown styling, the shell badges and the `NAVIGATE` status are ported from the
  reference, and so is the managed-install refusal: a mise, Homebrew, Nix, cargo or dev-build binary gets no `↵ update`,
  and `hc-tui --upgrade` refuses with the channel's own command (`mise upgrade --bump github:followcat/hc-tui`;
  `brew upgrade hc-tui` only when the binary is already a Homebrew keg — core and cask have no formula) unless
  `HC_TUI_INSTALL_DIR` is set explicitly. The card is reached through `prefix+u`, the badge and the `● menu` launcher.
  When an update and a pending restart are both known, the restart hint wins: the badge shows `↻v`, not `↑v`, because
  the restart is what blocks the new version.
- **Waiting status overlay.** Deliberate: the reference has no Waiting
  state. hc-tui adds `AgentStatus::Waiting` between Working and Idle in
  display priority — `◌`/`waiting`/peach in every status surface — but
  never as a core word: it overlays a *shown* `Idle` (and, for
  `claude-code`, a shown `Working`) only while probe
  evidence says background work outlives the agent's turn (a `-c` tool
  shell still a descendant of the foreground pid past a ~20 s start
  window, via one `machine.exec` `ps` listing per machine per cycle —
  the same shell pid must appear in two of the terminal's own
  consecutive listings before it counts — and for `claude-code`,
  `file.read` of
  `~/.claude/sessions/<pid>.json` with `status` `shell`, which also
  covers Claude's `working` word while only background tasks run). Cycles
  run ~3 s apart while a candidate, a verdict or a `working` word is live,
  ~10 s once a listing finds nothing. Seen, attention, notifications and raw
  status are untouched; an unseen completion stays `Done` until
  visited. The navigator's `working` filter lists waiting agents too. On
  a core that offers neither `machine.exec` nor `file.read`, or for
  agents with no background work in flight, every rendered cell is
  identical to the reference.
- **`Shift+left-drag` selection bypass in mouse-reporting tiled panes.**
  Deliberate client usability enhancement (`AD-7`): inside a tiled
  mouse-reporting pane's inner rect, pressing the left button with exact
  `Shift` (`Mods::SHIFT`) focuses the pane if unfocused and runs local
  scrollback and cell text selection (through OSC 52, or highlight plus
  `Ctrl+C` when `ui.copy_on_select = false`) while sending zero child
  mouse packets across the press, drag, `any-event` (`1003`) motion, and
  release (even if `Shift` lifts mid-drag, under both cell `1006` and
  pixel `1016` modes). Exact `Mods::SHIFT` preserves `Ctrl+Shift+Left`
  and `Alt+Shift+Left` shortcuts, `Shift+Middle`, `Shift+Right`
  (including `right_click_passthrough_modifiers`), and `Ctrl+Left` for
  the child and host menus. Floating and popup terminals keep existing
  mouse-reporting forwarding (`popup_selection` is unchanged).

## Slice 5 — popups, peek and custom commands

- **`keys.command` `type = "plugin_action"`.** hc advertises no plugin
  runtime and no `plugin.*` methods, so a plugin keybind cannot invoke
  anything. hc-tui shows the reference's unavailable notice ("Plugin
  actions unavailable") with a hc-specific body explaining that hc has no
  plugin runtime, rather than attempting an RPC.
- **Popup terminal input.** Keyboard input is modal like the reference:
  every key — Escape included — forwards to the popup program
  (`popup_input_target`), and the popup closes when its terminal exits
  or is removed, not on a key. Pointer events inside the popup terminal
  forward to a mouse-reporting program; outside clicks are swallowed
  rather than closing the popup, matching the reference's
  `pane_blocked_by_popup` swallow. One-shot popups keep the reference's
  visible-cell selection. Persistent floats deliberately diverge further:
  a non-reporting wheel scrolls the float's scrollback under the pane
  rule, and drag selection uses absolute scrollback rows with edge
  auto-scroll and VT-native copy instead of the reference's visible-cell
  popup selection. This is a client-side float feature, not core behavior.
- **Persistent floats.** Where a `type = "popup"` command is a bare
  interactive shell (the documented `exec "${SHELL:-sh}"` example), or
  `persistent = true` is set, hc-tui deliberately diverges from the
  reference: the float belongs to its tab, Alt+F-style toggling hides
  and shows it, and a tab switch parks it — program alive — instead of
  closing it. It dies with its program or its owning tab/workspace. The
  reference kills any popup on a tab switch; hc-tui keeps that behavior
  only for popup commands that are not interactive shells. Persistent
  float percentage geometry is another deliberate client divergence:
  percentages are shares of the whole host window (so a centered float
  may cover side chrome), while explicit cell counts remain exact.
- **`type = "pane"` zoom.** The reference splits the focused pane
  horizontally and marks the new pane `zoomed` (a full-tab overlay).
  hc-tui performs the same through `Change::Split { vertical: false,
  zoomed: true }` in the layout-document CAS.
- **Peek.** hc has no `terminal.peek` request: the agent-menu Peek item
  opens an observe-only attach on the terminal, drawn as the reference's
  80%×80% floating dialog. Keep performs label → layout CAS →
  `terminal.keep` exactly like `terminal.keep` semantics describe; close
  detaches without writes. Keep is refused with a notice when the peeked
  terminal is on another machine than the focused one.
- **Worker popup.** With `nest_worker_terminals`, a worker's row opens it
  in the same 80%×80% frame, but as an `Active` attach: keys type into
  the worker and it takes the host cursor, and its size claim resizes the
  worker to the popup. Closing — `×`, a click outside, prefix then `Esc`,
  a tab change, the worker finishing or leaving — only detaches: nothing
  is killed or written, and the worker falls back to the core's 200×120
  headless size. One popup shows at a time; opening it parks a persistent
  float and closes a command popup. While it is open the worker counts
  as viewed: `herdr.seen` is written as soon as it is open, under the
  usual conditions for a visible pane, and the completion is acknowledged
  once the popup has painted. A hidden worker never presents a
  finished-unseen `done`, so no row or dot changes when it is read; the
  acknowledgement matters if the worker later gets a tab.
- **Popup row clicks.** Under `[ui] nest_worker_terminals` (on by default);
  with it off, every popup swallows an outside press on an agent row or
  space header, as the reference does (a peek still closes on it). With
  it on, a left press outside any open popup that lands on an agent row
  or an agent space header dismisses the popup (a float parks, a command
  popup closes, a worker popup or peek detaches) and acts on that row or
  header (a header folds or unfolds its space) in the same press. Other
  outside presses keep their behavior.
- **Command-pane unwind.** The reference registers `pane`/`popup`
  command terminals as `overlay_panes` and removes the split, restores
  the previous focus and clears zoom when the command exits. hc-tui
  matches by tracking the created terminal (`Written.created`), marking
  it `rm`-ephemeral, and on exit issuing `Action::Forget` plus a layout
  CAS that drops the node and restores `previous`/clears `zoomed`.
- **Covered-pane sizes under zoom.** The reference resizes only the
  zoomed pane; covered panes keep their pre-zoom geometry for the whole
  overlay. hc-tui replicates this two ways: covered panes retain their
  silent `SizeLease` at the last allocation so they never go observe-only
  (a leaderless attach would reflow to the core's 200×120 headless
  size), and while a layout write is in flight (`pending_actions > 0`)
  no new size claims or allocations are applied — inventory can publish
  the new terminal a frame before the document CAS lands, and letting
  that transient un-zoomed view allocate covered panes resized them to
  split geometry mid-overlay (observed 53×23 → 24×21 → 53×23).
- **Overlay underline flattening.** The reference rebuilds the frame as
  ratatui cells before drawing any overlay, and its `u16_to_modifier`
  conversion drops the extended underline-style bits — curly/squiggly
  underlines beneath a popup, navigator, help, settings or menu render
  as plain `4`. hc-tui strips the same `0xf000` nibble on every overlay
  path; the popup/peek path was missing it until this slice (four cells
  of fixture `curl` text differed at 65 columns).
- **Ephemeral tab naming.** Splitting an unlabeled tab promotes its
  `herdr.tab` label to a random 128-bit hex identity (`opaque_id()`).
  `herdr.tab` is a grouping key *and* the display name for explicit
  labels (e.g. `zulu`), so hc-tui suppresses only the generated
  32-hex-digit form — otherwise the command pane's tab renders its
  identity as a visible name the reference never shows.
- **Herdr-app space and tab names.** Deliberate: hc-tui names an unnamed
  herdr-app space and tab the way the herdr app does, so one layout reads
  the same in both. The space takes the folder its first terminal works in
  now (the foreground process's cwd, else the shell's) rather than the
  folder it was created in. An unnamed tab — an app tab or one opened
  from hc-tui — takes its lead agent's terminal title, activity glyph
  stripped, unless the title is empty, a path, a `user@host`, the
  terminal address or the program's own name. Failing that it shows the
  job in the foreground of its first live terminal by the name it was
  started under (`zsh`, `vim`, `claude`; macOS reports some process
  names as a version), and only with no live job does it keep its
  number. A name someone gave still wins, and spaces outside the
  herdr-app document keep the reference names.
- **Workspaces hc-tui creates follow their terminal.** As the reference
  (`display_name_from_terminals`, `focused_pane_cwd_in_workspace`,
  `resolved_new_workspace_cwd_from_tab`): a workspace whose name nobody
  chose (it kept the suggested label, or was promoted unnamed) takes the
  folder its first terminal works in now, like an unnamed app space; a
  new tab and a new workspace open where the focused terminal works now,
  falling back to its launch folder and the workspace's
  `new_workspace_cwd`. Floats keep their repository-root rule.
- **Terminals of a closed herdr-app tab.** Deliberate: when the app closes
  a tab, its terminals keep `herdr.space`/`herdr.tab` labels that point at
  an app space the document no longer lists them in. A finished one is not
  shown, as in the app; a live one stays reachable as an unnamed tab. The
  app's `tb` + 32-hex tab id is an identity like `opaque_id()` and is
  suppressed the same way. Closing a whole space works the same: a
  finished terminal tagged with an app space id (`sp` + 32 hex) that the
  document no longer lists is not shown, rather than coming back as a
  space named by that raw id. A live one stays reachable.
- **Drain-error isolation.** A dead wire's input-drain failure belongs
  to its terminal, never to the pane's next target: `Pane::want` clears
  a retained `close_error` on retarget, and `Parked`/`Drain`/`Closing`
  carry the served terminal so deferred `RouteClosed`/`WriterFailed`
  reports (which can land frames after the retarget) only surface while
  the pane still targets that terminal — the overlay pane's `exit`
  drain can finish after focus already moved on. The retained VT
  screen still survives a same-terminal reattach.
- **Focus fallback stays in context.** A command-pane exit publishes
  inventory one view before the layout CAS that restores `previous`
  focus. In that transient the dead terminal is missing, the old
  `panes.first()` fallback could focus a different workspace's pane for
  a frame, painting it — and painting acknowledges completions, so a
  background `●` done marker could silently drop to `○` (observed once
  at 65 columns before the fix, instrumented the second time).
  `reconcile_published_view` now falls back inside the dead pane's
  previous `focused_tab_id`, then its workspace, and only then the
  global first pane — matching the reference, whose overlay unwind is
  one synchronous mutation with no transient window.
- **Orphaned wide-grapheme tails.** The reference's ANSI emitter tracks
  the cell-width a position was last emitted with: when a wide grapheme
  is replaced, the covered tail cells are invalidated and re-emitted
  even when the new cell is a plain blank. ratatui's buffer diff only
  force-emits a revealed trailing cell when the previous wide cell had
  a non-default background or blank-visible modifiers, so a plain wide
  grapheme (the fixture's `中` at the popup's left border column) left
  the host cell painted with the popup panel background — a permanent
  one-column stripe on otherwise-empty interior rows at 120 columns.
  At the end of `draw`, `mark_wide_tail_slots` walks the composited
  buffer and marks every cell covered by a multi-cell head with
  `CellDiffOption::Skip`; the option participates in `Cell::eq`, so the
  slot stays suppressed while covered but becomes a real diff once
  revealed. Marking the *final* composite — not the pane's VT cells —
  matters: an early version marked `Wide::SpacerTail` during pane draw,
  and overlay writes (`set_symbol`/`set_style` keep `diff_option`)
  inherited the mark and were suppressed, leaving stale cells where a
  covered pane's tails sat under the help/menu/navigator rows (two
  cells at 80 columns, one at 64/40). `wide_tail_slot_reemits_when_head_narrows`
  covers the reveal.
- **Wide graphemes along popup and shadow edges.** Deliberate
  (`chrome::wide::blank_wide_edges`, ported from backlot at the user's
  request on 2026-11-26): walks left and right edges (and 1-column drop shadow
  edges) before any popup or overlay clear/fill, blanking wide heads that
  straddle into a popup, overlay, or shadow column, blanking revealed tails and
  orphaned `CellDiffOption::Skip` slots to the right, and keeping adjacent
  borders intact instead of skipping or halving multi-cell glyphs.
- **Modal popup depth, elevation, and chrome.** Deliberate: the person
  asked for this on 2026-11-26, and the design and implementation come from
  backlot. Every modal overlay (`help`, `navigator`, `settings`,
  `update_modal`, `dialogs`, `peek`, and ephemeral or persistent `popup`
  floats) and context menu (`menu`) routes through `chrome::popup_frame` and
  `chrome::popup_geometry` instead of `Modifier::DIM`-only dim loops, unpadded
  `panel_bg` boxes, or plain square frames on ephemeral popups, peek, and
  navigator. Backgrounds outside modals and floating terminal popups attenuate
  via `Palette::elevation()` perceptual `dim_bg` blending (`55%` dark / `50%`
  light on RGB themes, `Modifier::DIM` on ANSI/16-color `terminal`), frames
  lift onto an elevated `overlay` surface (`Terminal` popups preserve
  terminal-default VT translucency inside `inner`), rounded `╭╮╰╯` borders pair
  with a 1-cell outer gutter, interior breathing padding (`2/1` on standard
  modals; `0/0` border pad on `BorderJoined` navigator whose body keeps
  horizontal and vertical margins), and a `(1, 1)` 1-cell translucent drop
  shadow. Compact context menus (`PopupChrome::Menu`) use rounded borders,
  `1/0` padding, and drop shadows without full-screen dim or outer gutter. Under
  tight terminal dimensions, geometry shrinks outer gutter (`1 -> 0`) first,
  then interior padding (`2 -> 1 -> 0` H, `1 -> 0` V) before clamping content;
  hit boxes cover gutter plus border while excluding the drop shadow.
  `[ui] popup_backdrop` (`"dim"` default, or `"none"`) and
  `[ui] popup_shadow` (`true` default, or `false`) remain configurable.
