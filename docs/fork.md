# The terminal UI in this tree

This fork of herdr-core carries a terminal UI, `hc-tui`, next to the core. The core is unchanged:
`hc` still draws nothing and still owns every terminal. `hc-tui` is one more client of it, like the
desktop app, and the two share spaces, tabs and seen state through the core.

## Where the code comes from

| Part | Source |
|---|---|
| `crates/herdr-core`, `crates/ghostty-vt` | [herdrdev/herdr-core](https://github.com/herdrdev/herdr-core), unchanged |
| `crates/hc-proto`, `crates/hc-vt`, `crates/hc-tui`, `docs/tui` | [followcat/hc-tui](https://github.com/followcat/hc-tui) at `9aa5920` (v0.1.27), itself a port of the Herdr v1 terminal UI |
| The changes below | the [Kurisu0306/herdr](https://github.com/Kurisu0306/herdr) fork of Herdr v1 (`fork-0.9.5-3`) |

All four projects are Apache-2.0. `crates/hc-tui/NOTICE.hc-tui` is hc-tui's own notice. Files
with derived code name their source in a header comment.

Two things changed when hc-tui moved in:

- `hc-vt` links the libghostty-vt that `crates/ghostty-vt` already builds, so the tree compiles
  Ghostty once. hc-tui's own build script is gone.
- The three crates keep hc-tui's formatting (`rustfmt.toml` in each crate).

`hc-tui --version` prints the hc-tui version this tree is based on and the fork release, as in
`hc-tui 0.1.27 (fork-0.1.27-7)`. The fork release is the `crates/hc-tui/FORK_VERSION` file.

## What this fork adds to hc-tui

These are the sidebar changes of the Herdr v1 fork, carried over to the new core.
[Sidebar](sidebar.md) has the exact rules.

- **Grouped agents by default.** The agents list is sorted by space and grouped by space name.
  Spaces that share a name are one group. A header appears only when the agents span two or more
  groups.
- **Folding.** The control at the right edge of a header folds its space: `▾` when open, `3 ▸`
  when three agents are folded away. Only the control folds. Folds are saved per machine by space
  name. Folded agents leave the list, the agent keys and the agent numbers.
- **Space chips.** Under the `agents` title: `all`, then one chip per space with agents. A chip
  narrows the list and agent navigation to its space until it is clicked off. Never saved.
- **State age.** Each agent row ends with how long ago its status changed (`now`, `5m`, `3h`,
  `2d`), from the core's `status_ms`.
- **Tree sidebar.** `[ui.sidebar] layout = "tree"` shows one list: each space once, its agents
  beneath it.
- **`agent_icon` token.** A one-cell mark for the agent (`✳` Claude, `❂` Codex, `✦` Gemini,
  `π` Pi, `◆` otherwise) in the status colour, for use in `[ui.sidebar.agents] rows`.
- **Title-first agent rows.** The default rows lead with the session title and spell out the
  status only when it is done, blocked or in error.
- **Failed agents.** An agent that reports `error` shows a red `!` and the word, and its space,
  tab and chip show it too. Upstream draws it as a quiet, unknown one.
- **Why an agent stopped.** A blocked or failed agent gets a line with its message or what it
  waits for. In your own `rows`, the `state_reason` token places it.
- **Out of view.** A list too long for its panel ends with how many entries are above and below,
  and marks a side that hides an agent waiting on you.
- **Go to.** `e` lists the failed agents, a search marks what it matched and also looks in the
  reasons, and the footer has the selected agent's whole reason.
- **Hibernated agents**, **Git details on the official core**, **an output queue** and
  **`import-herdr`**: see the sections below.
- **Mobile switcher.** It names the chosen space (`agents · name`), leaves folded agents out and
  offers `× show all spaces`.

### Git details on any core

Upstream hc-tui shows a space's branch, its commits ahead and behind, and its repository's name
only on a core that supplies repository facts, which the official core does not. Here, for any
terminal whose record carries none, hc-tui asks the terminal's own machine: one short read-only
`git` script per directory, run through the core's `machine.exec` about every ten seconds. The
answer fills the same model a core's facts would, so the rows, labels and menus read it the same
way. Nothing runs on the machine you are viewing from, nothing is fetched, and a partial clone's
divergence is left unknown. A core that does supply facts is never asked twice.
`HC_TUI_NO_GIT_PROBE=1` turns the probe off.

### Hibernate and wake

An agent you do not need for now can be hibernated instead of closed. hc-tui notes how to resume
its session, stops the agent, and leaves the pane's shell: the pane keeps its place, its
directory and its scrollback, and costs one idle shell. Waking types the resume command
(`claude --resume <id>`, `codex resume <id>`, `agy --conversation <id>`, …) into that shell.

- **Where.** `Hibernate` and `Wake` in the agent row's menu, `Hibernate agent` and `Wake agent` in
  the pane's menu, and the `toggle_hibernate` key (unbound by default; the same name as in the
  Herdr v1 fork, so one config serves both).
- **In the agents list.** A hibernated agent keeps its row: a `☾`, the session title it had,
  `hibernated`, and how long ago, dimmed, after its space's running agents. It never makes its
  tab or space ask for attention.
- **What is kept.** The note is the `herdr.hibernated` label on the terminal, so it survives a
  core restart and every client sees it. If you start an agent in the pane by hand, the pane is
  that agent's again.
- **When it is refused.** An agent that is working or waiting for an answer; an agent hc-tui has
  no resume command for; a session it cannot find (Claude Code's is read from
  `~/.claude/sessions/<pid>.json`, Codex's from the rollout file the process holds open, the
  Antigravity CLI's from the `presence/<conversation>.lock` it holds open); and an agent that is
  the terminal's own program rather than one started from its shell, since stopping it would
  close the pane.
- **A shell that asks first.** A shell started on the day oh-my-zsh's update check is due stops
  at `Would you like to update? [Y/n]` before its first prompt, and would take the first
  character of the resume command as its answer. Waking answers `n` and waits for the prompt
  before it types.
- **Flags that come back.** The Antigravity CLI takes its model and settings from its command
  line, so its resume command keeps the flags it was started with
  (`agy --model … --conversation <id>`), without any that named another conversation or sent a
  first prompt. The other agents resume plainly.

The Herdr v1 fork stops the pane's shell too and starts a new one on wake. Here the shell stays,
because a terminal in hc is one program: ending it would remove the pane.

### A host that stops reading

hc-tui wrote each frame to the terminal from the same loop that handles keys and clicks. When
the host stops reading — code-server pauses a terminal once its browser falls 100000 characters
behind — that write blocked, and input piled up until the host resumed. Writes now go through an
ordered queue that a second thread drains. While earlier output is pending the loop skips
frames and draws the latest state once the queue drains; a failed write forces a full repaint;
and on exit a host that is still not reading is given two seconds before raw mode is left
without the restore sequences.

### A host that forgets its input modes

hc-tui asked the host for bracketed paste, focus reports, the keyboard protocol and mouse
reports once, at startup. A host that rebuilds its terminal can come back without them. hc-tui
now asks again whenever the host reports a resize or that it gained focus, as Herdr v1 did.

### A paste typed as keys

Some hosts type a paste instead of bracketing it: one key per character, each newline an
`Enter`. A code-server extension that sends the clipboard with `sendText` does. Such a paste
showed `Pending terminal input exceeded the bounded queue` a few hundred characters in and lost
the rest. Keys outrank everything else in the loop, and while more were waiting the loop never
stopped for the task that writes them to the terminal, nor read its reports; the queue behind
that task filled up. A key now gives way to one round of those reports, and the loop lets the
writer run once its queue is full, so every character arrives.

It still arrives as keys. The program in the pane cannot tell it from typing and may take an
`Enter` in it as the end of a message, so the fix for a split paste is in the host: make it
paste with the terminal's own paste command.

### Moving over from Herdr v1

`hc-tui import-herdr` reads Herdr v1's `session.json` and creates the same session on this core:
the same spaces (named for their repository, as v1 names them), tabs and splits, a shell in each
pane's directory, and each pane that held an agent session hibernated. Nothing is started, so
an import never launches every agent at once and never resumes a session its v1 pane still
holds.

```sh
hc-tui import-herdr --dry-run   # print what would be created
hc-tui import-herdr             # create it on the running core
```

Run it while Herdr is still open. The snapshot holds each pane's directory and, for most agents,
its session; the running server adds each pane's title (`herdr pane list`), and the agents' own
processes give the session of an agent v1 saved none for. Then stop Herdr, open hc-tui, and wake
agents as you need them. `--from <file>` reads another snapshot, `--session <name>` picks the hc
session, and `--no-live` uses the file alone. The core must already be running: an import never
starts one. Scrollback is not carried over.

An import adds only what the core does not have, so it can be run again while you still work in
Herdr. An agent session that is already here, hibernated or running, is left out. In a space the
core already shows under the same name, the remaining tabs join that space, and a tab left with
only shells is left out, since its shells came over before. A space the core does not show comes
over whole. `--dry-run` prints exactly what a run would add.

Defaults that differ from upstream hc-tui:

| Key | hc-tui | This fork |
|---|---|---|
| `ui.agent_panel_sort` | `priority` | `spaces` |
| `ui.agent_panel_space_headers` | `false` | `true` |
| `ui.status_indicators` | `dots` | `symbols` |
| `ui.sidebar.agents.rows` | state icon, machine, space, tab / agent | state icon, title / agent, status when done, blocked or in error / reason |

The default theme's current-row background and separator lines are one step lighter than
upstream's, which are exactly the background of a terminal that uses Catppuccin Mocha itself.

Behaviour that differs from upstream hc-tui:

- A header's fold control is at its right edge, and the rest of the header does nothing. Upstream
  folds on a click anywhere on the header line and draws the chevron on the left.
- Folds are keyed by space name, not workspace id, so same-named spaces fold together.
- Moving to an agent never unfolds a space. Upstream unfolds the target's space; here a folded
  agent is not a target.
- With several machines a header reads `machine · space`.
- The update check and `--upgrade` are off. They point at upstream's releases, which would
  replace this build with one that has none of the changes above. `prefix+u` says the build is
  up to date, and `hc-tui --upgrade` refuses and says why.

The configuration is still Herdr's `~/.config/herdr/config.toml`. To get upstream's look back:

```toml
[ui]
agent_panel_sort = "priority"
agent_panel_space_headers = false
status_indicators = "dots"

[ui.sidebar.agents]
rows = [["state_icon", "machine", "workspace", "tab"], ["agent"]]
```

## What a Herdr v1 user should know

- **Status comes from the program.** The core reads status only from OSC 7501. It does not read
  the screen, so an agent that does not report has no status and is not in the agents list.
  [Core compatibility](compatibility.md) lists what else differs between cores.
- **Spaces are shared with the desktop app.** hc-tui reads the app's `herdr-app` document and the
  `herdr.space` and `herdr.tab` labels, and keeps its own splits and focus in a document named
  `hc-tui`. Arrange spaces in either client.
- **The keys are Herdr's.** The prefix, modes and bindings are the v1 ones. See [keys](keys.md).

## Install a release

Each `fork-*` release on [the fork's Releases page](https://github.com/Kurisu0306/herdr-core/releases)
has three archives: `hc-tui-macos-aarch64.tar.gz`, `hc-tui-linux-x86_64.tar.gz` and
`hc-tui-linux-aarch64.tar.gz` (the Linux builds are static), with `sha256sums.txt`.

```sh
curl -fsSL https://github.com/Kurisu0306/herdr-core/releases/latest/download/hc-tui-macos-aarch64.tar.gz \
    | tar -xz -C ~/.local/bin hc-tui
```

`hc-tui` needs `hc` on `PATH`. The core is unchanged here, so the official one works. To update,
run the same command again.

To publish a release, raise `crates/hc-tui/FORK_VERSION` and push a tag of the same name.
`.github/workflows/tui-release.yml` builds the archives and creates the release.

## Build and run

You need Rust, Zig 0.16 and the Ghostty submodule, as for the core.

```sh
git submodule update --init --depth 1
cargo build --release -p herdr-core -p hc-tui
target/release/hc-tui
```

`hc-tui` starts a local core when none is running; it looks for `hc` on `PATH`. Install the core
this tree builds as `hc`, or the official one.

## Checking a change

```sh
cargo test -p hc-proto -p hc-vt -p hc-tui
HC_TUI_TEST_CORE=$PWD/target/debug/herdr-core \
    cargo test -p hc-tui --test real_core_smoke -- --ignored --test-threads=1
```

The tests run stub programs from the temporary directory, so `TMPDIR` must not be mounted
`noexec`.

`scripts/tui-smoke.py` starts a scratch core with four stand-in agents in two spaces, runs the
real `hc-tui` in a PTY and prints the screen as text. It can click and type:

```sh
cargo build -p herdr-core -p hc-tui --example parity_cells
scripts/tui-smoke.py wait:2 snap click:24,29 wait:0.4 snap
```
