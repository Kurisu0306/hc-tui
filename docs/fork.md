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
`hc-tui 0.1.27 (fork-0.1.27-1)`. The fork release is the `crates/hc-tui/FORK_VERSION` file.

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
  status only when it is done or blocked.
- **Mobile switcher.** It names the chosen space (`agents · name`), leaves folded agents out and
  offers `× show all spaces`.

Defaults that differ from upstream hc-tui:

| Key | hc-tui | This fork |
|---|---|---|
| `ui.agent_panel_sort` | `priority` | `spaces` |
| `ui.agent_panel_space_headers` | `false` | `true` |
| `ui.status_indicators` | `dots` | `symbols` |
| `ui.sidebar.agents.rows` | state icon, machine, space, tab / agent | state icon, title / agent, status when done or blocked |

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
