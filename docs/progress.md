# Milestone progress

## M0: Bootstrap (2026-11-04)

- Implemented in `45cc5eb`; supervisor review and the private-data scan passed.
- Added a Rust 2024 workspace with the `hc-tui` binary and `hc-proto` library.
- The CLI provides help, version, and an honest bootstrap message. It opens no
  core connection; the interactive UI is not implemented yet.
- Added CI for formatting, all-target Clippy with denied warnings, and tests.
- Validation: the three checks pass locally; six tests cover the supported
  protocol generation and CLI behavior using temporary XDG directories.
- Bootstrap code passed GitHub CI before its message/author metadata rewrites.
- Open: protocol transport and scratch-core integration arrive in M1. Startup
  performance and live UI behavior have not been measured.

## M1: Protocol client (complete)

- Task 1 (types and wire codecs): hc-proto now carries the typed params and
  results for the methods hc-tui uses, strict JSON-RPC 2.0 envelopes with
  structured `data.kind`/`hint` errors, a hello capability helper, and the
  bounded line and framed codecs over a shared read-ahead buffer. Conformance
  is tested against a pinned, sanitized copy of the OpenRPC schema
  (herdr-core `ec8adcdf`). The wire/envelope layer landed in `39b4247` and
  the typed layer in `bcb9e07`. Validation: the three checks pass locally
  with 59 tests, and supervisor review passed on the combined work.
- Task 2 (endpoint discovery and transport): hc-proto resolves a core's
  endpoint from injected environment values — session rules, `HC_SOCKET`,
  the `socket` config key, XDG runtime/state fallbacks and the socket-path
  length bound — and opens an owned connection: a Unix socket locally or one
  ssh child remotely (`-T`, batch auth, bounded stderr tail, reaped on
  close/drop). Discovery itself never connects or creates state. RPC
  dispatch, attach streams and subscription recovery are still open tasks.
  Validation: supervisor formatting, Clippy and 82 tests passed; ten repeated
  parallel transport runs passed after fixing the test-helper exec race.
- Task 3 (concurrent RPC client): hc-proto's `Client` negotiates `hello`
  over the line codec and switches to framed mode without losing bytes the
  peer coalesced into the same read. Channel-0 calls run concurrently over
  one writer queue, correlated by id — a held call cannot stall others, and
  out-of-order replies still find their waiter. One deadline covers both
  enqueue and reply; a cancelled call removes its pending entry itself
  (no peer activity or later call needed), registration is atomic with the
  final fail-all, and the bounds are 256 in flight and 64 queued frames.
  Either half's death runs one shutdown: pending calls fail, the sibling
  task is aborted and the backend child gets a bounded graceful close;
  malformed control-channel JSON-RPC payloads and null-id replies fail as `Protocol`
  errors while valid notifications and late replies are ignored.
  `hello` capabilities gate each typed call; `rpc.discover` is bounded at
  5s, refines method availability, never blocks calls, and reports honest
  notes for every unusable outcome. `close` takes ownership of the backend
  before its first await so a cancelled close still kills and reaps an ssh
  child; `hello` failures drop the codec halves first (the child sees
  stdin EOF) and keep its exit status and stderr tail without masking a
  genuine protocol answer. Attach streams and subscription recovery
  remain open. Validation: the three checks pass locally with 123 tests
  over scripted fake cores, fault-injected halves, fake-ssh children and
  a scratch Unix socket. Independent supervisor review and all three gates
  passed; ten parallel SSH-client suite repetitions also passed (50 tests).
  CI then exposed a fake-SSH readiness race: the child now publishes its PID
  before its hello reply, so immediate cancellation can still verify reaping.
  Shared script initialization also prevents concurrent forks from inheriting
  open script writers, which caused an intermittent `ETXTBSY` spawn failure.
  GitHub CI passed for the fixture fix in `4756efd`.
- Task 4 (attach streams): `Attach` gives each terminal its own framed
  connection, preserving reply/paint read-ahead and ordered DATA/RESIZE.
  It exposes authoritative terminal facts, observer restrictions, focus/resize/
  display controls and source-tagged automatic replies with negotiated fallback.
  Byte/count bounds and explicit consumed-byte credit keep a stalled stream
  independent of RPC; CLOSE wakes blocked producers and receivers. Opening,
  detach and drop own cancellation-safe cleanup without killing the terminal;
  detach shares one deadline across CLOSE enqueue and acknowledgement.
  Validation: independent formatting, Clippy and 157 tests passed, plus ten
  repetitions of all five attach suites (330 tests). Tests include a genuinely
  stalled peer, event floods and SSH child reaping after stage-synchronized
  cancellation. Subscription recovery and real-core integration remain open.
  GitHub CI passed for `cc8bdfa`.
- Task 5 (subscription and inventory): a dedicated plain subscription keeps
  snapshot/notification read-ahead, validates generation/methods and rejects
  pre-reply or malformed traffic. Terminal errors close the owned transport;
  cancelling a healthy partial read preserves its buffered bytes.
  The pure inventory reducer applies known events atomically, retains unknown
  kinds, detects unfiltered sequence gaps, replaces same-sequence missed
  snapshots and preserves offline inventory. Document-refetch effects are
  exposed without interpreting documents or inferring status.
  Validation: independent formatting, Clippy and 201 tests passed, plus twenty
  four-thread SSH suite repetitions (80 tests) with separate PID/reaping proofs.
  Document/machine refresh, reconnect and real-core integration remain open.
  GitHub CI passed for `1db13c4`.
- Task 6 (recovery watcher): `watch::Watcher` composes `Subscription` and
  `Inventory` into a published `View` (inventory, machines, documents, link
  states, notes) through an actor that owns both connections. Reconnect uses
  per-facility backoff; a lost subscription keeps the offline inventory and a
  dead RPC invalidates its epoch while the subscription epoch survives.
  Document reads stay bounded (`doc_concurrency` globally, one in flight per
  source) and staleness is tagged by rpc epoch plus persistent per-document
  generation, so results from dead conns, superseded requests and
  removed-then-returned machine aliases can never install. Feature flags
  re-probe once per fresh hello and `events.subscribe` falls back to
  `terminal.list` statically. `changed_since` cursors lose no publish;
  `close`/`stop`/`Drop` abort openers, fetches and owned children —
  including a `close` future cancelled mid-flight.
  Validation: independent formatting, Clippy and 221 tests passed; 20 watcher tests cover
  snapshot, events, heartbeat, missed, ordering, staleness, fairness,
  capability recovery, held/cancelled opens and static mode over duplex
  fakes, plus twenty four-thread repetitions (400 tests). Real-core integration
  remains the next task.
  GitHub CI passed for `8c340a0`.
- Task 7 (real-core integration): `tests/integration.rs` is an opt-in
  suite gated on `HC_TUI_TEST_CORE` — missing binary fails the explicit
  run, ordinary `cargo test` never touches a real `hc`. Each test owns a
  `ScratchCore`: random `hctui-test-*` session, cleared inherited `HC_*`,
  temporary XDG/HOME roots, pre-seeded `host-a`, foreground `serve`, and
  `server stop` verified by `stopped:true` — unclean exits are recovered
  by an adopting replacement serve before bounded reaping; the root is
  kept on verified teardown failure. Coverage: hello/discovery,
  subscribe-before-run, run/read/attach paint+input/kill events, watcher
  reconnect with a new epoch and a doc refetch proven by an on-disk
  v1→v2 swap, plus a pid-disappears teardown regression for detached
  holders. `fixture.finish()` lets a successful test fail explicitly on
  teardown failure while panic paths preserve evidence without panicking.
  `tools/build-test-core.sh` fetches the pinned core ec8adcdf, Ghostty
  1e5cdb86 and Zig 0.16.0 (sha256-verified) into `target/` with pin-stamped
  caches, `--locked` and bounded curl retries; `docs/integration.md`
  documents pins and isolation; CI runs the suite.
  Validation: independent formatting, Clippy and 221 default tests passed
  (four real tests explicitly ignored). Real integration passed against the
  pinned build and a separately preserved compatibility build, including
  forty repeated checks; the clean helper build passed all four real tests.
  Explicit missing-binary runs failed as required.
  GitHub checks and real-core integration CI passed for `a77fe51`; M1 complete.

## M2: Read-only terminal UI (exact parity not accepted)

- Replaced the earlier provisional sidebar with directly attributed ports
  of herdr 0.9.5-followcat `d00953e0` thin-client chrome, sidebar, config,
  navigation, key leases and input parsing. The old word/source badge
  presentation is removed. Herdr configuration is read without migration.
- Added the event-driven UI, one active attached VT, searchable help,
  workspace switching, sidebar mouse interaction, history scrolling,
  host capabilities/cursor policy, titles, tab status, resize and explicit
  size control. Source status presentation is adapted from authoritative
  core records, with local acknowledgement/chronology caches.
- Input waits for complete initial mode restoration, retains FIFO order
  with viewer controls, and stays bound to terminal incarnation and attach
  generation. Healthy switched routes retain real key releases; graceful
  detach drains delivered keys, then focus, DATA fence and CLOSE. Ambiguous
  disconnected batches are rejected visibly as a whole.
- Added the owned-session native PTY parity harness and immutable neutral
  reference input captures. Full default-config coverage has 32 checkpoints
  at each of 80x24, 120x40 and 200x50; five additional configuration profiles
  cover drawn cursors, literal tab status, conflicting direct/prefix keys,
  datetime sanitization and custom window titles. Input coverage includes
  390 actual child-byte cases plus post-detach releases/focus.
- Independent Claude and separate read-only Codex reviews identified
  correctness, parity and fixture-safety issues. Fixes include fragmented
  paint/input gating, incarnation checks, control/input ordering, global
  forwarded-key replacement, native functional-key classification and
  disabling sound/automatic commands in scratch fixtures.
- Implementation: `f96a7f1`; owned-session harness: `b68ff0a`.
  Validation: formatting, all-target Clippy with denied warnings, 477
  default Rust tests (four real-core tests opt-in), four explicit real-core
  integration tests and six harness safety checks pass. Native parity is
  96/96 default-config checkpoints and 160/160 configuration checkpoints,
  with zero cell/mode differences; only the precise default-title hostname
  adaptation is recorded. All 390 paired input cases and 14 detach-tail
  comparisons pass. Raw mode and host modes restore; owned fixtures clean up.
- Real local and loopback SSH checks pass shell input, switching, core
  crash/restart, visible offline state, retained paint, recovered input and
  detach without killing programs. Ten warm debug-client starts reached
  useful paint at p50 91 ms / p95 143 ms, all below 200 ms. Default idle
  samples used 0–0.3% client CPU over ten seconds; these are local fixtures,
  not a promise about remote network latency or a release build.
- Joint review did not accept indistinguishable parity: ordinary Git rows,
  routine switch-time first-paint appearance and narrow native evidence
  required follow-up. See [parity](parity.md) for exact tested-core
  limitations and the [runtime](runtime.md) and
  [harness](../scripts/parity/README.md) for usage.
  M3 layout/shared documents/full bindings and M4/M5 actions/copy features
  remain outside this implementation. No release is published.


## M2.1: Joint-review remediation

- `ee8346e` tightens intended-state readiness and native host mode/cursor
  restoration, and restricts unordered detach releases to source-derived,
  position-preserving fixture segments. Ordinary input expectations are
  unchanged. Strict120x40 and390paired input cases pass.
- `4d1b124` adds source mobile menu presentation and suspended-Help lifecycle,
  including inventory-removal focus recovery.
  Native results:52/52 checks at65/64/40 columns,96/96 at the three desktop
  sizes, plus32/32 in a host ModifyOtherKeys1 profile. Requested statuses,
  highlight and mode transitions match; native host/cursor restoration passes.
- The local-only Git fixture verifies real ↑2 ↓1 divergence, linked common
  Git directory and an unlabelled src terminal. Source-visible branch/counts
  and repo-root label are required before capture. The pinned core scenario
  records66 raw differences, passed:false, exit2 and pending-core-fact.
  No expected differences are promoted to passes or hidden by region masks.
  M2.2 adopts C3 only after Claude approval; this does not accept M2 as exact.
- Final native candidate passes180checkpoints,390paired input cases and14
  position-preserving detach-tail checks. Each slice has an independent
  read-only review; addressed findings cover stale resize/selection/readiness,
  suspended Help and stale focus after inventory removal. Full gates pass479
  default Rust tests (four integration tests opt-in), two native decoder tests
  and nine harness checks. Expected input bytes were not regenerated.
- M2.1 stops for review after normal push/green CI. M2.2 requires Claude's C3
  approval; M3 remains gated. No core extension was accessed or adopted here.


## M3a: Shared structure and layout — accepted with M3a.1 follow-up

- Added the read-only herdr-app reader with label/cwd fallback, attributed
  pinned BSP layout, and shared schema-1 hc-tui documents. Versioned writes
  preserve opaque fields, merge explicit CAS conflicts, fence stale topology
  and core identity, and coordinate concurrent fallback-group adoption.
- Implemented layout/tab navigation, focus/swap/cycle/last pane, zoom/resize,
  tab/seam dragging, Ctrl+G lock and the matching default/configured bindings.
  M3a includes new tab, both split axes, close and rename with source dialogs.
  Creation labels support herdr-app adoption; close rechecks incarnation and
  membership before kill. Kill/write remain separate calls; ambiguous or
  partial failures are visible and mutations are not blindly replayed.
- Current-tab VTs remain attached plus 32 off-tab LRU VTs. As explicitly
  corrected by the user, geometrically visible panes hold silent size leases;
  they send no human input, focus or automatic replies. Off-tab LRU entries
  stay strictly observe-only. Retained VTs preserve live appearance through
  switching and resize paint. New targets open at their actual allocation;
  viewer size requests are not coalesced against another viewer's grid.
- Native M3a evidence: 196/196 default and 220/220 configured checkpoints at
  80x24, 120x40, 200x50, 65x24, 64x24 and 40x24, plus 36/36 with only the
  previous-tab move binding configured. All available-fact cells/styles,
  cursor and host modes match. Actual PTY grids and exact input gates pass.
  Two real clients commit both concurrent rename intentions and converge;
  fake-core tests force CAS conflicts. Idle one-shot cursor/palette return
  passes without fresh program output; unit tests also inspect OSC 12.
- Final-candidate M2 regression passes 148 six-size checkpoints plus 32 in
  the host ModifyOtherKeys1 profile. All 390 paired immutable input cases
  and 14 positioned detach tails pass. Host modes/termios restore, owned
  scratch fixtures clean up, and the original config remains unchanged.
  The default hostname adaptation remains explicit. The repository fixture
  still records 66 raw differences, exit 2 and pending-core-fact, never a pass.
- Every code slice had an independent read-only review and full gates.
  Final local validation passes 575 default Rust tests, four explicit real-core
  tests, two decoder tests and 14 harness safety tests; four integration tests
  and one manual BSP profile remain opt-in in the default suite. Commits:
  c3f2520, 05c52c1, ed04aaf, d7d0b87, 6171b7a, 74d1ac8 and 607c4c3.
  CI 42085503012 is green for the final code commit 607c4c3.
- M3a stops for joint review. Exact M2 is still not accepted: hostname,
  Git/worktree facts, quiet release and chronology await reviewed C3 facts.
  C3 will not supply first-paint appearance; first attach, reconnect and
  eviction remain limitations. Acknowledgement is client-local with the
  documented older-stream stall race. Settings/reload actions and remaining
  M3 work are not completed by this slice. Custom commands, notifications
  and other M4 actions remain deferred. No M4 work or release is started.


## M3a.1: Configuration and passive size recovery — ready for review

- M3a is accepted. Added live reload through Ctrl+B then Shift+R and the
  mobile menu: bindings, theme and allocated geometry update together.
  Malformed sections keep their current values while valid siblings apply;
  read/parse failures retain the configuration and show a source diagnostic.
  Manual sidebar width and agent sorting survive reload.
- Settings now shows the transient notice “Settings isn't available in
  hc-tui yet” from its binding and mobile menu. The overlay remains M4;
  its native differences are retained as pending-feature, never parity passes.
- Size-holder recovery now uses passive resumed attaches. An owned proxy
  cuts desktop transports while a separate phone-size viewer stays active.
  Successful concurrent live replies and fresh observer output are required:
  the phone retains size, detaching restores the passive desktop size, and
  an actual desktop allocation change can reclaim it. Fresh tab entry and
  focus remain real activity. No mismatch-driven reclaim loop is introduced.
- Native layout/reload checks pass 250/250 default and 274/274 configured
  checkpoints across 80x24, 120x40, 200x50, 65x24, 64x24 and 40x24, plus
  44/44 for a previous-move-only profile. Both reload rounds apply new prefixes,
  Help bindings, themes and width on both clients; mobile reload is exercised
  at 64/40 columns. All 17 Settings notice checks preserve their pending-feature
  classification. M2 regression passes 180/180; paired immutable input cases
  pass 390/390 and positioned detach tails pass 14/14.
- The native decoder additionally compares emitted host cursor-color overrides
  and tests OSC12/set/reset. Cached-switch captures have no such override on
  either side; retained program OSC12 remains unit-only evidence. Position,
  visibility, shape, blink, cells and indexed palette checks remain native.
- Documented hc's latest-activity policy versus herdr's direct-attach lock.
  Canonical terminal IDs are not recycled within preserved core state; names
  can be reassigned. A move after validation can still race kill. Displayed
  membership authorizes explicit close; no adoption gate was added.
- Independent reviews addressed successful-versus-attempted recovery evidence,
  manual agent sort, valid TOML formatting and DEL escaping in the scratch
  rewrite. Exact local gates pass 581 Rust tests, four explicit real-core tests,
  three decoder tests and 21 harness safety tests. Owned cleanup, host/termios
  restoration, original-config hashes and leak scans pass. Expected input bytes
  are unchanged. Commits: 53ba001 and 86378fa; their CI runs are green.
- M3a.1 stops for review. Settings overlay and other M4 actions remain deferred;
  no M2.2/C3 adoption, M4 implementation or release was started. First-attach,
  reconnect/eviction appearance and acknowledgement-fence limitations remain.


## M2.2: C3 facts — ready for review

- Adopted typed repository/activity snapshots, complete replacement events,
  atomic status/activity and explicit nullable resets. Malformed complete facts
  leave records and sequence unchanged. Origin clocks retain core/epoch/scope/
  revision; lifetime-only resets baseline acknowledgement without advancing order.
  Chronology and completion inference remain M3b.
- Verified and pinned the published `hc 0.1.17-followcat.8` archive and binary;
  no core build or source mutation. Title and tab status use qualified OS hostname
  facts. Git projection uses authoritative roots/labels, opaque checkout identities
  and checked nullable counts. Ordinary linked checkouts keep herdr's independent
  rows; Git linkage does not establish Herdr-managed group membership.
- Native six-size M2 passes 154 checkpoints, MOK 33, repository 18 and explicit
  hostname status/title 33. Layout/reload passes 256 default, 280 configured and 45
  previous-only checkpoints. These include complete restored frames; all 13 layout
  runs prove two-client convergence. All 17 Settings notice checks remain
  pending-feature, never actual Settings overlay passes.
- Missing Git, nonexecutable Git and detached HEAD match at 120x40. Promisor true,
  false and empty each retain five raw count-cell differences, passed:false/exit1:
  core omits counts by policy while herdr computes 2/1. Full-frame known/unknown
  source controls explain the difference without masks; these are not passes.
- All 390 paired input cases and 14 positioned tails match. Four opt-in integration
  tests pass on `.8`. Native ownership verifies exact negotiated kind7 release
  bytes, child delivery without stealing phone 40x20, passive recovery, fresh
  observer output, phone-detach fallback and real allocation reclamation.
- Native findings fixed automatic visual grouping of ordinary linked checkouts
  (b5b5c94) and the Settings capture's obsolete comparison argument (abe69c6).
  Both have independent review, full gates, clean leak scans, normal pushes and
  green CI. Gates pass 607 default Rust tests, 3 decoder tests and 24 Python safety
  tests; five Rust tests remain opt-in/ignored in the default suite. Input fixtures
  and original configuration are unchanged; all owned native resources clean up.
  The disk guard kept measured free space above the 12 GiB floor.
- M2.2 stops for review. Managed Herdr worktree-group membership is not supplied
  by C3 and is not guessed; that presentation remains unproven. Appearance on
  first attach/reconnect/eviction and the acknowledgement consumption-fence race
  remain documented. M3b, Settings overlay and other M4 work are not started.

## M3b: Authoritative completion and attention (2026-11-06)

- C3 per-record completion markers now drive Done; initial idle/done is
  readiness. Client-local acknowledgement retains the focused fresh-paint
  gate and baselines origin/epoch/scope or incarnation changes. Turns,
  timestamps and observed transitions cannot manufacture completions.
- Priority recency preserves state/completion ordinal order within each
  activity domain. Incomparable domains merge local receipt order with
  deterministic ties; raw counters are never global across machines.
- `quiet_human_release: null` now uses DATA fallback. Managed worktree
  groups are explicitly `pending-feature` for M4 with shared membership.
- Native chronology matches all six sizes (114 checkpoints) plus a WezTerm
  profile (19), including another-tab attention, acknowledgement on visit,
  actual core epoch restart with retained markers and subsequent completion.
  M2/M2.2/M3a regressions, 390 paired input cases, 14 positioned tails,
  four `.8` integrations and full local gates pass. Promisor policy differences
  and Settings remain explicit exclusions; no expected bytes are changed.
- Independent reviews, leak scans and CI gate the changes. The stalled-output
  fence gap, first attach/reconnect/eviction appearance, native program OSC12,
  reporter labels and remaining M4 actions stay deferred. Pause for review;
  M4 is not started.

## Shared remote attach connection (fix branch `fix/shared-attach-conn`, unpushed)

- A remote endpoint's attaches now multiplex onto one framed `hc connect`:
  `AttachConn` is a lazy single-flight registry — the first open connects,
  concurrent opens share one transport and one `hello`, the first open
  after a death rebuilds once, and the last attach's end closes it. The
  shared reader routes through a channel table (held slots for pre-install
  frames, dead slots for late ones); the writer keeps control frames and
  owed credit first and serves stream input fairly across channels.
- Detach and drop close only their own channel — a synchronous CLOSE from
  `Drop` prevents a leaked viewer on the shared connection — and a
  cancelled open's late attach reply still gets its channel CLOSED.
  Per-channel violations (credit overflow, malformed stream data) end
  only that attach; a dead transport or channel-0 violation ends every
  attach through the existing error path.
- Local Unix sockets keep `Attach::connect`; watch and RPC streams keep
  their own connections; every connection to a target still shares the
  one ControlMaster login.
- Gates: formatting, all-target Clippy and the full test suite pass,
  including new fake-core shared-connection suites and a fake-ssh proof
  that two opens spawn one child and one `hello`. The real-core
  integration suite gained a two-attaches-one-connection case.

## M6: Release tooling and install path (2026-11-09)

- Release targets: `x86_64-unknown-linux-musl` and
  `aarch64-unknown-linux-musl` (static, Zig cross-builds libghostty-vt
  for the Cargo target) plus `aarch64-apple-darwin` and
  `x86_64-apple-darwin`. Portability fixes: `libc` names no
  TIOC*WINSZ/TIOCSCTTY constants on Apple targets — the fixed Darwin
  values are supplied where needed and the PTY smoke fixture uses
  `openpty`/`login_tty`; the deprecated `libc::time_t` alias is an
  explicit `i64` now.
- CI grows a macOS job (build all targets, `cargo test`,
  `scripts/test-install.sh` for the shasum fallback), and
  `.github/workflows/release.yml` builds all four targets on a `v*` tag,
  packages `hc-tui-<version>-<target>.tar.gz` (binary + LICENSE + NOTICE
  + short README), writes `sha256sums.txt`, and opens a **draft** GitHub
  release — publishing stays manual.
- `scripts/install.sh` (POSIX): platform detection with a clear
  unsupported message, latest release or `HC_TUI_VERSION`, sha256
  verification that installs nothing on mismatch, atomic install into
  `${HC_TUI_INSTALL_DIR:-$HOME/.local/bin}`, PATH and `hc` reminders.
  `scripts/test-install.sh` covers it offline — file:// fixtures and
  stubbed `uname`/`curl`; it also runs in CI on both Linux and macOS.
- Verified locally: the x86_64 musl build is `static-pie linked` (ldd
  agrees), `--version`/`--help` run, and a packaged archive installs
  through the real script path. The aarch64 musl build is checked on
  CI's `ubuntu-24.04-arm` runner — native, after `zig cc` as linker
  proved incompatible with rustc's `-Wl,--fix-cortex-a53-843419`
  erratum flag. Both Apple targets are exercised by CI only.
- Docs: README leads with Install; new `docs/install.md`,
  `docs/remote.md` and `docs/troubleshooting.md`. The first tag/release
  publication is pending — the user decides when it goes out.

## v0.1.1: one-command install and start (branch feat/one-command)

- `hc-tui` starts a local core itself when the resolved socket answers
  nothing (missing or refused), once per run, after terminal setup and
  without blocking the UI. It never starts one for `--remote` or a set
  `HC_SOCKET`; the watcher reconnect picks the new core up. Failures
  show a notice: `hc isn't installed` with the official install
  command, or `Core start failed` with the first error line.
- `scripts/install.sh` now runs the official `hc` installer when no
  `hc` is found on `PATH`, in the install dir or in `~/.local/bin`.
  `HC_TUI_SKIP_CORE=1` skips it; a failed core install warns and keeps
  hc-tui.
- `.github/workflows/pages.yml` publishes `scripts/install.sh` from a
  published release tag to Pages, with a minimal index; the short URL
  is not documented until a release ships.
- Gates: formatting, all-target Clippy, the full suite (8 `core_start`
  unit tests, 6 PTY tests driving a fake `hc`), 28 offline installer
  tests and parsed workflow YAML all pass. On an owned scratch session
  a core started by hc-tui (`hc 0.1.18-followcat.1`, `serve` pid
  1013562) still answered `hc server status` after detach and was
  stopped with `{"stopped":true}`.

## Hidden panes keep their size (branch fix/keep-hidden-size)

- A pane's silent size lease now lasts as long as its observer stays
  cached (user decision, 2026-11-09), so switching away and back no
  longer resizes the program. Peek panes stay strictly observe.
- Gates: formatting, all-target Clippy and the full suite (855 passed,
  7 ignored). On an owned scratch session, 30 switches between three
  stand-in agents painted no intermediate screen, and each agent was
  resized at most twice in the whole run.
- An inline stand-in with a footer shows the layout side of this. The
  build from before the lease fix gave two of the three an 80x24 size on
  about 17 of 30 switches, and one was left with blank rows under its
  footer. With this build they were only ever given the pane's size
  after the first attach, and no blank rows remained.

## macOS: detach in a PTY (known issue, 2026-11-09)

- On macOS the six `autostart` PTY tests time out: after `Ctrl+B q`
  hc-tui is still running. A stack sample on the CI runner shows the
  main loop and the input thread idle in `kevent` and `poll`, so it
  isn't stuck on the way out. The cause isn't known, and no real macOS
  terminal has been checked. The input code is the same in v0.1.0.
- Those tests are ignored on macOS for v0.1.1 (user decision). The
  issue is listed in `docs/troubleshooting.md` and the release notes.
- Commit `be10620` blames a full PTY buffer. That guess was wrong:
  draining the PTY didn't change the result. The draining stays, since
  a test shouldn't leave the child blocked on output.

## Programs can copy through hc-tui (branch fix/forward-osc52)

- A program's OSC 52 write used to stop at the pane's VT. Codex selects
  with the mouse and copies this way, so it reported a copy while the
  clipboard stayed as it was. hc-tui now takes the write from the VT,
  through the same library hook the reference uses, and re-emits it to
  the host.
- Each copy is written once: observers and popups count, the focused
  pane's input wire doesn't, since it carries the same bytes. Writes
  inside a paint are dropped.
- Gates: formatting, all-target Clippy, the full suite (858 passed, 7
  ignored) and 29 installer tests. On an owned scratch session, three
  copies from two stand-in agents, with switches between them, reached
  the outer terminal once each. The build before this change wrote none.

## Clipboard image paste on remote endpoints (branch feat/image-paste)

- `Ctrl+V` now reads the local clipboard image and uploads it to the
  program's machine with `terminal.put`, then pastes the returned path
  into the pane through the normal paste path. It applies on
  `--remote`, on hc-tui itself running over SSH, and on a focused
  terminal on another machine (`machine/tN`) — matching the reference's
  `endpoint_accepts_local_images`. On a plain local endpoint `Ctrl+V`
  still reaches the program unchanged, and `Ctrl+Shift+V` stays text
  paste everywhere.
- The other two reference triggers come along: an empty bracketed paste
  (a terminal's image-only `Ctrl+Shift+V`) and a paste holding one
  absolute image path (a file drop, including quoted and escaped
  forms). On Linux the read tries WSL PowerShell, `wl-paste` under
  Wayland and `xclip` under X11 in the reference's MIME order; each
  tool is killed after about two seconds and a missing tool counts as
  no image. macOS uses `osascript`. Payloads over the 8 MB
  `terminal.put` limit are consumed with a notice and never reach the
  wire. A key release for a consumed press is suppressed on hosts that
  report releases, and the suppress set only grows on those hosts.
- Gates: formatting, all-target Clippy, the full suite (890 passed, 8
  ignored) and 29 installer tests. The parity vectors replayed all 390
  input cases on reference and candidate with zero failures, and the
  80x24 run matched on every checkpoint except the documented navigator
  footer-identity cells. On an owned scratch session with a fake `ssh`
  running `hc connect` locally and a fake `wl-paste` serving a PNG, the
  ignored end-to-end test uploaded through the real `terminal.put` and
  the pasted path landed in the program's stdin.

## PgUp and PgDown page panes (branch fix/page-keys)

- Plain `PageUp` and `PageDown` reached the program as `ESC [ 5 ~` and
  `ESC [ 6 ~` and never moved the pane's own scrollback. The reference
  pages its scrollback by one pane height for those keys in a normal
  pane: main screen, no mouse reporting, and not a bare application
  cursor program without bracketed paste.
- hc-tui now applies the same rule per key event at the pane route.
  Presses and repeats page the displayed pane's scrollback by its own
  height, their releases stay swallowed, and every other case falls
  through to encode and forward. The scroll lands on whatever surface
  holds the screen, so a fresh-painted observer during reattach pages
  too. A key the program receives still jumps the view back to the
  bottom. Popup terminals are unchanged: their programs get every key.
- Gates: formatting, all-target Clippy, the full suite (867 passed, 7
  ignored), 29 installer tests, all 13 reference vectors including 14
  new page-key cases captured from the pinned binary, and the 80x24
  native parity run (only the documented navigator identity cells
  differ). On an owned scratch session both clients paged the same
  scrollback region while the fixture program received nothing.
## Input drain budget no longer ends the client (branch fix/input-drain)

- hc-tui could exit with `error: Input drain limit exceeded; an older
  route was closed`. The pane keeps at most eight in-flight route
  drains; when a burst of parked-route closes pushed a ninth, the
  oldest drain was dropped and the pane latched `close_error`. That
  field doubles as the "Input drain failed" notice and the failure the
  client reports at exit, so a routine budget eviction became a fatal
  process exit. The burst is easy to reach: held keys pin every visited
  wire, and detach (or losing outer-terminal focus, which releases all
  forwarded leases) starts one drain per parked route back to back.
- The eviction now records a sibling `dropped_drain` notice instead.
  The pane still shows "Input drain failed" because queued input can be
  lost, but `close_failure` never sees it, so the client keeps running
  and exits cleanly. The route itself was already retiring, which is
  the reference behavior at the same point: herdr revokes the congested
  connection and recovers through the normal lifecycle, it never fails
  the client. Reproduced end to end through `--remote` on an owned
  scratch core with ten one-tab terminals and held F-keys; the binary
  built before image paste fails identically, so this is not an
  image-paste regression.
- Gates: formatting, all-target Clippy and the full suite. The pane
  test `many_parked_routes_at_detach_evict_a_drain_without_failing`
  fails before the fix, and the new ignored end-to-end
  `input_drain_e2e` drives the real `hc-tui --remote` through a fake
  `ssh` and exits with the error before the fix. The 80x24 parity run
  matched on every checkpoint except the documented navigator
  footer-identity cells, and the installer and reference-vector gates
  are unchanged.
## Keyboard copy mode and popup selection (branch feat/copy-mode)

- `Ctrl+B [` (`keys.copy_mode`) opens herdr's copy mode on the focused
  pane: the copy cursor walks the visible screen and scrollback, `v`/`V`
  start character/line selections, `y`/`Enter` copy through OSC 52 and
  show the `copied to clipboard` card, and `Esc`/`q` unwind in the
  reference's phases. Motions, word/paragraph atoms, `0 ^ $ g G`,
  half/full paging and the `/` `?` `n` `N` literal search all run the
  reference's own algorithms locally. hc has no `pane.copy-motion` or
  `pane.copy-search` RPC, so the transport moved client-side while the
  results and paints stay identical (docs/parity.md).
- Mouse selection inside a popup terminal is ported too: drags select
  over the popup's visible VT frame, report-tracking popup programs get
  the events forwarded through the shared gesture continuation, and the
  copied text rides the same OSC 52 path.
- The copy-feedback card (`[ui.toast.clipboard]`) is implemented with
  the reference's two-second lifetime and BottomCenter default.
- Gates: formatting, all-target Clippy and the full suite, the 29
  installer tests, all 13 reference vectors, and the parity harness at
  80x24 and 40x24. Every copy-mode, popup-selection and toast
  checkpoint matches cell for cell (only the documented navigator
  footer-identity cells differ). On an owned scratch core, visual and
  linewise yanks emitted the expected OSC 52 payloads (`line`, two
  numbered fixture rows), copy-mode keys reached the pane program zero
  times, and pane input resumed after exit.

## CI: cache the Ghostty zig-pkg download (branch ci/zig-deps)

- Every job that builds `hc-vt` (`checks`, `macos`, `integration` in
  ci.yml and the release matrix) now restores
  `vendor/ghostty/zig-pkg` through the composite action
  `.github/actions/zig-deps`, keyed on the Ghostty zon files,
  tools/install-zig.sh and tools/fetch-zig-deps.sh. On a miss,
  `tools/fetch-zig-deps.sh` runs a real `zig build` with the same `-D`
  flags as crates/hc-vt/build.rs (prefix and local cache in temp), so
  the lazy dependencies the build requests while build.zig runs are
  fetched too (about 33 MB; `zig build --fetch=needed` covers only the
  eager set and leaves a partial cache). Up to 5 attempts, a
  per-attempt timeout and linear backoff; on success it logs the
  package count and size. The directory is saved right after the
  fetch, before the build can fail for other reasons.
  tools/build-test-core.sh warms the inner tree the same way before
  its cargo build.
- A populated zig-pkg alone builds offline: `zig build -Demit-lib-vt
  -Doptimize=ReleaseFast -Dcpu=baseline` succeeded under `unshare -rn`
  with an empty global cache and a fresh `--cache-dir` for the native,
  x86_64-linux-musl, aarch64-linux-musl, x86_64-macos and aarch64-macos
  targets, so no global-cache caching was needed. No proxy, no secrets.
- Every job also got a `timeout-minutes` (up to 120 for a cold macOS
  build). tools/test-fetch-zig-deps.sh exercises the retry loop against
  stub zig binaries (flaky-then-ok, always failing, hung past the
  timeout) and parses the workflow YAML; it runs in the checks job.
- Gates: `cargo fmt --check`, `sh scripts/test-install.sh` and
  `sh tools/test-fetch-zig-deps.sh` under the heavy-lock; no crates/
  files were touched, so clippy and cargo test were not required.

## Atomic frames end cursor flicker (branch fix/flicker)

- The frame writer was split: ratatui flushed changed cells inside a
  synchronized-output block, then cursor position, visibility and shape
  went out in separate writes after the block ended. Terminals and IMEs
  could show the cursor at intermediate positions, which read as
  flicker and a flashing cursor. Wakeups also drew unconditionally, so
  identical frames still emitted empty synchronized blocks.
- `AnsiBackend` now buffers each frame and emits one write: sync
  begin, cursor hide, OSC 8 reset, an optional `2J` for deferred
  clears, changed cells, the final cursor position, a deduplicated
  DECSCUSR shape change and cursor visibility, sync end, then the
  non-Windows IME anchor repeat. `clear`/`clear_region(All)` arm a
  pending clear carried inside the next block instead of writing a
  bare `2J`. Frames whose diff and cursor state are unchanged emit no
  bytes, and the scheduler unarms instead of stamping a phantom draw
  so fresh dirt is not delayed. Cursor resolution (clamp, visible
  memory, hidden anchor, bottom-right default, shape map) matches the
  reference `resolve_host_cursor_state`.
- Recorded pty streams against owned scratch sessions show redraw and
  typing byte-identical to the reference (same synchronized block
  count, same inside/outside cursor counters, same totals) and zero
  bytes on idle and on no-op switches where older builds emitted
  redundant empty blocks. Keystroke-to-echo latency matches the
  reference locally; `--remote` adds about one hop of latency inherent
  to the topology.
- Gates: formatting, all-target Clippy and the full suite pass; the
  29 installer tests pass; all 13 reference vectors pass; the parity
  harness at 80x24 matches cell for cell except the documented
  navigator footer-identity cells (8 and 12 cell exceptions).

## Paste matrix: copy and paste across tabs, workspaces, machines and agents (branch test/paste-matrix)

- Two ignored e2e tests drive a real `hc-tui` in a PTY against owned
  scratch cores with a file-backed clipboard stub: `paste_matrix_e2e`
  covers the local endpoint (22 cells) and `paste_matrix_remote_e2e`
  covers `--remote host-a`, `--remote host-b` through a hostname-routed
  stub `ssh`, and a `machine/tN` pane added through a via-command on a
  second scratch core. Fake agents stand in for a shell, Claude Code,
  Codex, Devin and OpenCode (bracketed paste on or off, kitty `>1u` for
  the Claude fake) and record their exact input bytes to files.
- Every cell passes: text (simple, multiline, CJK, 64 KiB), copy from
  external paste, mouse selection, copy-mode `y` and popup selection,
  paste into same/split/other-tab/other-workspace/machine panes and the
  Alt+F popup, the reported select-then-switch-tab bug (not a bug:
  selection copies at release and paste follows focus), PNG/JPEG and
  file-manager image copies through the remote Ctrl+V bridge, and
  pastes immediately after Alt+arrow and Alt+F.
- Two real herdr-parity bugs were fixed. Popup selection indexed the
  VT frame's cell array by the clipped surface width instead of the
  frame width, garbling copies whenever the popup surface was narrower
  than its terminal. And host paste into an open popup bypassed
  bracketed-paste encoding entirely (`input_encoded` instead of a
  semantic paste), so a multiline paste into a `?2004` popup program
  would have fired line by line.
- One documented difference kept: hc-tui's ghostty paste encoder
  rewrites `\n` to `\r` only in the unwrapped case where herdr passes
  `\n` verbatim; canonical programs see identical input.
- Gates: fmt, all-target clippy, the full suite, the 29 installer
  tests, parity vectors and the 80x24 parity run (navigator footer
  exceptions only).
- `real_agent_smoke_e2e` (ignored, `HC_TUI_REAL_AGENTS=1`) pastes into
  the real Claude Code, Codex, Devin and OpenCode without submitting.
  All four show pasted text in their input; over a remote endpoint
  Claude Code turns the uploaded image path into an image chip.

## Image paste over remote: file copies and visible misses (branch fix/remote-image-paste)

- The Linux clipboard read gained a file-list pass after the image
  MIMES: `x-special/gnome-copied-files`, `text/uri-list` and
  `text/plain` are read through the same `wl-paste`/`xclip` pair, and
  `clipdrop::image_paths_from_clipboard_text` resolves `file://` URIs
  (percent-decoded, local or `localhost` authority only) plus a single
  bare absolute path into candidates that `read_image_file` reads back
  bounded. A copied image file in a file manager now uploads exactly
  like a drop instead of answering `None` and forwarding silently.
- `ClipboardRead` gained `Unavailable(&'static str)` and
  `ReaderOutcome` gained `Missing`: a spawn failure no longer counts as
  "no image". The reader tracks attempts versus answered runs, so no
  display env, every tool missing and a timed-out owner surface as
  `Unavailable` with a reason; macOS and non-reader platforms report
  `Unavailable` too.
- `dispatch_image_read` shows a notice for `None` ("No image to
  paste") and `Unavailable` (the reason) while still forwarding the
  gesture, so a paste that cannot work never fails silently.
- The e2e now types the real kitty stream (`CSI 118;5u` press,
  `CSI 118;5:3u` release) and a second ignored case drives a copied
  image file through `x-special/gnome-copied-files`; both pass on the
  scratch core, and the file case fails on pre-fix code by timeout.
- Gates: fmt, clippy, the full suite, the 29 installer tests, parity
  vectors and the 80x24 parity run (details in the brief report).
## Per-tab persistent floating terminal (branch feat/float-per-tab)

- Popup commands gained a `persistent` field: it defaults on for `type =
  "popup"` commands that launch a bare interactive shell (the documented
  `exec "${SHELL:-sh}"` example qualifies unchanged), and everything else
  stays a one-shot popup unless it sets `persistent = true`.
- Each tab owns its float, keyed by machine + tab + binding. The chord
  toggles it; leaving a tab or focusing another pane parks the float on
  a `SizeLease` so the program keeps running at its actual size, and
  returning restores it if it was visible. Spawn happens on the tab's
  machine (remote included) with `keep` + `rm` and owner/command labels;
  cwd falls back repo root → space folder → terminal cwd.
- Reconciliation adopts labelled floats after a client restart, removes
  `rm`-reaped records, and kills an owner-gone float once — verified
  through `terminal.get` on the owning endpoint's Online snapshot, then
  `terminal.kill` with the incarnation's `created_ms`. Remote tab closes
  and offline endpoints behave the same (offline never kills). A
  workspace closing kills every float its tabs parked in one pass.
- While a persistent float is focused, the direct bindings of
  `previous_tab`/`next_tab`/`previous_agent`/`next_agent` and every
  popup command chord still dispatch — Alt+arrows navigate, Alt+F hides
  instead of typing. Intercepted presses record their identity so the
  matching release never reaches a program that saw no press; all other
  keys, Esc included, type through.
- Review fixes: host resize refits hidden `SizeLease` attachments; an
  ephemeral popup cannot preempt a persistent run in flight; persistent
  `PopupState.owner_tab` stays `None` (ownership lives in `FloatKey`);
  duplicate owner-gone kills are gated by `kill_sent` while inventory
  still lists the record.
- Tests: shell-predicate table plus 22 fake-core tests — spawn params
  and labels, cwd fallback chain, remote `on`, hide/restore/toggle,
  exit and record-removal cleanup, owner-gone kill-once for local tab,
  remote tab and whole-workspace closes, offline retention, label
  adoption, hidden-float refit, pending-run race, chord interception
  and release suppression.
- Gates: fmt, all-target clippy with denied warnings and the full suite
  pass on every commit (38c93aa, 33797c8, 4b9c46d). The scratch-core e2e
  remains ignored until `HC_TUI_TEST_CORE` names a pinned binary.
## Dressed float frame, update check and --upgrade (branches feat/float-ui-polish, feat/float-ui-2)

- The persistent float now draws a dressed frame: a rich left title
  `float <binding> — <tab> — <program>` and a right hint
  `<binding> hide · esc sends to program`, dropped entirely when it
  cannot fit inside the rounded corners; the title ellipsizes with
  `truncate_end` on tight layouts. Focused floats take the palette
  accent border; a keyboard-locked visible float dims to
  `surface_dim`, the pane backdrop is dimmed with `Modifier::DIM`,
  and a staggered shadow clipped to the pane surface runs under the
  right and bottom edges — beneath both bottom corners so the frame
  shows no seam. Ephemeral popups keep their original square frame
  and semantics unchanged.
- At startup one asynchronous check resolves `releases/latest`
  through the redirect (`curl -fsSIL -w %{url_effective}`) at most
  once per 24-hour cache window under
  `$XDG_STATE_HOME/hc-tui/update-check.json`. A newer version raises
  a dismissible notice; `hc-tui --upgrade` runs the official
  installer and asks for a restart. Opt out with
  `update.version_check = false` or `HC_TUI_NO_UPDATE_CHECK=1`.
- Tests: buffer-level assertions cover the title text and
  truncation, the hint's presence and disappearance, focused and
  keyboard-locked border states, shadow offsets clipped to the pane
  surface, rounded corners, the dim's exact region and the
  ephemeral-popup regression; update-check tests cover cache
  freshness, malformed state files and the opt-outs.
- Gates: fmt, all-target clippy with denied warnings and the full
  suite pass on every commit (cc6b070, 991e6eb, fd2471e, 2cf14ec).

## v0.1.5: version badge in the top-left chrome (branch feat/version-badge)

- The sidebar header's `spaces` row now carries the running `v`
  version right-aligned in `overlay0`, short of the divider column.
  Once the startup update check reports a newer release, an accent
  ` ↑ v<latest>` hint joins it — the hint drops first under width
  pressure, then the whole badge. The report's `latest` persists on
  the app, so the hint outlives the one-shot toast; clicking the hint
  re-raises the existing update notice while the version text itself
  stays inert. The mobile header draws the same badge in a reserved
  right slot only while the status keeps a readable width.
- `update_check::Notice` became a struct `{title, body, latest}`; the
  check's timing, cache, opt-outs and failure silence are unchanged,
  and the badge reuses the one report — no extra request.
- Tests: buffer-level assertions cover the version's presence, the
  hint's accent and absence, the drop order, the divider column, the
  mobile fit and skip, and the hit rect covering only the hint; a unit
  test keeps `latest` through quiet follow-up reports.
- Gates: fmt, all-target clippy with denied warnings and the full
  suite pass on every commit (4475fe3, merged as 4aee402).

## Host kitty-graphics probe (branch feat/kitty-host-probe)

- The startup capability query now asks the host for kitty graphics
  support: the APC `ESC_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA ESC\` probe
  sits right before the `CSI c` primary-DA canary. A supporting host
  answers `ESC_Gi=31;OK ESC\` before its DA; a non-supporting host
  answers only the DA, which resolves the probe as unsupported.
- The single input reader accepts a graphics APC only inside that probe
  window (opened by the startup query, closed by the DA canary or the
  quiet window); any other `ESC_G` — including a pane-program APC that
  reached the input stream — drops without ever becoming a host reply.
  Probe replies split across reads stitch back together.
- App state tracks the probe as `None`/`Some(false)`/`Some(true)`. Host
  image emission now requires both `terminal.kitty_graphics` and a
  positive reply: before the probe resolves, nothing is emitted; a
  positive reply starts uploads on the next frame, and the content-digest
  dedup absorbs any repeats. With the setting on and no support, a
  one-time notice (`Images unavailable`) explains why images stay hidden.
- Tests: query order and bytes, in/out-of-window reply parsing including
  negative answers and split reads, gating off before the reply and on
  after it, the one-time notice, DA-only resolution, and the existing
  pane/preview graphics suites now running with an explicit positive
  probe.
- Gates: fmt, all-target clippy with denied warnings and the full suite
  pass on every commit.

## Inline images cropped around overlays (branch feat/kitty-occlusion)

- Popups, peeks, persistent floats including their drop shadow, menus,
  dialogs, help, settings, the update modal, the machines popup, the
  mobile switcher, notices, copy feedback, the mode bar, the link-hover
  bar, selections, copy search highlights and the copy cursor now
  occlude the kitty images behind them, ported from herdr
  `kitty_graphics/surface.rs`. Each placement splits at cell boundaries
  into the rectangles no overlay touches; pieces are placed separately
  with matching source crops. Past 32 extra crop pieces in one frame,
  every touched image hides whole while untouched ones stay. Cropping
  and restoring reuse the upload — an occlusion change never
  retransmits pixels. The file preview modal starts herdr's popup
  scope: its own image is not cropped by the modal, while overlays
  painted above it crop it like any other image.
- The drop shadow is occluded as two separate strips (right column,
  bottom row) rather than one bounding rectangle, because the bounding
  rect would also cover the unshadowed cells beside the top-right corner
  and left of the bottom-left corner. herdr has no shadow at all, so
  this part has no reference behavior.
- The machine placeholder and the file preview keep dropping the pane
  frame entirely: while either shows, no pane should draw at all, so
  cropping would be wasted work.
- Tests: unit tests cover piece splitting, strict corner touching,
  empty cover rects, the overlay-content popup scope and both budget
  outcomes (per-placement and frame-wide); host tests cover cropping
  without re-upload, restore, full-cover hides and the exceeded budget;
  integration tests prove a popup crops the image behind it, the drop
  shadow occludes strictly more cells than the bare frame, scrolling
  under an open popup keeps the crop without uploading, an unchanged
  frame emits nothing and closing the popup restores the image without
  a new upload.
- Gates: fmt, all-target clippy with denied warnings and the full suite
  pass on every commit (9074eea, merged with docs in 57a0d22).
