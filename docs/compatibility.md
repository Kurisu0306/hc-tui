# Core compatibility

hc-tui runs on official `hc` (herdr-core) and on the followcat fork. Capabilities are read from each core's own
`hello`, so one sidebar can mix fork and official machines. When a capability is missing, that part of the UI is left
blank or uses a fallback. It doesn't cause an error or a retry loop.

The fork's own contract with its clients — every fact below and how to detect it — is
[docs/fork-features.md](https://github.com/followcat/herdr-core/blob/v0.1.22-followcat.1/docs/fork-features.md).
A version suffix is never a capability check: `hello.result.features` and field presence decide.

## Versions

- **Built and tested against:** official `hc` 0.1.23 (`d21484342a1431b018f41e753b328ad049983649`), the pin
  in [integration](integration.md), and the fork `0.1.22-followcat.1`.
- **Older official cores:** supported. Anything from 0.1.18 on works; a member or method a core does not know is
  simply absent and its feature stays off. Two examples: `events.subscribe`'s `docs` (0.1.21) is ignored by older
  cores, and `terminal.list`'s `machines` (always present from 0.1.21, omitted when empty before) reads the same
  either way.

| Feature | Fork `hc` | Official `hc` | On official `hc` |
|---|---|---|---|
| Protocol generation 1 (framed and plain) | yes | yes | Same |
| `repository_facts`: Git repo and branch in the sidebar | advertised | absent | Branch and linked-worktree grouping come from hc-tui's own read-only `git rev-parse --path-format=absolute --show-toplevel --git-dir --git-common-dir --abbrev-ref HEAD` through `machine.exec`, like the Herdr app ([sidebar](sidebar.md#workspace-branch-without-repository-facts)). Where exec is denied or not offered, the branch stays blank and workspaces remain ungrouped, looking the same as folders that are not repos. Ahead/behind counts come from a second read-only `git rev-list --left-right --count HEAD...@{upstream}` for a branch, blank when there is no upstream or on any failure. The workspace label uses the cwd folder. |
| `record_activity`: per-record completion ordinals | advertised | absent | Chronology uses `turn` and `herdr.seen` (below). |
| `os_hostname`: the machine's hostname | advertised | absent | The machine shows its `hello` name. |
| `quiet_human_release`: attach flag | advertised | absent | The flag isn't sent. |
| Agent status read from the screen | present | absent | Agents show a status only if they report OSC 7501. |
| `automatic_input`, `resize_notifications`: attach results | may be absent | present | Accepted. Unknown result fields are ignored. |
| `size_control`: ordered `SIZE_CONTROL` (kind 7, core -> viewer), `FACTS.size`, and core-owned mode 2048 geometry | absent | post-0.1.23 | Negotiated via `hello.features` (`size_control`) and `terminal.attach`. When confirmed, `SIZE_CONTROL` drives authoritative grid and leadership state (including same-size handoffs), passive layout changes report preferred size via `FACTS.size` without claiming control, ordinary resizes apply in place without replacement paints, and locally generated mode 2048 (`CSI 48;...t`) replies are suppressed. Older official cores and the fork fall back to the existing `resize_notifications`/inventory path, and fork `quiet_human_release` (kind 7, viewer -> core) coexists without conflict. |
| `automatic_input`: answers to image commands | may be absent | present | The VT's answer to a kitty graphics command goes out as `AUTOMATIC_INPUT`. Without it the answer is dropped, so it is never typed into the program; other terminal answers still go out as ordinary input. |
| `put_chunks`: `terminal.put_begin`/`put_chunk`/`put_finish` | advertised | absent until 0.1.21 | The image paste sends one `terminal.put`. |
| `events.subscribe` `docs` (named documents) | n/a | 0.1.21 and later | Not named: hc-tui reads every terminal, and naming documents alone silences terminal events (and returns empty terminal snapshots from 0.1.22). |
| `terminal.list`'s `machines` | n/a | 0.1.21 always sends it | An empty list means no machines; older cores omit it, which reads the same. |
| Peer-to-peer `network` machines, `blocked` / `inbound_only` / `needs_update` states, and `--hidden` (`temporary`) | absent | post-0.1.23 | Optional `MachineView` fields default cleanly on older cores. Down `network` machines trigger `machine.connect` instead of SSH `hc machine login`; `blocked`, `inbound_only`, and `needs_update` machines render their state badges without login/connect Enter actions; `--hidden` (`temporary: true`) machines stay hidden from the sidebar, machines popup, and pickers unless a terminal on that machine is explicitly focused. |
| Rootless `blocked` child status records | n/a | post-0.1.23 | When `status` is absent and a child record reports `blocked`, hc-tui surfaces `Blocked` and forwards `status_ms` for elapsed-age display. |
| `terminal.send` error kind `cancelled` | n/a | 0.1.21 and later | Older cores never send it; when it arrives the send is reported as refused, nothing was typed. |
| `restore_screen`, `restart_environment` | n/a | 0.1.21 (config, capability) | Not used: hc-tui keeps its own lost-terminal placeholder and offers no core restart. |
| Unknown fields and event kinds | n/a | possible | Ignored. Optional fields stay `None`, and unknown kinds are skipped. |

## Done and unseen without `record_activity`

- On the fork, each record has a completion ordinal. Sidebar ordering and the done badge compare those ordinals.
- On official `hc`, the core keeps a per-terminal `turn` that goes up when the root status leaves `working`. Turns are
  never compared across terminals.
- `herdr.seen` is a shared label holding the highest turn any viewer has acknowledged. herdr-app reads it the same way.
  If `turn > herdr.seen` the terminal shows `Done`, otherwise `Idle`. Lowering the label marks it unread again.
- A terminal that reports `idle` without an earlier `working` turn shows no completion on official `hc`, because its
  turn is still 0. The official fallback only sees the root status going from working to idle or done. The fork can
  also record history per record.

## Test coverage

- `crates/hc-proto/tests/official_core.rs` uses a fake core with the fork features off. It covers terminals with no
  activity, missing Git and hostname facts, official attach flags, unknown fields and event kinds, and mixed machines.
- `crates/hc-tui/tests/real_core_smoke.rs` runs the real `hc-tui` binary in a PTY against `HC_TUI_TEST_CORE` and checks
  the rendered screen. It's opt-in, and CI runs it on the pinned official build. See [integration](integration.md).
