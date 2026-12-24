---
name: hc-tui
description: "hc-tui (terminal UI for hc): use when the user wants agents or worktrees laid out in a space, asks where an hc terminal appears in it, or wants its config or keys changed."
---

# hc-tui: how the person sees your terminals

hc-tui is a terminal client for `hc`. It draws what `hc` runs and has no
command for agents. Read `hc --skill` before any `hc` command: the installed
`hc` is the authority for its commands and flags, and this manual adds only what
hc-tui shows. The herdr-app window has its own manual (`herdr-app --skill`).
Your address is `$HC_TERMINAL_ID`. `hc-tui --skill` prints the copy that matches
the installed binary.

A *space* is the terminals that share one `herdr.space` label. A *tab* is one
`herdr.tab` value inside it. Terminals in the same tab are *panes*, side by side.

## Safe commands

Inspect with `hc ls` and `hc get <t>`. From hc-tui, run only `--version`,
`--help` and `--skill`. Bare `hc-tui` takes over the terminal and waits for a
person; inside an hc terminal it stops with `nesting is blocked`. The person's
client, their core and `hc-tui --upgrade` stay as they are.

## Place a terminal

hc-tui places a terminal by the first rule that fits:

1. The `herdr-app` document, when the person also runs herdr-app.
2. The labels `herdr.space=<name>` and `herdr.tab=<name>`.
3. Machine plus full working folder; the space shows the folder's last name.

A terminal started with `--cwd /path/to/app` already sits in that folder's
space. To place it elsewhere, copy the label values from a terminal there
(`hc get <t>` prints `labels`):

```sh
hc run --bg --name web --cwd /path/to/app --label herdr.space=<name> --label herdr.tab=<name> bun dev
```

Done when `hc get web` shows both labels. Labels make a visible tab, so set
them when the person asked to see the terminal. Give every terminal an
explicit `--name`.

A child you start from your own terminal has no placement. It shows as an
agent row in your space, with no tab; the person clicks the row to open it in a
popup. A child whose parent is gone falls back to its folder space.

Layout belongs to the person: the `hc-tui` and `herdr-app` documents hold it.
Change placement through labels. `herdr.title=<text>` sets the pane title;
`herdr.seen=<n>` is the person's acknowledgement, written by hc-tui only.

## Run a team in a space

Create a space, tab or worktree when the person asked for one. A readable
`herdr.space` value is the space's name and `herdr.tab` the tab's. A
32-character hex value is only an identity; the space then shows its folder.

```sh
hc run --bg --name a1 --label herdr.space=team --label herdr.tab=main <agent> "<task>"
hc run --bg --name a2 --label herdr.space=team --label herdr.tab=main <agent> "<task>"   # beside a1
hc run --bg --name r1 --label herdr.space=team --label herdr.tab=review <agent> "<task>" # own tab
```

`<agent>` is an interactive agent; delegate, wait and collect reports as
`hc --skill` describes. Each agent row shows the status the agent reports (OSC 7501);
`blocked` is visible to the person, so you need not relay it. Done when
`hc ls` lists every agent with a status. A missing status means the agent does
not report one.

## Give each agent a worktree

`hc` has no worktree commands. `hc exec` runs git, and `hc run --cwd` starts
the agent in the checkout. Use one space per task, named after it, and each
worktree nests under its repository with its branch:

```sh
hc exec git -C /path/to/app worktree add -b task-a /home/user/.herdr/worktrees/app/task-a
hc run --bg --name task-a --cwd /home/user/.herdr/worktrees/app/task-a \
  --label herdr.space=task-a --label herdr.tab=main <agent> "<task>"
```

Put the checkout where `Ctrl+B G` puts it: `<root>/<repo>/<slug>`.
- `<root>` is `[worktrees] directory` in the Herdr config, default
  `~/.herdr/worktrees`.
- `<repo>` is the repository's folder name.
- `<slug>` is the branch lowercased, each run of other characters becoming one
  `-` (`worktree/Fix Bug` is `worktree-fix-bug`).

herdr-app keeps case, `.` and `_` in that name. Name branches with lowercase
letters, digits, `-` and `/`, and both clients pick the same path.

Pass an absolute path inside the home of the machine that holds the checkout.
`hc exec` runs no shell, so a `~` from the config stays literal and git
creates a folder named `~`. Keep the checkout outside the repository.
Done when `git worktree list` shows the path and `hc get task-a` shows the
same `cwd`.

After the person accepts the work, stop and remove the agents' terminals as
`hc --skill` describes. Then run `git worktree remove <path>` and
`git branch -d <branch>`. Git refuses a dirty checkout and an unmerged branch; ask the person
before you force either. A done agent stays in the sidebar until you kill and
remove it. Done when `hc ls` and `git worktree list` no longer show them.

## Change the config

hc-tui reads the Herdr config: `~/.config/herdr/config.toml`, or the file in
`$HERDR_CONFIG_PATH`. Edit only the asked setting, then tell the person to press
`Ctrl+B Shift+R`. A broken section keeps its old value and the client reports
it. `hc-tui --help` lists the default keys; `Ctrl+B ?` shows the person's own.

A custom command bound in that config runs with `HERDR_ENV=1` and describes the
focused terminal in `HC_FOCUSED_TERMINAL`, `HC_FOCUSED_MACHINE`,
`HC_FOCUSED_SPACE` and `HC_FOCUSED_TAB`. Pass them to `hc` as addresses.
