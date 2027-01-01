#!/usr/bin/env python3
"""
Minimal zero-dependency PTY bridge for Linux / Termux.
Spawns `agy` inside a real pseudo-terminal so the Raw TUI tab works on Android
without compiling native Node C++ addons (like node-pty).

Protocol (NDJSON over stdin/stdout):
  -> {"type":"input","data":"..."}   # UTF-8 or base64 terminal input
  -> {"type":"resize","cols":80,"rows":24}
  <- {"type":"output","data":"..."}  # base64 terminal output
  <- {"type":"exit","code":0}
"""
import base64
import fcntl
import json
import os
import pty
import select
import signal
import struct
import sys
import termios


def set_winsize(fd: int, rows: int, cols: int) -> None:
    try:
        winsize = struct.pack("HHHH", max(1, rows), max(1, cols), 0, 0)
        fcntl.ioctl(fd, termios.TIOCSWINSZ, winsize)
    except OSError:
        pass


def emit(obj: dict) -> None:
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def main() -> None:
    cmd = sys.argv[1:] or ["agy"]
    cwd = os.environ.get("NARON_CWD") or os.environ.get("AGY_POCKET_CWD") or os.getcwd()
    cols = int(os.environ.get("NARON_COLS") or os.environ.get("AGY_POCKET_COLS") or "80")
    rows = int(os.environ.get("NARON_ROWS") or os.environ.get("AGY_POCKET_ROWS") or "28")

    pid, master_fd = pty.fork()
    if pid == 0:
        set_winsize(0, rows, cols)
        try:
            os.chdir(cwd)
        except OSError:
            pass
        os.environ["TERM"] = "xterm-256color"
        os.environ["COLORTERM"] = "truecolor"
        os.execvp(cmd[0], cmd)
        os._exit(127)

    stdin_fd = sys.stdin.fileno()
    buf = b""
    sent_pid = False

    try:
        while True:
            rlist, _, _ = select.select([master_fd, stdin_fd], [], [], 0.2)
            if master_fd in rlist:
                try:
                    chunk = os.read(master_fd, 4096)
                except OSError:
                    break
                if not chunk:
                    break
                msg = {"type": "output", "data": base64.b64encode(chunk).decode("ascii")}
                if not sent_pid:
                    msg["pid"] = pid
                    sent_pid = True
                emit(msg)

            if stdin_fd in rlist:
                chunk = os.read(stdin_fd, 4096)
                if not chunk:
                    break
                buf += chunk
                while b"\n" in buf:
                    line, buf = buf.split(b"\n", 1)
                    if not line.strip():
                        continue
                    try:
                        msg = json.loads(line.decode("utf-8"))
                    except Exception:
                        continue
                    mtype = msg.get("type")
                    if mtype == "input":
                        raw = msg.get("data", "").encode("utf-8")
                        os.write(master_fd, raw)
                    elif mtype == "resize":
                        set_winsize(master_fd, int(msg.get("rows", 28)), int(msg.get("cols", 80)))
                        try:
                            os.kill(pid, signal.SIGWINCH)
                        except OSError:
                            pass

            done_pid, status = os.waitpid(pid, os.WNOHANG)
            if done_pid == pid:
                code = os.waitstatus_to_exitcode(status)
                emit({"type": "exit", "code": code})
                return
    finally:
        try:
            os.kill(pid, signal.SIGTERM)
        except OSError:
            pass
        try:
            os.close(master_fd)
        except OSError:
            pass


if __name__ == "__main__":
    main()
