<div align="center">

<img src="docs/images/logo.svg" width="68" height="68" alt="hc-tui logo" />

<h1>hc-tui</h1>

<p>
  <strong>An unofficial terminal UI for coding agents on <a href="https://github.com/herdrdev/herdr-core">herdr-core</a> (<code>hc</code>).</strong><br/>
  Run Claude Code, Codex, Gemini, Cursor, Devin, OpenCode, and Antigravity locally, inside Docker containers, on headless servers, or over plain SSH.
</p>

<p>
  <a href="https://github.com/followcat/hc-tui/releases/latest"><img src="https://img.shields.io/github/v/release/followcat/hc-tui?style=flat-square&color=89b4fa&labelColor=1e1e2e" alt="Latest release" /></a>
  <a href="https://github.com/followcat/hc-tui/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/followcat/hc-tui/ci.yml?branch=main&style=flat-square&label=CI&color=a6e3a1&labelColor=1e1e2e" alt="CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-cba6f7?style=flat-square&labelColor=1e1e2e" alt="Apache-2.0 License" /></a>
  <a href="#install"><img src="https://img.shields.io/badge/platforms-Linux%20%7C%20macOS-94e2d5?style=flat-square&labelColor=1e1e2e" alt="Linux and macOS" /></a>
  <a href="https://followcat.github.io/hc-tui/"><img src="https://img.shields.io/badge/website-followcat.github.io%2Fhc--tui-f9e2af?style=flat-square&labelColor=1e1e2e" alt="Website" /></a>
</p>

<p>
  <a href="https://followcat.github.io/hc-tui/">Website</a> &nbsp;&middot;&nbsp;
  <a href="#in-action">Demos</a> &nbsp;&middot;&nbsp;
  <a href="#install">Install</a> &nbsp;&middot;&nbsp;
  <a href="#features">Features</a> &nbsp;&middot;&nbsp;
  <a href="#usage">Usage &amp; Keys</a> &nbsp;&middot;&nbsp;
  <a href="#compatibility">Compatibility</a> &nbsp;&middot;&nbsp;
  <a href="#docs">Docs</a>
</p>

<br/>

<img src="docs/images/hc-tui.png" alt="hc-tui with a sidebar of spaces and agents alongside three split terminal panes" width="100%" />

<sub>Zero-config sidebar of local &amp; remote spaces, Git branches (<code>↑N ↓M</code>), linked worktrees, and live agent status messages beside a three-pane workspace — sharing spaces and tabs with Herdr.</sub>

</div>

---

> **This is a fork** of [followcat/hc-tui](https://github.com/followcat/hc-tui), merged with its releases. It groups and
> folds agents by space, hibernates and wakes them, and imports a Herdr v1 session.
> [What this fork changes](docs/fork.md) lists the differences and
> [how to install it](docs/fork.md#install-a-release); the rest of this page is upstream's.

## In action

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/quick-preview.gif" alt="Quick Preview demo showing Ctrl+Click auto soft-wrapped code search, PNG diagram preview, and pure-Rust WAV audio waveform playback" width="100%" />
      <p align="center"><strong>Quick Preview: Code, Images &amp; Audio (<code>Ctrl+Click</code>)</strong> <em>(hc-tui only)</em><br/><sub>Inspect auto soft-wrapped code (<code>w wrap</code>) with line highlight &amp; <code>/</code> search, inline images (Kitty graphics or 24-bit half-block), and pure-Rust audio waveform playback locally or over SSH.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/html-preview.gif" alt="Zero-config HTML Quick Preview demo browsing embedded report figures in Gallery mode, structured headings and tables in Reader mode, and collapsed base64 HTML in Source mode" width="100%" />
      <p align="center"><strong>Zero-Config HTML Report Preview (<code>Ctrl+Click</code>)</strong> <em>(hc-tui only)</em><br/><sub>Browse embedded figures with section captions in <strong>Gallery</strong> (<code>←</code>/<code>→</code>), search structured outlines &amp; tables in <strong>Reader</strong> (<code>t</code>), inspect collapsed base64 in <strong>Source</strong> (<code>s</code>), or launch your host browser (<code>o</code>).</sub></p>
    </td>
  </tr>
</table>

<div align="center">
  <img src="docs/images/worktrees-tabs.gif" alt="Sidebar workspace tab trees, live agent status messages, linked Git worktrees, Alt+PageDown switching, Open Worktree modal, and SSH/P2P Machines popup" width="80%" /><br/>
  <strong>Tab Trees, Status Messages, Worktrees &amp; Machines (<code>Ctrl+B m</code>)</strong><br/>
  <sub>Click tabs &amp; multi-agent rows in the sidebar, switch workspaces with <code>Alt+PageUp</code>/<code>PageDown</code>, filter Git worktrees, and connect to SSH or peer-to-peer network machines.</sub>
</div>

---

## Install

```sh
curl -fsSL https://followcat.github.io/hc-tui/install.sh | sh
```

Installs `hc-tui` into `~/.local/bin` without `sudo`, verifies the archive against the release's `sha256sums.txt`, and installs official `hc` if it isn't already present.

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>With <a href="https://mise.jdx.dev/">mise</a></strong>
      <pre lang="sh"><code>mise use -g github:followcat/hc-tui</code></pre>
      <sub>Bump later with <code>mise upgrade --bump github:followcat/hc-tui</code>.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>Upgrade an existing install</strong>
      <pre lang="sh"><code>hc-tui --upgrade</code></pre>
      <sub>Or press <code>Ctrl+B u</code> inside hc-tui to read release notes &amp; restart in place.</sub>
    </td>
  </tr>
</table>

| Platform | Target | Status |
|---|---|---|
| **Linux x86_64** | `x86_64-unknown-linux-musl` | Static binary &middot; daily driver |
| **Linux aarch64** | `aarch64-unknown-linux-musl` | Static binary &middot; CI verified |
| **macOS arm64** | `aarch64-apple-darwin` | CI verified &middot; live-tested on Apple Silicon with official `hc` |
| **macOS Intel** | `x86_64-apple-darwin` | CI verified (not yet tried on Intel Mac hardware) |

<details>
<summary>Pin a version, customize install directory, or skip installing <code>hc</code></summary>

```sh
curl -fsSL https://followcat.github.io/hc-tui/install.sh \
  | HC_TUI_VERSION=v0.1.56 HC_TUI_INSTALL_DIR=~/.local/bin HC_TUI_SKIP_CORE=1 sh
```

See [docs/install.md](docs/install.md) for checksum tools, package-manager safeguards, and uninstall instructions.

</details>

---

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Clickable File Links &amp; Quick Preview</h3>
      <p><em>(hc-tui only)</em> Hover with <code>Ctrl</code> (or <code>Super</code>) over OSC 8 <code>file://</code> links or plain paths (<code>src/app.rs:42-60</code>, <code>#L10-L25</code>, <code>sandbox:/...</code>, bare filenames, even soft-wrapped lines) for a live hint bar; <code>Ctrl+Click</code> opens an in-terminal preview across local or remote hosts:</p>
      <ul>
        <li><strong>Code &amp; text:</strong> async <code>file.read</code> / <code>machine.exec</code>, automatic soft-wrap (<code>w</code>), range highlighting, <code>/</code> search (<code>n</code>/<code>N</code>), <code>c</code> OSC 52 copy, <code>e</code> ephemeral <code>$EDITOR</code> on that host, and <code>o</code> custom <code>[ui] file_link_opener</code>.</li>
        <li><strong>Images:</strong> <code>.png</code>, <code>.jpg</code>, <code>.gif</code>, <code>.webp</code>, <code>.bmp</code> via full-res Kitty graphics or 24-bit TrueColor half-block fallback.</li>
        <li><strong>Audio:</strong> <code>.mp3</code>, <code>.wav</code>, <code>.ogg</code>, <code>.flac</code> decoded in pure Rust (<code>symphonia</code>, zero C deps) with waveform, clickable seek bar, <code>Space</code> play/pause, <code>←</code>/<code>→</code> seek, and chunked remote transfer.</li>
        <li><strong>HTML:</strong> <code>.html</code>, <code>.htm</code> zero-config <strong>Gallery</strong> (embedded <code>data:image/*</code> in DOM or <code>&lt;script&gt;</code> &amp; local relative images with section captions via Kitty graphics or half-block), <strong>Reader</strong> (<code>t</code>, wrapped outline &amp; <code>/</code> search), <strong>Source</strong> (<code>s</code>, base64 blobs collapsed), and host browser launch (<code>o</code>, direct local or private <code>0600</code> remote temp copy).</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Zero-Config Sidebar, Tab Trees &amp; 24 Agent Profiles</h3>
      <p>Track live agent status across local and remote machines in one sidebar, reading spaces and tabs from the same read-only <code>herdr-app</code> document the desktop app uses.</p>
      <ul>
        <li><strong>Helpful defaults out of the box:</strong> live agent <code>status_message</code> rows (e.g., <code>2 shells still running</code> or task titles), pinned agents, space headers, and folded worker helpers work with zero config; enable <code>[ui] workspace_tab_rows = true</code> <em>(hc-tui only)</em> to expand clickable tabs &amp; multi-agent trees directly under each workspace.</li>
        <li><strong>Status authority:</strong> <code>hc</code> owns status (OSC 7501 on official <code>hc</code>; screen-read + OSC 7501 on the fork, including rootless <code>blocked</code> child records); <code>hc-tui</code> never scrapes terminal screens itself.</li>
        <li><strong><code>◌ waiting</code> overlay:</strong> detects background <code>-c</code> shells (<code>machine.exec</code>) or Claude Code <code>status = "shell"</code> (<code>file.read</code>, 30s remote retry) without mutating core state or notifications.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Inline Kitty Graphics &amp; Overlay Cropping</h3>
      <p>Auto-enabled on Kitty-compatible terminals (Ghostty, kitty) after the startup capability probe (opt out with <code>[terminal] kitty_graphics = false</code>) to display <code>kitten icat</code> and agent-generated pictures right inside local or remote tiled panes.</p>
      <ul>
        <li><strong>Seamless overlay cropping &amp; alt-screen replay:</strong> inline images crop cleanly around popups, peeks, floats, menus, dialogs, Quick Preview, toasts, and selections without re-uploading pixels, and survive tab switches in full-screen apps (such as Neovim with <code>snacks.nvim</code>).</li>
        <li>Automatic zlib upload compression (<code>o=z</code>), SHA-256 content deduplication, and a bounded 64 MiB / 16-image off-screen LRU cache.</li>
        <li>Linear-time synchronized output (<code>?2026</code>) and bounded mouse/wheel batching keep trackpad scrolling responsive.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Zero-Config Multi-Client, SSH, Docker &amp; Worktrees</h3>
      <p>Attach from multiple devices, containers, and SSH hosts simultaneously with zero extra wrappers.</p>
      <ul>
        <li><strong>Multi-client sessions out of the box:</strong> each attached client keeps independent focus while sharing spaces, tabs, splits, and zoom, using ordered <code>SIZE_CONTROL</code> / <code>FACTS.size</code> passive PTY sizing so viewing or resizing on one device never steals terminal geometry or triggers redraw churn until you type or click.</li>
        <li><strong>Plain SSH, Docker &amp; <code>Ctrl+V</code> image paste:</strong> attach over SSH (<code>--remote host-a</code>, reusing <code>~/.ssh/config</code> &amp; a 10m control socket) or inside a container (<code>--remote docker://[user@]&lt;container&gt;</code>); <code>Ctrl+V</code> uploads local clipboard images via <code>put_chunks</code> (<code>Ctrl+Shift+V</code> stays text paste).</li>
        <li><strong>Git worktrees &amp; Machines (<code>Ctrl+B m</code>):</strong> live branch &amp; upstream (<code>↑N ↓M</code>), nested linked worktrees (distinguishing submodules cleanly), New/Open/safe Delete overlays, and SSH + peer-to-peer <code>network</code> machine states (<code>enter connect</code>, <code>! needs login</code>, <code>--hidden</code> hiding) — even on official <code>hc</code>.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Splits, Floats, Peek &amp; Selection</h3>
      <ul>
        <li>Tabs, vertical/horizontal splits, pane zoom, <code>Alt+PageUp</code>/<code>PageDown</code> workspace switching, and <code>Ctrl+G</code> keyboard lock.</li>
        <li>Persistent per-tab floating terminal (bind <code>Alt+F</code>) with dimmed backdrop, gutter, and drop shadow; observe-only <strong>Agent Peek</strong> from the agents panel.</li>
        <li>Mouse drag auto-copies via OSC 52: use <code>Shift+Drag</code> inside mouse-reporting TUIs, or enable <strong>Select text with plain left drag</strong> in the pane right-click menu (saved per endpoint, keeping clicks forwarded to the app), plus vi copy mode (<code>Ctrl+B [</code>).</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Herdr Config, Updates, <code>--skill</code> &amp; Focus API</h3>
      <ul>
        <li>Carries over <code>~/.config/herdr/config.toml</code> (themes, prefix, bindings, sidebar layout) and reloads live with <code>Ctrl+B Shift+R</code>; Settings (<code>Ctrl+B s</code>) writes cleanly back.</li>
        <li>24h-cached startup release check (opt out via <code>update.version_check = false</code> or <code>HC_TUI_NO_UPDATE_CHECK=1</code>), <code>--upgrade</code>, and <code>Ctrl+B u</code> in-place restart (safely refusing mise/Nix/cargo/dev builds).</li>
        <li>Built-in <code>hc-tui --skill</code> manual for coding agents, plus read-only external focus control via the <code>hc-tui-focus</code> document (<code>doc.set</code>).</li>
      </ul>
    </td>
  </tr>
</table>

### Agent status priority

| Priority | State | Meaning |
|---:|---|---|
| 1 | **`blocked`** | Agent needs user input or tool approval |
| 2 | **`done`** | Unseen completed turn |
| 3 | **`working`** | Active turn in progress |
| 4 | **`◌ waiting`** | Quiet turn (`idle`), but background work started by the agent is still running |
| 5 | **`idle`** | Ready for the next prompt |

### Workflow gallery

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/images/selection.png" alt="Mouse selection in hc-tui" width="100%" /><br/>
      <sub><strong>Mouse selection (OSC 52)</strong> &middot; <code>Shift+Drag</code> or opt-in plain left-drag toggle in pane menu</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/images/settings.png" alt="Settings overlay with themes" width="100%" /><br/>
      <sub><strong>Settings (<code>Ctrl+B s</code>)</strong> &middot; Herdr themes, indicators &amp; sounds</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/images/keybinds.png" alt="Searchable key bindings overlay" width="100%" /><br/>
      <sub><strong>Key bindings (<code>Ctrl+B ?</code>)</strong> &middot; live searchable binding table</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/images/popup.png" alt="Layered floating shell popup" width="100%" /><br/>
      <sub><strong>Floating shell chrome</strong> &middot; dimmed backdrop, gutter &amp; shadow</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/images/alt-arrows.gif" alt="Switching tabs and agents with Alt+Arrows" width="100%" /><br/>
      <sub><strong>Prefix-free navigation</strong> &middot; optional <code>Alt+Arrows</code> across tabs &amp; agents</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/images/alt-f.gif" alt="Toggling persistent floating shell with Alt+F" width="100%" /><br/>
      <sub><strong>Persistent float (<code>Alt+F</code>)</strong> &middot; stays running per tab in the background</sub>
    </td>
  </tr>
</table>

<div align="center">
  <img src="docs/images/peek.gif" alt="Opening an agent Peek from the agents panel, typing, and closing it" width="76%" /><br/>
  <sub><strong>Agent Peek</strong> &middot; inspect a running agent in an observe-only overlay from the agents panel without changing layout</sub>
</div>

---

## Usage

```sh
hc-tui                                          # default local session (auto-starts hc)
hc-tui --session work
hc-tui --remote host-a --session work           # attach over plain SSH
hc-tui --remote docker://dev-box --session work # attach inside a Docker container
hc-tui --skill                                  # print the coding-agent manual
```

> [!TIP]
> Coding agents running inside an `hc` terminal can read `hc-tui --skill` to understand how you view workspaces, panes, and status markers. To install it as a skill, copy [`skills/hc-tui`](skills/hc-tui/SKILL.md) into your agent's skills directory.

`hc-tui` starts a local `hc` core automatically when nothing answers on the session socket. Detach with `Ctrl+B q` and your core and terminals keep running; run `hc-tui` again to reattach.

### Essential keys

Default prefix is `Ctrl+B` (custom bindings in `~/.config/herdr/config.toml` override these defaults):

| Keys | Action |
|---|---|
| `Ctrl+B w` | Navigate workspaces |
| `Alt+PageUp`, `Alt+PageDown` | Switch to previous / next workspace *(hc-tui default)* |
| `Ctrl+B c` | New tab |
| `Ctrl+B v`, `Ctrl+B -` | Split right, split down |
| `Ctrl+B h/j/k/l` | Move focus between panes |
| `Ctrl+B z` | Zoom or unzoom pane |
| `Ctrl+B b` | Show or hide sidebar |
| `Ctrl+B [` | Copy mode (vi scrollback &amp; OSC 52 yank) |
| `Ctrl+B m` | Machines popup (`Enter` log in, `n` new workspace) *(hc-tui only)* |
| `Ctrl+B s` | Open Settings (theme, indicators, notifications) |
| `Ctrl+B u` | Release notes &amp; in-client upgrade |
| `Ctrl+B ?` | Search active key bindings |
| `Ctrl+B q` | Detach (`hc` and terminals keep running) |
| `Ctrl+G` | Lock / unlock keyboard shortcuts |
| `Ctrl+Click` / `Shift+Drag` | Quick Preview code/image/audio/HTML link / select over mouse apps (or right-click toggle for plain left-drag) |

<details>
<summary>Optional prefix-free <code>Alt</code> shortcuts (copyable config in <a href="docs/keys.md#alt-shortcuts">docs/keys.md</a>)</summary>

| Keys | Action |
|---|---|
| `Alt+Left`, `Alt+Right` | Previous or next tab |
| `Alt+Up`, `Alt+Down` | Previous or next agent across tabs, workspaces, and machines |
| `Alt+F` | Toggle a persistent floating shell over the current tab |

</details>

---

## Compatibility

`hc-tui` discovers capabilities per core from `hello.result.features`, so one sidebar can mix official and fork machines cleanly. CI builds a pinned `herdr-core` from source and drives the real UI against it.

| Capability | Official `hc` (`0.1.23` tested, `0.1.18+`) | [followcat/herdr-core](https://github.com/followcat/herdr-core) fork |
|---|---|---|
| Protocol gen 1, tabs, splits, floats | Supported | Supported |
| Ordered `size_control` &amp; `FACTS.size` | `post-0.1.23` (fallback on older) | Passive fallback + `quiet_human_release` |
| Peer-to-peer `network` &amp; `--hidden` machines | `post-0.1.23` (fields optional) | Graceful default |
| Chunked image paste (`put_chunks`) | `0.1.21+` (single `terminal.put` on older) | Advertised |
| Agent status | OSC 7501 reporters | Screen-read + OSC 7501 |
| Git branch, `↑N ↓M` &amp; worktrees | Probed via `machine.exec` (`git`) | Advertised |
| OS hostname &amp; completion ordinals | Graceful fallback | Advertised ([contract](https://github.com/followcat/herdr-core/blob/v0.1.22-followcat.1/docs/fork-features.md)) |

> [!NOTE]
> `hc-tui` stays a plain, general-purpose terminal client for `hc`. Multi-agent coordination with a cast/ledger layer is developed separately in [backlot](https://followcat.github.io/backlot/).

---

## Build from source

Requires stable **Rust (edition 2024)** and **Zig 0.16.0** on `PATH` (or `ZIG=`). Zig compiles `libghostty-vt` from the pinned `vendor/ghostty` submodule.

```sh
git clone --recursive https://github.com/followcat/hc-tui
cd hc-tui
cargo build --release -p hc-tui
./target/release/hc-tui --help
```

To run the test suite: `git submodule update --init --depth 1`, then `cargo test`.

---

## Docs

| Guides | Architecture &amp; Contributing |
|---|---|
| [Install, upgrade &amp; uninstall](docs/install.md) | [Contributing guidelines](CONTRIBUTING.md) |
| [Keys, Quick Preview &amp; Alt shortcuts](docs/keys.md) | [Requirements](docs/requirements.md) &amp; [Plan](docs/plan.md) |
| [Sidebar data &amp; presentation](docs/sidebar.md) | [Progress log](docs/progress.md) |
| [Shared structure &amp; layout](docs/layout.md) | [Parity with Herdr](docs/parity.md) &amp; [Parity harness](scripts/parity/README.md) |
| [Remote use over SSH](docs/remote.md) | [Core compatibility matrix](docs/compatibility.md) |
| [Runtime behaviour &amp; Kitty graphics](docs/runtime.md) | [Troubleshooting](docs/troubleshooting.md) |

---

## License

Licensed under the [Apache License 2.0](LICENSE). `hc-tui` is an independent project and is not affiliated with or endorsed by the Herdr project.
