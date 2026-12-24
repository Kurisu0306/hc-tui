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

hc-tui only: the `status_message` token. Rows of `[ui.sidebar.agents]`
(`rows` and `rows_by_agent`) accept `status_message`, the agent's reported
status message (`msg`), for example `2 shells still running`, or the task
title while Claude Code works. It comes from the record the row shows, else
the root record. It is placed and styled like `agent` or `terminal_title`:
it takes `fg`, `bold`, `dim` and `rules`, it drops out when the agent has no
message, and a narrow sidebar truncates it with `…` on its line. Rows without
the token draw as before.

```toml
[ui.sidebar.agents]
rows = [["state_icon", "workspace"], ["agent", { token = "status_message", dim = true }]]
```

The message is program output, so hc-tui reduces it to one line of plain text
before any row sees it. It keeps the first line with a visible character,
not all lines joined: the message is a headline, and joining would let later
lines (a stack trace, a pasted block) pass as part of it. It drops escape
sequences whole, in both the 7-bit (`ESC [`, `ESC ]`) and the 8-bit C1 forms
(`U+009B`, `U+009D`, `U+009C`); an OSC sequence that never ends hides the rest
of its line. It also drops every other control character (C0, ESC, DEL, C1),
drops invisible zero-width and text-direction characters, and trims the
result. A line with no visible base character, such as a lone combining
accent, counts as empty, so the root message shows instead. Accents on
visible letters stay. Only the first 4 KiB of a message is read, in one
pass, so a long or hostile message costs a fixed amount of work.

hc-tui only: `[ui] agent_row_status_message` (default `false` in this fork)
is a shortcut for that token on the default rows. It puts what a running
agent says it is doing (`2 shells still running`) on the line where a stopped
one says why, the same as ending the last default row with `"status_message"`.
A stopped agent's message is its reason, so it is not written twice. How it
combines with other settings:

- Custom `[ui.sidebar.agents] rows` or `rows_by_agent` win. The shortcut
  never edits them and does nothing for the agents they cover: add
  `status_message` to those rows to show the message. A row set that equals
  the defaults counts as the defaults. The token shows the message whether
  or not the shortcut is on.
- `compact_sidebar` draws one fixed line per agent and ignores
  `[ui.sidebar.agents]` rows, so the token has no effect there. The shortcut
  does: the message is the last ` · ` segment of an ordinary row, after the
  tab and machine, and truncates with the row. Hidden worker rows keep only
  their name there.
- An agent with no message keeps today's text.

There is one deliberate exception to "no inferred status": **Waiting**, an
overlay that stands in for a shown `Idle` — and, for Claude Code, a shown
`Working` — never a core word, never a core state change, and no agent's
record maps to it. While evidence says an agent's own turn is quiet but work
it started still runs, the shown status presents as `waiting`. In one line:
`◌ waiting` comes from a process check every few seconds and Claude Code's
own session file. The evidence, per eligible terminal (live, a foreground
pid, a current `idle` or `done` effective word, or `working` for an agent
with an exact entry below — never blocked, error, unknown, finished or
lost):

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
  `machine.exec`, retried every 30 s if it fails), where a parse whose `pid`
  equals the foreground pid and whose `status` is `shell` means background tasks outlive the turn. Only
  `pid` and `status` are read; the file's other fields are never stored or
  shown. Claude Code keeps reporting `working` while its background shells,
  monitors or sub agents still run after the turn (its message reads, for
  example, `2 shells still running`), so this entry also covers the
  `working` word, by the session file alone: `shell` shows Waiting, `busy`
  (the turn itself still runs) keeps Working. It applies to the root record
  and to a winning background record alike, for example a `done` root with
  `working` task records. Agents without an entry — including Devin, Codex, Cursor Agent,
  agy and OpenCode — get the process layer only; nothing about them was
  verified as a wire-visible "waiting on sub agents" message.

A verdict is dropped the moment its terminal stops matching the
fingerprint it was probed for — state word, foreground pid, incarnation or
winning record, and on a `working` word also the root record's state —
and re-probes on a two-speed cadence: ~3 s while the terminal has a
candidate shell, a Waiting verdict or a `working` word (so the row shows and
clears quickly), ~10 s once a listing found nothing. On a `working` word a
moved root message (Claude Code moves it to the task title when a new turn
starts, or from `2 shells` to `1 shell`) keeps the verdict shown and
re-probes at most once a second; the answer replaces it, so a new turn
shows Working within about a second and a shell count change never blinks. Probe calls are
bound to ~5 s, run off the event loop and share the operations opener; a
connection opens only when a cycle has an eligible terminal, and a method
the core does not offer turns its layer off quietly. Waiting never mutates
core state, seen state, attention or notifications: no status word maps to
it and it creates no alert. An unseen completion still shows `Done` until
visited (herdr's rule); once acknowledged, the same evidence overlays the
then-idle presentation. `Blocked` always wins over Waiting, and in the tab,
workspace, parent and rail aggregates a genuinely working agent outranks a
waiting one.

In the navigator (`Go to`), the `w` (`working`) filter lists waiting agents
too: Waiting is work still in flight, which `fold_idle_agents` also keeps out
of the idle group. The `i` (`idle`) filter lists only idle agents.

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
- Its status reads `done` as idle and `error` as `error` (urgent red, right
  behind `blocked`), and its parent's tab and space dots take the most urgent
  status of the parent and its workers. By priority, and in previous/next
  agent, a row ranks by the most urgent status among itself and its workers.
- Clicking it opens the worker in a popup over the current tab (see
  `keys.md`).

A worker whose parent is gone, closed, a popup or on another machine falls
back to its folder space instead.

## Spaces, tabs and titles

M2 groups terminals by `herdr.space`, falling back to endpoint plus full cwd.
Only the cwd basename is displayed, or the name of the repository the cwd is
in once hc-tui knows it: `acme` for `~/src/acme/web` and for a linked worktree
of it. A name given to the space always wins. Identical basenames with different paths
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

## Workspace branch without repository facts

A core that advertises `repository_facts` (the fork) supplies each workspace's
branch, and hc-tui shows it as the core reports it ([parity](parity.md)). On a
core that does not (official `hc`), hc-tui asks Git itself, the way the Herdr
app does, so the same session shows the same branch on every client:

- **The folder:** the terminal's `foreground.cwd`, else its `cwd`.
- **The command:** `git -C <folder> rev-parse --path-format=absolute --show-toplevel --git-dir --git-common-dir --abbrev-ref HEAD`,
  read-only. For a branch (not a detached HEAD) a second read-only command follows,
  `git -C <folder> rev-list --left-right --count HEAD...@{upstream}`: the probe sends no other command. Both run through the core's `machine.exec`; the
  `on` field routes it to the terminal's machine (unset for the connected
  core's own, so with `--remote` it runs on the SSH/core host, never on the
  client). One probe (the two execs) per machine and folder covers every terminal there.
  `--path-format=absolute` requires Git 2.31+; older hosts fail with an
  unknown-option error and leave both branch and worktree grouping blank.
- **The branch and worktree identity:** the fourth line is the branch (`HEAD`
  when detached, leaving the branch blank), and the three lines before it
  (`top`, `git_dir`, `common_dir`) derive whether the checkout is a linked
  worktree (`git_dir != common_dir`) and group linked worktrees under their
  main checkout in the spaces sidebar (matching the Herdr app's
  `[machine, common_dir]` rule). A main checkout's git dir is the common dir.
  Its folder's `.git` alone does not decide: a submodule and a
  `--separate-git-dir` checkout keep their git dir outside the folder and
  stay main checkouts. A folder that is not a repo, a repo without commits, a timeout, a
  dropped connection, a machine that is unknown, down or needs an update, Git
  that fails to start, and an exec that is denied or not offered all leave
  both blank, exactly like an absent fact. There is no notice, no visible
  retry, and the output is never logged or shown.
- **Ahead/behind:** the `rev-list` prints two counts, `ahead<TAB>behind`
  (herdr's `git_ahead_behind_between`, using Git's own `@{upstream}` instead of
  herdr's refspec mapping), shown as `↑N ↓M` in the sidebar. Exactly two
  whole numbers on a clean exit count; no upstream, any failure or timeout,
  or other output leaves the counts blank, silently. Blank is unknown and
  differs from an in-sync `(0, 0)`. A counts failure never blanks the branch.
  A detached HEAD asks nothing. The counts fill only where the core's facts
  do not apply, like the branch.
- **The home folder:** without `--remote`, the core runs on this computer,
  so a terminal on the core's own machine whose folder is this client's
  `$HOME` shows no branch and is never asked, like the Herdr app
  (`folder_info`): a home kept under Git does not label every new shell.
  With `--remote`, the client's home says nothing about the core's machine
  and nothing looks the remote home up, so a terminal there is asked like any
  other folder. Terminals on other machines are asked in their home too, as
  the Herdr app does for remote folders.
- **Which terminal:** the selected terminal's answer when it is in the
  workspace, else the first member's with an answer, the same rule as the
  core's facts. (The Herdr app uses the active tab's focused terminal.)
- **When it asks:** when a terminal first shows up or its folder changes, when
  a command in front of the shell or an agent's turn ends (`turn` goes up), and
  once a minute while the folder is a repo or Git could not say. Git's own
  "not a git repository" stops the minute fallback until one of the other
  triggers. These run on core publishes and one armed deadline, never per
  frame; the exec runs off the event loop, bound to ~5 s.
- **Gating:** nothing is asked when the connected core advertises
  `repository_facts`, or for a terminal whose record carries `repository` (a
  fork machine behind an official core). Another member of the same workspace
  without `repository` can still be asked, but the workspace keeps the core's
  value and the probed answer is ignored.
  Only an answer that holds for the whole connection turns a machine off: a
  core without `machine.exec` (not offered, or `unknown_method`), exec
  `denied` to this client, or `invalid_params` for the probe's fixed request.
  Such a machine gets no further request on that connection, and its folders
  drop out of the minute fallback; after a reconnect it is asked again only
  on a folder change or a finished command or turn. Any other error
  (`machine_unknown`, `unavailable`, `needs_update`, `spawn_failed`,
  `internal`, `cancelled`, a timeout or a dropped connection) says how the
  machine is now: it stays blank and is asked again on the next trigger, the
  minute fallback included, with no faster retry. Each machine is asked on
  its own, over the one shared connection, so a machine that hangs until the
  ~5 s bound never delays another machine's branch. The worker connects only when there is
  a terminal to ask about.

hc-tui derives branch, ahead/behind counts, linked-worktree grouping and, in
this fork, the name of a space no one named from the answer. When a
repository has both a main checkout and at least one linked worktree open on
the same endpoint (from `repository_facts` on fork `hc` or `branch_probe` on
official `hc`), linked worktrees nest under the main checkout with `├`/`└`
tree connectors, `Collapse`/`Expand` toggles, and collapsed parent status
aggregation, matching `herdr-app`.

## Attention, seen state and order

Herdr's display priority is `Blocked > Done > Working > Idle > Unknown`;
hc-tui inserts Error between Blocked and Done, and the Waiting overlay between
Working and Idle (it never outranks real work, even where it stands in for a
reported `working`). Workspace and tab aggregates use that priority. The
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
With several machines, or with `compact_sidebar`, the sidebar keeps its two
panels.

The priority sort uses the activity chronology and deterministic receipt
rule below. Chrome choices the user makes by hand — the sort toggle,
sidebar width, section split, collapse state, machine-section collapses,
workspace group collapses and folded agent-panel spaces — persist per endpoint under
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

### Active machine banner and placeholder

Only a remote machine can show either; the local machine never does.

- **Banner.** While the active remote machine is not Online (connecting,
  reconnecting, attention or disabled), `<glyph> <label> · <state word>` is
  drawn flush against the top right of the pane area on the surface0
  background, in the machine's state colour. Glyph, word and colour are the
  reference endpoint state's, so a down machine reads `attention` here even
  when its [sidebar badge](#machine-states) names the state. On mobile it sits on the row under the mobile header (the
  mobile switcher draws it on its third row), and under a config diagnostic
  when one shows; a notice card then sits below it. It is clipped to the pane
  area width, so a narrow terminal truncates the label and word instead of
  overlapping the sidebar. It disappears the moment the machine is Online
  again. It is not drawn while the placeholder shows (below). It never
  changes the selection or the focus.
- **Placeholder.** When the active remote machine is not Online and has no
  cached snapshot, the pane area shows grey `<label>: <state word>. Select a
  connected machine.` at its top left, clipped to the width, instead of a
  blank pane. A machine reaches this state when it drops and republishes no
  terminals: its sidebar rows go away while selection stays on it, and a
  machine missing from the projection counts as connecting. The banner is
  hidden while the placeholder shows, so the placeholder is never drawn
  under or over it. On mobile the pane area starts under the mobile header,
  so the placeholder sits on the first row below the header. A config
  diagnostic card or notice card still draws over the pane area's top right
  and can clip it.

## Machine states

hc-tui only: a remote machine row's badge and the
[machines popup](keys.md#machines) say more than the reference endpoint states.

| Remote machine | Sidebar badge | Machines popup |
|---|---|---|
| Connected | `●` | `● online` |
| Connecting | `◐ connecting` | `◐ connecting` |
| Needs a login | `! needs login` | `! needs login` |
| Unreachable or any other down state | `· unreachable`, in grey | `· unreachable`, in grey |

A label is clipped to make room for the state. A sidebar too narrow for the
state's words shows `! error` instead.

An unreachable machine may only be waiting for you, for example in
[Tailscale SSH check mode](keys.md#machines). `Enter` on it in the machines
popup, or **Log in** in the [machine menu](#machine-menu), runs the login.
**Connect** in that menu only dials.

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

hc-tui only: a remote machine that is not online also offers **Log in**,
unless it was added with `--via` (**Connect** covers those) or hc-tui's own
link to the core is down. It does what `Enter` does on that machine in the
[machines popup](keys.md#machines), without opening the popup: it runs the
login in a popup terminal, and `hc machine login` connects the machine. A
successful login closes the terminal and puts you back where you were; a failed
one stays open until you press `Enter`.

The `new workspace` action (binding and the `+ new` footer row, and the
mobile switcher's new-workspace row) creates on the active machine. When the
sidebar has a highlighted row — the Navigate or mobile picker's selected
workspace — the action creates on that row's machine instead, so the picker
can aim a new workspace at any connected machine without opening its menu.

## Sidebar folding and pinned agents

Sidebar organization controls under `[ui]` can be set in `config.toml`; in this fork all of them are off by default (upstream turns helper folding and pinned agents on):

- **`fold_worker_helpers`** (default `false`; requires `nest_worker_terminals = true`, `agent_panel_sort = "spaces"`, and no active view filter): parents with nested descendants start folded. Non-`Blocked` descendants collapse into a clickable `▸ +N helper` / `▸ +N helpers` summary row, while `Blocked` descendants peek through with coherent tree connectors. When all helpers are `Blocked`, the summary row is omitted and a right-aligned `▸` chevron appears on the parent's first row; expanded parents keep a `▾` chevron. Clicking the summary row or chevron toggles expansion without activating the parent row, clicking elsewhere on the parent row activates it normally, and per-endpoint overrides persist in chrome preferences (`expanded_agent_helpers` and `remote_expanded_agent_helpers`). Newly spawned non-`Blocked` helpers stay folded under an already folded parent.
- **`fold_idle_agents`** (default `false`; active when no view filter is set, in both `spaces` and `priority` modes): partitions `Idle` agents into a trailing `▸ idle N` / `▾ idle N` group, omitted when `N == 0`. When `nest_worker_terminals` is enabled, partitioning happens at the depth-0 subtree boundary so an idle parent with a non-`Idle` descendant stays in the active list; space headers with no remaining active entries are suppressed. Manual toggles persist in `agent_idle_group_expanded`.
- **`pinned_agents`** (default `false`, active when no view filter is set in single- and multi-endpoint expanded panels): moves pinned agents to a collapsible `▾ pinned N` / `▸ pinned N` group at the top of the agents panel (omitted when `N == 0` or only stale IDs exist, defaulting expanded unless manually toggled in `agent_pinned_group_expanded`). Pinning takes precedence over `fold_idle_agents` so pinned all-`Idle` subtrees stay in `pinned`. When `nest_worker_terminals = true`, pinning or unpinning a nested child resolves to its enclosing depth-0 subtree root and moves the full subtree together while preserving `fold_worker_helpers` peek-through and coherent connectors; when flat (`nest_worker_terminals = false` or `priority`), rows pin individually. Per-endpoint pins persist in `pinned_agents` and `remote_pinned_agents`. Toggle via header click, agent right-click (**Pin agent** / **Unpin agent**), footer `menu` (`pin agent` / `unpin agent` and `toggle pinned agents`), or `[keys]` actions `toggle_pin_agent` / `toggle_pinned_agents`.
- **`workspace_tab_rows`** (hc-tui only, default `false`): adds child rows under each workspace in the `spaces` and `machines` trees, after the workspace's own rows (and its branch line). A workspace with two or more tabs, or a tab holding two or more visible agents lists every tab on its own row with the tab's status icon, and under a tab with two or more visible agents one row per agent with that agent's status, named by its pane name, else its title, else its app name, else its pane id, so agents of one app are told apart by their titles. Hidden worker popups get no row but still count in their tab's status; a tab with no agent shows `·`. The workspace's active tab is bold. In the workspace you are in, the focus background moves from the workspace row to the child row of the focused place: the focused pane's agent row when its tab lists agents, else the active tab's row, as wide as the workspace highlight; the workspace row keeps its bold name. A workspace without child rows, or whose focused row was cut off, keeps the background on its own row, and other workspaces' active tabs stay bold without one. Rows use `├` / `└` connectors and nest one level deeper under worktree children. A workspace with linked worktrees listed below it draws a `│` rail beside its own rows, so the worktrees read as its siblings, not as tabs. Rows dim with their workspace on a machine that is not online. A collapsed worktree group lists the parent's own tabs, plus those of its focused child, and a collapsed machine shows none. The rows add to their workspace's height, so the list scrolls when they do not all fit; when one workspace's rows would not fit the sidebar on their own (in the `machines` tree, with their machine's heading above them), they end with a `+N more` row. Clicking a tab row focuses that tab, an agent row its pane, and `+N more` the workspace, on local and remote machines. It applies only to the expanded sidebar, not to `compact_sidebar`, the collapsed strip or `"rail"`, or the mobile layout.
- **Reveal without render-time mutation:** rendering indicates focus inside a folded subtree, collapsed `pinned` header, or collapsed `idle` group without modifying saved preferences. Explicit keyboard navigation (`NextAgent`, `PreviousAgent`, `FocusAgent`) unfolds the `pinned` group, `idle` group, and non-urgent (`!Blocked && !Error`) helper ancestors as needed without spuriously expanding `idle` or a collapsed source space for pinned targets, while navigating to a peeking `Blocked`/`Error` helper leaves non-urgent siblings folded.

## Compact sidebar

Opt-in settings under `[ui]` enable the high-density desktop sidebar layout and space identity marks while keeping the baseline layout byte-for-byte unchanged when `compact_sidebar = false`:

- **`compact_sidebar`** (defaults to `false`): switches both the single-endpoint and expanded multi-endpoint sidebars to single-line rows (`row_gap = 0`) separated cleanly from a dedicated 1-row bottom footer.
  - **Header and footer:** the top `spaces` / `machines` heading includes `+` (left of `«` when the search bar is hidden, flush right otherwise) and omits the running version string. The bottom footer displays the active machine on the left (`Local` in single-endpoint mode) and `menu` on the right, prefixed by a `● ` indicator when an update or restart is ready.
  - **Single-line space rows:** indented worktree children render with `└` / `├` connectors and strip an automatic leading `worktree/` prefix when no custom space label is set; branch labels align right and drop on auto-labeled worktrees or narrow sidebars so space names keep priority, and parent groups place their `▸` / `▾` toggle chevron immediately left of the status dot.
  - **Agents divider, header, and counts:** a full-width rule separates `spaces` from `agents` with `agents {N}` (or `{filter} {N}` when filtered) on the left and `{M} blocked` on the right whenever `M > 0` and width permits. `N` and `M` count all agents in the rendered panel scope, including folded helpers, idle agents, and pinned rows; clicking `agents {N}` toggles the sort mode when unfiltered.
  - **Single-line agent rows and client-observed status age:** ordinary rows show the bold space label, optional ` · <tab>` (when a space has multiple tabs or a custom tab label), and ` · <machine>` when multiple endpoints are ungrouped; hidden worker popups show tree connectors and the worker name. On `hc v0.1.23+`, root terminal `status_ms` hydrates initial attach, core reconnect, and updated server timestamps (`<1m`, `{m}m`, `{h}h`, `{d}d`) left of the status dot or helper chevron, clamping forward remote clock skew up to 60 s to `<1m`, omitting ages when skew exceeds 60 s, age exceeds monotonic uptime, or status is `Unknown`, and leaving named sub-agent rows without inherited root timestamps; when `status_ms` is absent or unchanged across a transition (pre-`v0.1.23` cores, completion acknowledgement, or client-side overlays), client-side monotonic tracking stamps transitions observed after attachment with no idle minute rollover timer, keeping `compact_sidebar = false` unchanged and composing with `fold_worker_helpers`, `fold_idle_agents`, and `pinned_agents`.
- **`sidebar_search_bar`** (defaults to `false`, active only when `compact_sidebar = true`): prepends a 1-row `/ Search` bar at the top of the compact sidebar alongside the collapse `«` button. When `[keys] goto` is bound and fits cleanly without overlapping `/ Search` or `«`, its key label renders right-aligned inside the bar; left-clicking the search bar opens the jump overlay directly (including through an open worker popup).
- **`space_identity_marks`** (`"none"`, `"color"`, or `"letter"`, defaults to `"none"`, active in expanded sidebars only when `compact_sidebar = true`; folded `"rail"` always uses marks, mapping `"none"` to `"letter"`): prepends a 1-cell space-identity mark plus 1-space separator to top-level single-line workspace rows and top-level or flat agent rows across `spaces`, `pinned`, `agents`, `idle`, and multi-endpoint panels (using deterministic 64-bit FNV-1a hashing over the trimmed lowercase label or fallback `workspace_id` across six non-red theme accents (`teal`, `blue`, `mauve`, `peach`, `green`, `yellow`)). Linked worktree children, nested worker helpers, `▸ +N helper(s)` summary rows, endpoint/space/section headers, non-compact expanded sidebars, and mobile items omit marks. `"color"` draws a `▪` accent square preserving row selection/drag/focus backgrounds; `"letter"` draws a bold 1-cell uppercase glyph chip (`A`–`Z`, `0`–`9`, any single-character uppercase expansion with display width 1, or `?` fallback) inverted on the mark fill (or `REVERSED` on `Color::Reset` in `terminal` / low-contrast palettes); both `"color"` and `"letter"` marks dim to `overlay0` with `DIM` on stale unreachable endpoints. Narrow rows drop marks when fewer than 3 content columns remain and drop elapsed age when fewer than 4 columns remain after the mark, always keeping chevrons and the flush-right status dot intact; unrecognized config values record a `[ui]` diagnostic without aborting startup.

## Collapsed sidebar modes

- **`sidebar_collapsed_mode`** (`"compact"`, `"hidden"`, or `"rail"`, defaults to `"compact"`): selects how the collapsed desktop sidebar renders regardless of `compact_sidebar` (`"compact"` keeps the 4-column baseline strip; `"hidden"` reserves 0 columns and spans the pane full width; mobile layouts always ignore it). Unrecognized values record a `[ui]` diagnostic, mark `"ui"` invalid on live reload, and fall back to `"compact"`.
- **5-column folded rail (`"rail"`):** reserves `5` columns (`4` content columns plus the col-`4` `│` divider, clamped below terminal width on ultra-narrow viewports) split cleanly into top controls (`»` toggle, `/` search jump, top hairline at `height >= 5`), workspace/machine list (`+` new-workspace row at bottom when `mouse_capture = true` and height permits; multi-endpoint machine rows `▸L`/`▾L` and `1`-based remote indices `▸2●`/`▾2◐` clipped before col-3 status glyphs), agents panel (`N!`/`99+!` blocked summary, collapsible `▸{mark}` space headers, pinned `*N` and idle `○N` groups, `▸+N`/`+99+` helper summaries, `▏` focus indicator, `├`/`└` tree connectors for linked worktree children and nested worker helpers, and flush-right status glyphs), and bottom footer (`≡` global command launcher at `height >= 3`, footer hairline at `height >= 6`). Under narrow or short viewports, content width `3` omits col-0 `▏`, width `2` omits the col-2 spacer, width `1` renders only the status glyph, and `middle.height < 4` hides the agents section.
- **Marks, stale dimming, badges, and mouse input:** folded rail rows draw `"letter"` chips for both `space_identity_marks = "none"` and `"letter"`, and `"color"` `▪` tiles for `"color"`, while stale unreachable endpoints dim col-0 `▏`, connectors, and status glyphs to `overlay0` (`DIM`) without obscuring letter chips. `UpdateBadge` highlights `≡` (or falls back to `»` when `height < 3`). Wheel scrolling omits scrollbar columns and stays bounded cleanly; pointer hits support popup click-through and collapse/focus actions when `mouse_capture = true`, while `!mouse_capture` preserves only the `»` toggle hit.
