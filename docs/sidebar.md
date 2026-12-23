# Sidebar data and presentation

The sidebar follows herdr **0.9.5** (recorded on 0.9.5-followcat at `d00953e0`). Its renderer,
configuration, glyphs, colors, ordering, truncation, selection and mouse
behavior come from the reference source. See [parity](parity.md) for scope,
data mappings and validation. M2 implementation and final conformance checks
are still in progress.

## Reported status

Core is the authority for status. hc-tui does not infer it from screen text,
program arguments or foreground process names. It reads:

- `status`, the root OSC 7501 record;
- `records`, named OSC 7501 records;
- `reported`, whether a terminal has reported status.

The effective record is the most urgent root or named record. Record
authority uses `blocked > error > working > unknown > done > idle`.
Ties prefer the root, then named records in name order. This chooses the
record; it does not define the displayed sidebar order.

The winning record supplies the agent's application and reported title.
Unknown words and extension fields remain in the protocol inventory. The
renderer consumes herdr's status vocabulary, with the exact mapping recorded
in [parity](parity.md#status-vocabulary). Record names, `source` extensions
and progress do not add hc-tui-specific badges.

A `blocked` or `error` agent has stopped, and its row says why: the winning
record's message, else what it is blocked on (`needs permission`, `has a
question`, `needs sign-in`). The `state_reason` token of `[ui.sidebar.agents]
rows` places it; the default rows give it a line of its own, which an agent
that has not stopped, or gave no reason, does not have. The sidebar cuts a long
reason; the "Go to" overlay shows the selected agent's in its footer.

There is one deliberate exception to "no inferred status": **Waiting**, an
overlay that stands in for a shown `Idle` — never a core word, never a core
state change, and no agent's record maps to it. While evidence says an
agent's own turn is quiet but work it started still runs, the shown `Idle`
presents as `waiting`. In one line: `◌ waiting` comes from a process check
every few seconds and Claude Code's own session file. The evidence, per
eligible terminal (live, a foreground pid, a current `idle` or `done`
effective word — never blocked, error, unknown, finished or lost):

- **Process tree, every agent.** Once per machine per cycle, `machine.exec`
  runs `ps -A -o pid=,ppid=,etime=,args=` (the `on` field routes to the
  terminal's machine). A live descendant of the foreground pid at any depth
  whose argv basename is `sh`, `bash`, `zsh`, `dash`, `fish` or `ksh` with a
  `-c`-form argument counts — unless the shell started within ~20 s of the
  agent itself (startup helpers). Long-lived helpers (`node`, `npm exec`,
  `uvx`) are not shells and never count. A sighted shell is only a
  candidate: it becomes evidence when the same pid shows in two of the
  terminal's own consecutive listings, so a transient `sh -c` (a
  statusLine, or a Stop/Notification hook that runs as the turn ends)
  never flips the row.
- **The agent's own word, the exact layer.** A table keyed by the effective
  record's `app` holds entries verified against the program's own binary or
  docs — today only Claude Code: `file.read` of
  `<home>/.claude/sessions/<pid>.json` (home resolved once per machine by
  `machine.exec`), where a parse whose `pid` equals the foreground pid and
  whose `status` is `shell` means background tasks outlive the turn. Only
  `pid` and `status` are read; the file's other fields are never stored or
  shown. Agents without an entry — including Devin, Codex, Cursor Agent,
  agy and OpenCode — get the process layer only; nothing about them was
  verified as a wire-visible "waiting on sub agents" message.

A verdict is dropped the moment its terminal stops matching the
fingerprint it was probed for — state word, foreground pid, incarnation or
winning record — and re-probes on a two-speed cadence: ~3 s while the
terminal has a candidate shell or a Waiting verdict (so the row shows and
clears quickly), ~10 s once a listing found nothing. Probe calls are
bound to ~5 s, run off the event loop and share the operations opener; a
connection opens only when a cycle has an eligible terminal, and a method
the core does not offer turns its layer off quietly. Waiting never mutates
core state, seen state, attention or notifications: no status word maps to
it and it creates no alert. An unseen completion still shows `Done` until
visited (herdr's rule); once acknowledged, the same evidence overlays the
then-idle presentation.

## Program lifecycle

Lifecycle is separate from a program's last report:

| Core facts | Lifecycle |
|---|---|
| `state = "finished"` | Finished; retain exit code, signal and reason |
| `state = "live"`, no pid, reason other than `spawn_pending` | Lost |
| `state = "live"`, no pid, no reason or `spawn_pending` | Pending |
| `state = "live"`, pid present | Live |
| Another `state` word | Preserve the unfamiliar lifecycle |

A finished, lost or pending program's old report does not make it a live
agent. Its terminal stays in the inventory. A lost connection retains the
last inventory and pane frame; it does not change program lifecycle.

An agent is a live terminal with `reported`, a root record or named records.
Shells without reports do not become agents. Each agent appears once.
Workers keep their own terminal identity and endpoint. Core parent addresses
are already localized and must be matched verbatim; a bare parent is not
automatically prefixed with the worker's machine. The reference sidebar has
no separate parent-note field, so workers use its ordinary agent rows.

With `[ui] nest_worker_terminals` (on by default), a worker with no placement
of its own gets no tab and follows the Herdr app's agents list (`parity.md`):
Set it to `false` to keep workers as tabs as before.

- Its row nests under its parent's in the grouped panel, with or without
  space headers, to any depth, with `├`, `└` and `│` connectors on the first
  line and the later lines. By priority the rows stay flat.
- The row reads as the worker's own name, in every panel mode: in the
  `workspace` slot of the configured rows (the default rows have it), else
  the `pane` and terminal-title slots, else `agent`. When the name takes the
  `workspace` slot, the `tab` token is empty, because the row's workspace and
  tab are its parent's. A worker with
  no name shows its address in the `workspace` slot; in the other slots its
  reported and terminal titles stay, and its address never stands in for a
  title. A name shown in one slot is not repeated in the `agent` slot, so a
  worker with no reporter is a one-line row with the default rows.
- Its status reads `done` as idle, and its parent's
  tab and space dots take the most urgent status of the parent and its
  workers. By priority, and in previous/next agent, a row ranks by the most
  urgent status among itself and its workers.
- Clicking it opens the worker in a popup over the current tab (see
  `keys.md`).

A worker whose parent is gone, closed, a popup or on another machine falls
back to its folder space instead.

## Spaces, tabs and titles

M2 groups terminals by `herdr.space`, falling back to endpoint plus full cwd.
Only the cwd basename is displayed. Identical basenames with different paths
remain different spaces. Within a space, `herdr.tab` identifies a tab; an
unlabelled tab is distinct from an explicitly labelled `default` tab and
displays its numeric position. Creation order and terminal-number tie breaks
provide stable ordering. M3 adds the herdr-app document reader and shared
layout state.

Identity uses the raw endpoint, space and tab values. Sanitizing or clipping
display text must not merge identities or change focus. Every API string
that reaches the display is control-sanitized and fitted using the ported
text helpers.

Titles remain distinct data:

- `labels["herdr.title"]`: the manual pane label;
- the winning status record's `title`: the reported agent title;
- terminal `title`: the program's OSC title;
- terminal `name`: the core terminal's optional name.

These feed separate reference fields. The ported renderer decides title
precedence; available titles must not be replaced by invented terminal-id
labels.

## Attention, seen state and order

Herdr's display priority is `Blocked > Done > Working > Idle > Unknown`;
hc-tui inserts Error between Blocked and Done, and the Waiting overlay between
Working and Idle (it never outranks real work). Workspace and tab aggregates use that priority. The
default agent sort is `spaces`, as herdr's is; `agent_panel_sort = "priority"`
lists the most urgent agent first.

Sorted by space, the agents list is grouped by the name each space shows in
the spaces list. Spaces that share a name are one group, wherever they sit in
that list. When the agents span two or more groups, a header with the space's
name opens each group; agents of a single space get no header, which would
only repeat what every row says. `agent_panel_space_headers = false` turns
the headers off. With several machines, each machine's spaces are grouped
separately and the header reads `machine · space`.

The control at the right edge of a header folds the space: `▾` while it is
open, and the number of folded agents with `▸` once it is folded, as in
`3 ▸`. Only the control folds; the rest of the header just names its space.
Folds are remembered per machine, by space name, and work only in this
grouped list. A folded agent is not listed, so the agent keys step past it
and the agent numbers count only the agents that are listed. The mobile
switcher leaves folded agents out too and offers `× show all spaces`, which
unfolds everything and clears the chip filter.

With mouse capture on and agents in two or more spaces, a strip of chips
sits under the `agents` title: `all`, then one chip per space name that has
agents. Clicking a chip narrows the list, the agent keys and the switcher to
that space; clicking it again, or `all`, returns to every space. A chip takes
its space's colour while an agent there is blocked, in error or done. The filter lasts
for the run and is never saved. A filter whose space has closed does nothing.

Each agent row shows, at its right edge, how long ago the agent's status last
changed: `now`, `5m`, `3h` or `2d`. The time is the core's `status_ms`. A row
too narrow to keep eight columns of text beside it shows no age.

A spaces or agents list that does not fit gives its last line to a count of
what is out of view, `↑ 2  ↓ 3 ×`: how many entries above and below, each with
the mark of its most urgent one when that is blocked, in error or done. A list
of four lines or fewer keeps them all for its entries. Space headers are not
counted.

`[ui.sidebar] layout = "tree"` replaces the two panels of a single machine's
expanded sidebar with one list: every space name once, with its agents
beneath it, most urgent first. A space row's control folds its agents, the
same fold the grouped list uses, and the chips sit under the `spaces` title.
With several machines the sidebar keeps its two panels.

The priority sort uses the activity chronology and deterministic receipt
rule below. Chrome choices the user makes by hand — the sort toggle,
sidebar width, section split, collapse state, workspace group
collapses and folded agent-panel spaces — persist per endpoint under
`$XDG_STATE_HOME/hc-tui/client-shell/` and win over config at the next
start, as herdr does.

Completion comes only from a present root or named record's non-null
`activity.records[record].completion_ordinal`. Idle/done without a new marker
is readiness. Unseen markers show Done when the aggregate raw state is
idle/done; a current Working, Blocked or Unknown state retains its priority.
Turns, timestamps, repeated words and locally observed transitions never
manufacture completions. Missing Activity means unknown completion history.

Acknowledgement is client-local, per terminal and record. A composed, fresh,
visible paint acknowledges its current markers only when the outer terminal
is not known unfocused. An unseen completion on another tab stays Done until
visited. Ordinary transport reconnect retains acknowledgement. A change of
`core_id`, activity `epoch` or `scope`, or terminal incarnation baselines the
current markers. First observation of an epoch also baselines existing facts;
previously seen epochs survive an empty inventory. Named-record removal drops
its acknowledgement. No labels or shared seen state are written.

Priority recency follows reference ingestion receipts. Before watcher views
coalesce, new agents and changed clocks allocate from the maximum receipt in
the current cache; unchanged agents retain theirs and absent agents are pruned
after allocation. The maximum present record `state_ordinal` or
`completion_ordinal` orders comparable members of a new batch only, within
`(core_id, epoch, scope)`. Snapshot input slots retain incomparable-domain and
unknown-history order; foreign counters and domain names never order receipts.
Saturation preserves equal ranks and stable presentation traversal.

Thus A20, then B, then a newly discovered A10 displays A10 > B > A20.
There are no permanent per-domain queues or lifetime high-water counter.
Metadata, revision, readiness aliases with unchanged clocks, turns, timestamps
and acknowledgement do not advance receipts. These are local UI ranks, not
core ordinals. The existing activity-domain baseline retains its receipt until
a fresh clock change; reference-compatible epoch display rebuilding remains
pending, including genuinely new post-epoch work coalesced before a draw.

Inventory and output arrive on different connections. Fresh paint does not
prove that the viewer consumed output corresponding to a completion; the
stalled-stream race remains a limitation, never a parity pass.

## Machines, selection and geometry

Core machine and connection states map to herdr's endpoint states. The
reference's stale presentation applies to retained endpoint snapshots.
Subscription loss and RPC-only loss have different data freshness; neither
may discard cached terminals or invent program-status changes. Machines
without terminals and terminals with an unlisted machine prefix remain in
the projection; the reference controls which headings are visible.

Selection follows stable identities across inventory reordering. Navigation
highlight and committed focus are distinct, as in herdr. Lists reveal the
selected row using the reference scrolling rules. The agents list additionally
scrolls to the focused agent's row whenever the focused pane changes — by a
tab or workspace switch, a click, a key or a core-driven focus — and stays
where the user scrolled it until the next focus change.

Sidebar widths, collapse behavior, mobile header, tab bar, pane gutters and
borders use the reference configuration and geometry. Narrow terminals do
not introduce a separate hc-tui status-line format. Divider dragging updates
both drawing and the size allocated to the attached program.

## Machine menu

A right-click on a machine row opens the hc-tui machine menu (the reference
has none; see [parity](parity.md#known-differences)). A connected machine —
`Local` always counts as one — offers **New workspace**, which creates a
workspace on that machine the way the `new workspace` action does on the
active one. On a machine the client has no local folder for, including an
empty one, the terminal starts in that machine's home and the workspace takes
the spawned folder's name. A connected machine does not offer **Connect**,
which would do nothing; a disconnected machine keeps it and cannot create a
workspace. `Rename machine` and `Remove machine` stay on every remote row,
and `Local` keeps `Add machine`.

The `new workspace` action (binding and the `+ new` footer row, and the
mobile switcher's new-workspace row) creates on the active machine. When the
sidebar has a highlighted row — the Navigate or mobile picker's selected
workspace — the action creates on that row's machine instead, so the picker
can aim a new workspace at any connected machine without opening its menu.
