# Runtime

Start a local client with `hc-tui --session <name>`, or connect remotely with
`hc-tui --remote <ssh-target> --session <name>` or
`hc-tui --remote docker://[user@]<container> --session <name>`. The remote
machine (or container's default `PATH`) needs `hc`. SSH targets use normal SSH
configuration; `docker://` targets spawn non-TTY `docker exec -i` via the user's
local `docker` CLI and active Docker context (no direct Docker Engine
socket/TCP access from `hc-tui`, and no shell wrapper). hc-tui does not store
credentials. At steady state `--remote` owns three child processes (`ssh` or
`docker exec`) per target: a dedicated plain-mode
`events.subscribe` stream (`Subscription`); one shared framed RPC `Client`
(`shared_rpc`) multiplexing the watcher's refreshes (`doc.get`,
`machine.list`, fallback `terminal.list`), layout and machine
`operations::Store` mutations and background `herdr.seen` label writes —
lazy, single-flight, rebuilt once when the wire dies; and one shared framed
`AttachConn` multiplexer carrying the active, observer and size-lease
terminal byte channels — opening with the first attach, shared by concurrent
opens, rebuilt once if it dies and closed with its last attach. Short-lived
`ssh` or `docker exec` children overlap transiently while a reconnect or a graceful close
replaces a wire; before `shared_rpc` the same wiring ran up to five children
because refreshes, actions and seen writes each held their own connection.
For SSH targets, all of these streams share one SSH login per target through hc-tui's own
control socket (`$XDG_RUNTIME_DIR/hc-tui-ssh`, typically
`/run/user/*/hc-tui-ssh`, created private): the OpenSSH control-master
daemon there persists for 10 minutes (`ControlPersist`) after the last
stream ends — it belongs to OpenSSH, is reused by hc-tui's children, and is
not itself an hc-tui child process. Docker targets have no shared login: each stream is its own `docker exec`.

The default prefix is Ctrl+B. `q` detaches, `w` opens workspace
navigation, `b` toggles the sidebar and `?` opens searchable keybind help.
Navigation uses the configured movement keys, Enter to select and Escape
to cancel. Herdr's configuration supplies the prefix, bindings, theme,
sidebar, tab bar and pane chrome. Ctrl+B then
Shift+R, or the mobile reload-config menu, rereads this client's herdr config.
Bindings, theme, chrome and allocated geometry update immediately. Invalid
sections keep their current values; valid siblings still reload. A malformed
or unreadable file keeps the current configuration and shows its diagnostic.
Manual sidebar width and agent ordering survive reload.

The focused terminal has the human-input connection. Persistent observers
retain the current tab and 32 most recent off-tab panes. An observer never sends
human input, automatic replies, size claims or host facts. A role change
opens a new attach. A recovered active attach uses `resumed` to avoid
claiming fresh activity merely because the transport recovered.

`[advanced] scrollback_limit_bytes` — Herdr's own key, default 10000000 —
is the VT budget for the focused pane and for every cached observer alike:
a cached tab must keep the history it left, so the two no longer differ.
libghostty prunes scrollback at page granularity, so a small cap still
retains at least two standard pages. Ten cached panes holding 5000 lines of
150-column coloured output each measure about 59 MiB of RSS; the 32-entry
off-tab LRU bounds the worst case. `[advanced] attach_history_lines` —
hc-tui's own key, default 5000, `0` for none, clamped at 50000 — is the
scrollback a *cold* attach asks the core to replay; a size-lease attach
always asks for none.

A tab switch reuses the screen the client already has. Leaving a tab hands
the focused pane's VT to the observer that inherits the terminal, and that
observer's attach asks the core for the screen only. Switching back keeps
the observer's wire feeding the VT until the new active wire's first paint
arrives, then adopts the VT and applies that paint to it: the cached
scrollback survives, the paint never scrolls the old screen into it, and
nothing is downloaded twice. Passive fresh attaches (such as startup bootstrap,
opening an unowned terminal, or remote layout updates) stay warm-eligible too
and ask for the screen only when a live observer holds the VT. A wire recovery
after transport/stream loss, a changed terminal incarnation, an evicted
observer or a promised screen that never arrives each fall back to a cold
attach with `attach_history_lines`. Up to 32
off-tab observers stay live in the LRU: tab switches back onto them need no
reattach and keep the one-shot cursor and palette state. An observer
evicted past the LRU drops its attach immediately — it receives zero
background feeds while evicted — and a revisit opens a fresh observe attach
that repaints from core history.

Initial paints are staged atomically until the core's `?9001h/l` mode barrier
arrives (or the bounded fallback releases). A cold attach builds its replacement
VT offscreen so neither a newly opened pane nor a retained reconnect screen
streams historical scrollback lines or intermediate clears across the display,
and a core-prefixed warm screen repaint (`\x18\x1b[!p…`) buffers across chunk
boundaries before landing in the continued VT. While a cold history replay
(`history > 0`, leading `\x18\x1b[!p`) streams chunks, the paint gate scales
its byte budget with `scrollback_limit_bytes` (clamped between 4 MiB and
32 MiB) and refreshes its 200 ms idle deadline up to a 5 s ceiling, while
screen-only paints and non-core streams keep the tighter 256 KiB / 200 ms
fallback.

The allocated pane grid and rendered inner rectangle share one geometry.
When the authoritative core grid persistently differs from the local allocation,
a source-style notice offers typing or clicking to take control. Core does not
identify the other owner, so the message stays neutral. Human input or clicking
the notice synchronizes `RESIZE`, delivers any deferred `FOCUS(true)`, and
transfers local size ownership to this client. When the connected core confirms
ordered `size_control` on `terminal.attach`, incoming `SIZE_CONTROL` notices
drive grid resizes in place and authoritative leadership (`leads`) in exact
stream order (including same-size handoffs), passive layout allocations report
preferred grid size via `FACTS.size` without claiming control, and locally
generated mode 2048 (`CSI 48;...t`) replies are suppressed because the core
emits geometry from the leader's display facts.

Synchronized output (DECSET 2026) is honored per pane: a program that brackets a
redraw in `CSI ? 2026 h` … `CSI ? 2026 l` has that frame's bytes held until the
reset, so the pane's VT — and every paint of it, focused or observer, tab or
split — only ever holds a complete frame. The mode set itself is fed
immediately, so the VT's own mode state (and its DECRQM answer) stays truthful;
a reset inside one DATA chunk paints the frame before it and starts holding the
next, and a marker split across chunks is bridged. The hold is bounded: after one second (Ghostty's value) or 256 KiB of a single
text frame (16 MiB when `terminal.kitty_graphics` is enabled on the pane) the
bytes are fed anyway, so a program that forgets the reset costs a visible second
instead of a frozen pane. Held synchronized chunks do not mark the scheduler
dirty until the frame closes, and a new wire drops whatever the old program had
held.

Broken connections retain the inventory and last pane paint, with a
visible notice. Recovery has bounded backoff and waits for the complete first-paint mode
marker before encoding queued semantic input. Attach reply incarnation
facts are checked before replay. An ambiguous disconnected batch is rejected
as a whole with a notice. Already encoded bytes are tied to their original
attach generation. Held-key releases remain bound to the original
wire across workspace switches; they never move to a replacement terminal.
Live viewer controls and human input retain FIFO order under backpressure.
A separate source-style ledger releases forwarded presses on graceful detach,
even when later UI bindings consumed the same key. Detach drains accepted
input and releases before the actual transport write
fence and CLOSE. Failures and rejected input use visible source-style notices.

The event loop waits for input, protocol events or a one-shot pending-work
deadline. Redraws are coalesced at 16.67 ms. A clean client has no periodic
redraw timer. Input framing, output queues, parked attaches and closing
routes have explicit bounds; shutdown owns cancellation and task reaping.
The terminal guard restores raw mode, keyboard/mouse reporting and cursor
policy on normal exit and error paths.

Host queries are accepted only in their corresponding reply windows.
Measured cell pitch is reported as FACTS; the reference's local 8x16
fallback is used for encoding when no pitch is measured, without claiming
that approximation as a measured core fact. See [parity](parity.md) for
initial-paint facts that the tested core revisions cannot supply.

All automated real-core validation creates random `hctui-test-*` sessions
under temporary HOME/XDG directories. See [integration](integration.md) and
[the parity harness](../scripts/parity/README.md). It never discovers or
connects to an existing session.

Visible panes keep silent size-holder connections, including the focused pane,
so a focus switch cannot leave a visible terminal without a size lease. These
connections send geometry and measured display facts, consume output credit
inside the attach actor — size-holder DATA never crosses the pane event
channel — and allocate no VT. They never send human input, focus or automatic replies.
A pane that leaves the visible layout keeps its size lease while retained in
the observer LRU (or covered by zoom), so switching away and back does not
drop a program to headless size; evicted panes drop their size lease.
Zoom-hidden panes retain pinned current-tab observers; off-tab observers enter
the bounded LRU, strictly observe-only. Each client tracks per-terminal PTY
size ownership automatically without configuration: locally created terminals
and terminals claimed through human input or `take control` resize seamlessly
on outer window resizes, sidebar drags, and tab switches as long as no other
client changed their size, while terminals owned by another client (or opened
passively after startup, recovery, or remote layout updates) attach with
`resumed: true`, suppress standalone `FOCUS(true)`, and stay passive until the
user types or clicks to take control. A foreign size report drops local
ownership so an idle client never fights back on later window focus or resize.
When an active viewer detaches, the remaining viewers restore their size
automatically. If an authorized allocation change arrives during attach, the
requested size is synchronized before focus even when another viewer already
has that grid.
The active pane's core grid comes from inventory size events, a round trip
behind its resize requests. The pane keeps a list of the sizes it expects the
inventory to report: each resize request, and after an attach, the grid the
attach claimed or the reply carried. Every new inventory grid is a report, even
when the reply already showed it. A report that matches an entry settles that
entry and every earlier one, because the core applies requests in order and an
earlier report may never be published. The first match wins, so a drag that
returns to an earlier size waits for both reports. A repeated publication of the
same grid is not a new report. The size ownership warning shows only once the
list is empty. If a report never arrives, the list expires one second after the
last request it recorded. A retarget takes its starting inventory grid from the
current view, since the attach reply can arrive before the next publication.
A foreign grid is flagged at once when nothing is outstanding.

The default layout controls follow herdr: Ctrl+B then `c` creates a tab,
`v` splits right, `-` splits down, `h/j/k/l` focuses a neighbour, and
`H/J/K/L` swaps panes. `p/n` changes tabs, `1`–`9` selects a tab, `Tab`
cycles panes, `z` toggles zoom and `r` enters resize mode. In resize mode,
`h/j/k/l` or arrows adjust the split; Escape or Enter returns to normal.
`T` renames the tab, `P` renames the pane, `x` closes the pane and `X`
closes the tab. Closing the workspace's last tab asks for confirmation when
configured. Ctrl+G locks or unlocks keyboard passthrough. User bindings
replace defaults through the same herdr binding registry.

[Shared structure](layout.md) describes document ownership, CAS and adoption.
Live layout actions require an online inventory subscription. Missing core
methods or unknown owned document schemas produce a visible reason before
creation or close. Actions run on a bounded worker; only explicit CAS
conflicts retry. An ambiguous creation/write is never automatically replayed.

## Inline images (kitty graphics)

Inline kitty graphics are **auto-enabled by default**: when `[terminal] kitty_graphics` is unset, hc-tui shows the
images a pane's program draws with the kitty graphics protocol (such as `kitten icat` or an agent that renders
pictures) whenever the host terminal passes the startup capability probe, and silently falls back to text on
unsupported hosts. Set `[terminal] kitty_graphics = false` to disable inline images even on a supporting host, or
`= true` to require them and show a one-time notice when the host lacks support. The old
`[experimental] kitty_graphics` key remains an alias; when both are set, `[terminal]` wins. See
[parity](parity.md#known-differences).

How it works:

- The pane's VT (libghostty-vt) parses and stores the images. With the setting off, the VT stores none and answers
  an image query as a terminal without image support, so programs fall back to text.
- Each frame, hc-tui reads the visible placements of every pane in the tiled layout, crops them to the pane's content area and
  sends the host terminal the commands for what changed: an upload once per unique image (using `o=z` zlib compression
  when it shrinks payloads of 16 KiB or more), a placement when it moves or changes, and a placement delete when it
  scrolls out. Up to 16 off-screen images (64 MiB of decoded pixels) stay cached on the host so scrolling an image out
  and back reuses its upload without retransmitting pixels; identical re-uploads are deduplicated by a 256-bit pixel
  digest. A quiet screen sends nothing.
- The commands ride inside the frame's synchronized-output block, after the final cursor position, wrapped in cursor
  save and restore. A full clear of the host screen, for example after a resize, frees every uploaded image and
  sends them again, because some hosts keep stored images through a clear. When hc-tui exits, on an error or after a
  panic too, it frees them before it leaves the alternate screen, which does not free them.
- The host terminal draws the pixels, so it must support kitty graphics (for example Ghostty and kitty). At startup
  hc-tui probes for it: an APC `ESC_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA ESC\` goes out right before the primary device
  attributes canary of the capability query. A supporting host answers `ESC_Gi=31;OK ESC\` before its DA reply.
  Only after that positive reply does hc-tui emit any image commands; an unanswered or negative probe keeps every
  upload and placement off the host. The answer is accepted only inside that probe window, never as an APC arriving
  later. Under the automatic default, unsupported hosts degrade silently; when `terminal.kitty_graphics = true` is
  explicitly set and the probe says the host does not support graphics, a one-time notice says so. Host image ids
  start at 10000.
- The program's answer to an image command travels to the core as an automatic reply, like any other terminal
  answer, as `AUTOMATIC_INPUT`. When the core or the attach did not negotiate it, the image answer is dropped
  instead of being typed into the program as input; other answers still go out as ordinary input.
- `reload-config` applies the setting to the panes in the layout at once, including their existing VTs. Turning it off
  frees their images; turning it on affects pictures drawn from then on. An invalid `[terminal]` or `[experimental]`
  section keeps the running value.
- Popups, floating panes, peeks and size leases never draw images, so their programs get the answer of a terminal
  without image support whatever the setting says.
- A warm attach (switching back to a split whose VT stayed live) and the repaint an observer gets after a resize keep
  the images the program still shows, shown or only uploaded: hc-tui rewrites the core's screen replay so it erases
  without deleting them. A VT already on the alternate screen does not enter it again, which keeps mode 1049 set.
  When the replay resets the screen modes first (leave the alternate screen, repaint the primary one, enter the
  alternate screen again), that VT switches with `?47l`/`?47h` instead, resetting the pen and erasing the text but
  keeping the images, so a full-screen app's pictures survive a tab switch, whether the app entered the alternate
  screen with `?1049h`, `?1047h` or `?47h`. After the replay, modes 47 and 1047 are off and 1049 is on exactly when
  the alternate screen shows, as the core's replay means. An erase the program sends itself still clears its images.
- While a remote machine shows its "not connected" placeholder, its panes' images are hidden.
- Everything painted over the pane surface occludes the images behind it, as in herdr: popups, peeks and persistent
  floating panes including their one-cell drop shadow, menus, dialogs, help, settings, the update modal, the file
  preview, the machines popup, the mobile switcher, notices and notification toasts, the copy feedback card, the
  mode bar, the link-hover bar, selections, copy-mode search highlights and the copy cursor. The image keeps showing
  in the cells no overlay touches: each placement is split at cell boundaries into the rectangles left over, and
  every piece is placed separately with a matching source crop. When cropping one frame would add more than 32 extra
  pieces, every image the overlays touch is hidden whole for that frame instead, so the host encoder stays cheap;
  an image no overlay touches is never affected. Cropping and restoring reuse the upload — pixels are never
  retransmitted for an occlusion change alone. The file preview's own image is not cropped by its own modal, but
  overlays painted above the modal crop it like any other image.

Limits of this first version:

- **Direct uploads only.** A program that asks the terminal to read a file or shared memory (`t=f`, `t=t`, `t=s`)
  gets an error reply. The client never reads a file a pane program names. Panes of a remote machine show images the
  same way: the picture travels in the pane's output stream and your own terminal draws it.
- **No images inside popups.** A program running in a popup, peek or floating pane terminal never shows images at all:
  hc-tui composes popup terminals as cells only and collects placements only from the tiled panes. herdr 0.9.5 renders
  them through its `SurfaceGraphicsTarget::Popup` overlay channel; that is not implemented here.
- **No Unicode placeholders.** A placement made of placeholder cells stays blank.
- **No history for a late viewer.** The core keeps no pixels, so a client that attaches later does not see images
  drawn earlier, and each client shows only what it was attached for. With several viewers every one answers and
  draws on its own.
- **Memory.** Each pane's VT keeps up to 64 MiB of image data per screen (the primary and the alternate screen count
  separately), and a decoded PNG may not exceed 64 MiB. The limit does not cap the transient buffers: a chunked
  upload while it arrives (up to 16 MiB per command) and the base64 text hc-tui builds when it sends an image to the
  host. Cached observers keep their images too.
- **Sizes.** hc-tui always sends a placement with a size in whole cells (`c`, `r`), so an image smaller than one cell
  grows to a cell. A placement cropped at the top is cut by whole cell rows, which ignores a pixel height that is not
  a multiple of the cell height and the placement's `Y` offset. herdr 0.9.5 does the same.
- **Same-id placements.** The VT reports a program's anonymous and explicit placements of one image through one id
  space. hc-tui tells apart the ones that collide by their position; one that moves past a same-id sibling is placed
  again once.
- **Equal `z`.** libghostty yields placements in hash order of their image ids. hc-tui gives host ids in that order,
  so two overlapping placements with the same `z` can stack differently from the program's own image ids.
- **In-flight upload size.** libghostty-vt exposes no limit for the chunks of one upload while they accumulate, nor for
  the number of placements. The 64 MiB limit applies once an image is stored.
- Scrolling an image out of view frees its upload; scrolling back sends it again.

## Diagnostics snapshot

Set `HC_TUI_DIAG=<path>` when starting the client to make it explain itself.
Then `kill -USR1 <pid>` writes one JSON snapshot to `<path>`, and a run that
returns (detach, input closing or an error) writes a final snapshot before
exiting. Unset, the client installs no signal handler and touches no file.

```sh
HC_TUI_DIAG=/tmp/hc-tui-diag.json hc-tui --remote host-a
kill -USR1 "$(pgrep -f 'hc-tui --remote host-a')"
cat /tmp/hc-tui-diag.json
```

A snapshot is written to a temporary file beside `<path>` with mode 0600 and
renamed over it, so a reader never sees a partial file. A failed write is
dropped silently; diagnostics never change what the client shows. The writer
runs on its own thread, so a snapshot can still be taken while the loop is
busy or stuck. Pane counts are the loop's values at its last turn.

The snapshot has `schema` (currently 1), `uptime_ms`, and four sections:

- `loop.wakeups`: select-loop wakes by the arm that woke the loop, plus
  `total`. `none` counts channel-close wakes, which do no work.
- `loop.dirty_marks`: redraw requests raised while handling each wake kind.
- `loop.draws` and `loop.elided_draws`: frames written, and frames that
  matched the previous one and wrote nothing.
- `loop.projections` and `loop.cells_painted`: projection rebuilds and VT
  cells copied into pane surfaces.
- `loop.terminal_writes` and `loop.terminal_bytes`: write calls and bytes
  sent to the host terminal by frames and host-mode control sequences. The
  one-off startup and restore sequences are not counted.
- `loop.stdin_reads` and `loop.stdin_empty_reads`: reads on the input
  stream, and those that delivered no bytes (end of input or a spurious
  wake).
- `panes.by_role`: `active` (1 when the focused pane has a target),
  `observer` (persistent observers), `size_lease` (size holders) and
  `popup` (popups, peeks, command overlays and persistent floats).
- `panes.attach_calls_in_flight`: `terminal.attach` requests sent on the
  shared attach connection and not yet answered.
- `panes.channels`: attach channels that are `live` (installed), `held`
  (reply received, install pending) and `dead` (closed by this client,
  waiting for the core's close).
- `endpoints`: one entry, `index` 0, with `transport` `local`, `remote` or `docker`.
- `connections`: one entry per connection kind, each with its `endpoint`
  index and `protocol` id (`events.subscribe` for `subscription`, `json-rpc`
  for `shared_rpc`, `terminal.attach` for `attach_mux`). They carry `reads`,
  `empty_reads` (reads that delivered no bytes, normally end of stream),
  `bytes_in`, `writes`, `bytes_out`, `connects` (established connections) and
  `reconnects` (establishments after the first).

The snapshot holds counters, gauges and protocol ids only. It has no terminal
text, titles, working directories, paths, host names, SSH or Docker container
targets, labels or user names. Endpoints are keyed by index and transport kind,
never by the `--remote` target. A test runs a session whose fixtures contain
those strings and checks that none of them reach the file.

Not counted: dedicated attach connections opened outside the shared attach
connection, and connections made over injected test transports.
