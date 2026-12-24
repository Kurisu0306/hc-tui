#!/usr/bin/env python3
"""Drive the real hc-tui against a scratch core and print what it draws.

Everything lives under one root in $TMPDIR (default /tmp) with its own HOME,
XDG folders and HC_SESSION, so the machine's real core and terminals are never
touched.

    tools/build-test-core.sh
    cargo build -p hc-tui --bins --example parity_cells
    scripts/tui-smoke.py wait:1 snap 'keys:\\x02w' wait:0.3 snap

Steps, in order:
    wait:SECONDS        let the UI settle (output is read meanwhile)
    keys:BYTES          type bytes; Python escapes work (\\x02 is Ctrl+B)
    click:X,Y           left click at a 1-based cell; rclick: and wheel:X,Y,up|down too
    snap                print the screen as text
    row:Y               print one 1-based row as styled runs (fg/bg/bold)
    hc:ARGS             run `hc ARGS` in the scratch session
    sh:COMMAND          run a shell command in the scratch environment

Options: --size COLSxROWS (default 120x40), --config FILE (a Herdr config.toml),
--no-fixture (start with no terminals), --keep (leave the scratch root behind).
"""
import codecs
import fcntl
import json
import os
import pty
import select
import shlex
import shutil
import struct
import subprocess
import sys
import termios
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
BIN = Path(os.environ.get("CARGO_TARGET_DIR") or REPO / "target").resolve() / "debug"
CORE = Path(os.environ.get("HC_TUI_TEST_CORE") or REPO / "target/test-core/herdr-core").resolve()

REPLIES = {
    b"\x1b[?996n": b"\x1b[?997;1n",
    b"\x1b[?u": b"\x1b[?0u",
    b"\x1b[c": b"\x1b[?62;22c",
    b"\x1b[5n": b"\x1b[0n",
    b"\x1b[6n": b"\x1b[1;1R",
    b"\x1b]10;?\x1b\\": b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\",
    b"\x1b]11;?\x1b\\": b"\x1b]11;rgb:2828/2c2c/3434\x1b\\",
    b"\x1b[16t": b"\x1b[6;20;10t",
}

# A stand-in agent: reports a status and a title, then idles reading input.
AGENT = r"""printf '\033]7501;state=%s:app=%s\033\\\033]2;%s\007' "$1" "$2" "$3"; echo "$2: $3 ($1)"; exec cat"""


class Tui:
    def __init__(self, argv, env, cwd, cols, rows):
        self.cols, self.rows = cols, rows
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, cols * 10, rows * 20))

        def own_tty():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        self.child = subprocess.Popen(
            argv, env=env, cwd=cwd, stdin=slave, stdout=slave, stderr=slave, preexec_fn=own_tty, close_fds=True
        )
        os.close(slave)
        self.output = bytearray()
        self.tail = b""

    def read(self, seconds):
        until = time.monotonic() + seconds
        while (left := until - time.monotonic()) > 0:
            ready, _, _ = select.select([self.master], [], [], min(left, 0.05))
            if not ready:
                continue
            try:
                data = os.read(self.master, 65536)
            except OSError:
                return
            if not data:
                return
            self.output.extend(data)
            self.answer(data)

    def answer(self, data):
        pending = self.tail + data
        replies = bytearray()
        while True:
            found = [(pending.find(q), q, r) for q, r in REPLIES.items() if q in pending]
            if not found:
                break
            at, query, reply = min(found, key=lambda f: f[0])
            replies.extend(reply)
            pending = pending[:at] + pending[at + len(query) :]
        if replies:
            os.write(self.master, replies)
        self.tail = b""
        for n in range(1, min(12, len(pending)) + 1):
            if any(q.startswith(pending[-n:]) for q in REPLIES):
                self.tail = pending[-n:]

    def write(self, data):
        os.write(self.master, data)

    def screen(self, root):
        capture = root / "capture.bin"
        capture.write_bytes(self.output)
        out = subprocess.run(
            [str(BIN / "examples" / "parity_cells"), str(self.cols), str(self.rows), str(capture)],
            capture_output=True,
            check=True,
        )
        return json.loads(out.stdout)


def text_of(row):
    return "".join(c["text"] for c in row["cells"]).rstrip()


def runs_of(row):
    runs, last = [], None
    for cell in row["cells"]:
        style = (tuple(cell["resolved_fg"]), tuple(cell["resolved_bg"]), cell["bold"], cell["dim"])
        if style == last:
            runs[-1][1] += cell["text"]
        else:
            runs.append([style, cell["text"]])
            last = style
    hexed = lambda rgb: "#%02x%02x%02x" % rgb
    return [
        f"{text!r} fg={hexed(fg)} bg={hexed(bg)}{' bold' if bold else ''}{' dim' if dim else ''}"
        for (fg, bg, bold, dim), text in runs
    ]


def main():
    args = sys.argv[1:]
    size, config, fixture, keep = "120x40", None, True, False
    steps = []
    while args:
        arg = args.pop(0)
        if arg == "--size":
            size = args.pop(0)
        elif arg == "--config":
            config = Path(args.pop(0)).resolve()
        elif arg == "--no-fixture":
            fixture = False
        elif arg == "--keep":
            keep = True
        elif arg in ("-h", "--help"):
            print(__doc__)
            return 0
        else:
            steps.append(arg)
    cols, rows = (int(n) for n in size.split("x"))

    # Kept short: the core's socket path lives below it.
    root = Path(os.environ.get("TMPDIR") or "/tmp") / f"hcs{os.getpid()}"
    for sub in ("bin", "home", "state", "config/herdr", "run", "work/alpha", "work/beta"):
        (root / sub).mkdir(parents=True)
    os.chmod(root / "run", 0o700)
    os.symlink(CORE, root / "bin" / "hc")
    os.symlink(BIN / "hc-tui", root / "bin" / "hc-tui")
    if config:
        shutil.copy(config, root / "config/herdr/config.toml")
    env = {
        "PATH": f"{root}/bin:/usr/bin:/bin",
        "HOME": str(root / "home"),
        "XDG_STATE_HOME": str(root / "state"),
        "XDG_CONFIG_HOME": str(root / "config"),
        "XDG_RUNTIME_DIR": str(root / "run"),
        "HC_SESSION": "smoke",
        "HC_TUI_NO_UPDATE_CHECK": "1",
        "HERDR_DISABLE_SOUND": "1",
        "TERM": "xterm-256color",
        "SHELL": "/bin/sh",
        "LANG": "C.UTF-8",
    }

    def hc(*argv, check=True):
        return subprocess.run(["hc", *argv], env=env, cwd=root / "work", capture_output=True, text=True, check=check)

    tui = None
    try:
        if fixture:
            for name, folder, state, app, title in [
                ("a-claude", "alpha", "working", "claude", "fix the login bug"),
                ("a-shell", "alpha", "", "", ""),
                ("b-codex", "beta", "blocked", "codex", "review the parser"),
                ("b-claude", "beta", "idle", "claude", "write release notes"),
            ]:
                argv = ["sh", "-c", AGENT, "agent", state, app, title] if state else ["sh"]
                hc("run", "--bg", "--no-parent", "--name", name, "--cwd", str(root / "work" / folder), "--", *argv)
        tui = Tui(["hc-tui"], env, root / "work" / "alpha", cols, rows)
        for step in steps:
            kind, _, value = step.partition(":")
            if kind == "wait":
                tui.read(float(value))
            elif kind == "keys":
                tui.write(codecs.decode(value, "unicode_escape").encode("latin-1"))
            elif kind in ("click", "rclick"):
                x, y = value.split(",")
                button = 0 if kind == "click" else 2
                tui.write(f"\x1b[<{button};{x};{y}M".encode())
                tui.read(0.05)
                tui.write(f"\x1b[<{button};{x};{y}m".encode())
            elif kind == "wheel":
                x, y, way = value.split(",")
                tui.write(f"\x1b[<{64 if way == 'up' else 65};{x};{y}M".encode())
            elif kind == "snap":
                tui.read(0.2)
                screen = tui.screen(root)
                print(f"--- {cols}x{rows} cursor={screen['cursor']['position']}")
                for row in screen["cells"]:
                    print(f"{row['y'] + 1:>3}|{text_of(row)}")
            elif kind == "row":
                tui.read(0.2)
                screen = tui.screen(root)
                print(f"--- row {value}")
                for run in runs_of(screen["cells"][int(value) - 1]):
                    print("   ", run)
            elif kind == "hc":
                done = hc(*shlex.split(value), check=False)
                print((done.stdout + done.stderr).rstrip())
            elif kind == "sh":
                done = subprocess.run(value, shell=True, env=env, cwd=root / "work", capture_output=True, text=True)
                print((done.stdout + done.stderr).rstrip())
            else:
                print(f"unknown step: {step}", file=sys.stderr)
                return 2
        return 0
    finally:
        if tui:
            tui.child.kill()
            tui.child.wait()
        hc("server", "stop", check=False)
        if keep:
            print(f"kept {root}", file=sys.stderr)
        else:
            shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
