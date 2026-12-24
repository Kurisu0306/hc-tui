# Remote use

You can run `hc` and your agents on a server or inside a Docker container and connect to it with `--remote`.

## `hc-tui --remote` (SSH)

```sh
hc-tui --remote host-a              # the default session on host-a
hc-tui --remote host-a --session work
```

`--remote` takes anything your `ssh` accepts, such as a host alias from `~/.ssh/config` or `user@host`. hc-tui runs
`ssh <target> hc connect --session <s>`, so `hc` has to be on the remote machine's non-interactive `PATH`. Check with
`ssh host-a hc -V`.

Logins use your normal SSH setup, including keys, your agent and `ProxyJump`. hc-tui never asks for or stores a
password. It runs ssh with prompts turned off, so a login that needs one fails right away.

All connections to a target share one SSH login, through a control socket in `$XDG_RUNTIME_DIR/hc-tui-ssh`, or
`/tmp/hc-tui-ssh-<uid>` if that variable isn't set. The login stays open for 10 minutes after the last connection
closes.

## `hc-tui --remote docker://` (Docker containers, hc-tui only)

```sh
hc-tui --remote docker://dev-box
hc-tui --remote docker://alice@dev-box --session work
hc-tui --remote docker://1000:1000@dev-box
```

A target prefixed with `docker://` (`docker://[user@]<container>`) spawns the local `docker` CLI directly as a
non-TTY pipe without a shell wrapper:

```sh
docker [--context=<context>] exec -i [-u <user>] <container> hc connect --session=<session>
```

The active Docker context (`DOCKER_CONTEXT`, else `currentContext` in `$DOCKER_CONFIG/config.json` or
`~/.docker/config.json`, else `default`) is resolved once at startup and passed as `--context=<context>` on every
connection, so `docker context use` in another terminal cannot redirect a reconnect. When `DOCKER_HOST` is set and
non-empty, no context is pinned. Saved preferences are keyed by container, session and, for a context other than
`default`, that context; the `default` context and `DOCKER_HOST` keep the plain key.

Askpass is disabled for `docker` (`SSH_ASKPASS` removed, `SSH_ASKPASS_REQUIRE=never`), so a Docker context using
`ssh://` must authenticate without prompts, for example with an agent or a key.

Requirements and behavior:

- **Docker CLI and daemon/context:** `docker` must be on your local `PATH` and able to reach the daemon configured in
  your active Docker CLI context (`hc-tui` itself never connects directly to a Docker Engine socket or TCP API).
- **Container `PATH`:** `hc` is invoked directly without a login shell, so `hc` must be on the container's default
  `PATH` (for example `/usr/local/bin/hc`). Check with `docker exec -i dev-box hc -V`.
- **Manual core startup:** `hc-tui` skips its own local core auto-start over `--remote` (SSH or Docker). Start
  `hc server start` inside the container before or after launching `hc-tui`. On Linux, the container-side `hc connect`
  may still start a core itself.
- **`HC_SOCKET`:** a container-side `HC_SOCKET` still applies inside the container, because `hc connect` runs there.
  `hc-tui` does not read or forward it.
- **Host-socket nesting limitation:** if you run `hc-tui --remote docker://...` from inside a host `hc` terminal and
  the container bind-mounts that same host core's Unix socket, `hc-tui` cannot detect the loop from
  `HC_TERMINAL_SOCKET` alone. Detach from the outer client first (`Ctrl+B q`), or use a separate `--session` / socket
  inside the container.

Terminals and agents stay on the server. If you detach (`Ctrl+B q`) or lose the connection, they keep running and you
can attach again later, from any client. Clients on the same core share workspaces, tabs, splits, and zoom structure
stored on the core, while each client keeps its own independent focused pane after initial startup and tracks PTY size
ownership automatically — viewing or resizing a window around a terminal another client is using stays passive until
you type or click to take control, with no multi-client configuration required. [Runtime](runtime.md) has the details.

## Pasting text and images

`Ctrl+Shift+V` pastes text. The program receives it as a bracketed paste, unchanged.

`Ctrl+V` pastes a clipboard image. hc-tui reads your local clipboard, uploads the image to the remote core with
`terminal.put` — or, when the core advertises `put_chunks` (official `hc` 0.1.21 and later, and the followcat fork),
in acknowledged pieces (`terminal.put_begin`/`put_chunk`/`put_finish`) so a slow link cannot time out mid-file —
and the program receives the path of the uploaded file. A terminal on another machine (`machine/tN`), and hc-tui
itself running inside an SSH session, take the same route: the core moves the file to that machine. A core without
`put_chunks` keeps one `terminal.put`. On a plain local endpoint `Ctrl+V` is left alone. Local programs read the
clipboard themselves.

On Linux the clipboard read needs `wl-paste` under Wayland or `xclip` under X11. PNG, JPEG, GIF, WebP and BMP are
recognized, up to the 8 MB `terminal.put` limit. A copied image file counts as well: file managers offer
`x-special/gnome-copied-files` or `text/uri-list`, and a `text/plain` holding one absolute image path resolves the
same way a drop does.

The gesture never fails silently. No image and no image file means the key still reaches the program, with a notice
saying so. No display, no tool or a hung clipboard owner means the notice tells you why nothing could be read. The key is
`keys.remote_image_paste` (default `"ctrl+v"`). Set it to `""` to disable the trigger.
[Keys](keys.md#pasting-text-and-images) covers the trigger config and the other gestures.

## More machines with `hc machine add`

`hc machine add` connects a core to other machines over SSH. Their terminals appear in the same sidebar, grouped by
machine. Manage them on the core with `hc machine add|ls|login|rename|rm`. hc-tui doesn't add machines for you on
the command line, but its [machines popup](keys.md#machines) (`Ctrl+B m`, hc-tui only) runs `hc machine login` for a
machine that isn't online, and connects one added with `--via`.

A machine behind Tailscale SSH check mode shows as unreachable, not as needing a login, because ssh waits for you to
open a URL and `hc` gives up first. Open the popup and press `Enter` on it to see the URL.

`--remote` chooses which core your client connects to. `hc machine add` chooses which machines that core can reach.

A sidebar can mix fork and official cores. The [compatibility table](compatibility.md) applies to each machine
separately.
