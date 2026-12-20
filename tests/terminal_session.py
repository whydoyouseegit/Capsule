"""Exercise the actual release binary in a PTY without starting a project."""

import codecs
import os
import pathlib
import queue
import subprocess
import sys
import tempfile
import threading
import time

import pyte


ROOT = pathlib.Path(__file__).resolve().parents[1]
SIZE = (120, 35)


class Session:
    def __init__(self, path, home):
        env = os.environ.copy()
        for key in ("CI", "NO_COLOR", "CAPSULE_ASCII"):
            env.pop(key, None)
        env.update(CAPSULE_HOME=str(home), TERM="xterm-256color")
        args = [str(path)]
        self.frames = queue.Queue(maxsize=256)
        self.screen = pyte.Screen(*SIZE)
        self.stream = pyte.Stream(self.screen)
        self.raw = ""
        self.fd = None
        if os.name == "nt":
            from winpty import PtyProcess

            self.proc = PtyProcess.spawn(args, env=env, cwd=str(ROOT), dimensions=SIZE[::-1])
            self.write = self.proc.write
        else:
            import fcntl
            import pty
            import struct
            import termios

            self.fd, slave = pty.openpty()
            try:
                fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", *SIZE[::-1], 0, 0))
                self.proc = subprocess.Popen(
                    args, cwd=ROOT, env=env, stdin=slave, stdout=slave, stderr=slave
                )
            finally:
                os.close(slave)
            self.write = lambda data: os.write(self.fd, data.encode())
            # Answer terminal status queries with the actual emulated cursor.
            self.screen.write_process_input = self.write
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        decoder = codecs.getincrementaldecoder("utf-8")("replace")
        try:
            while True:
                data = self.proc.read(8192) if self.fd is None else os.read(self.fd, 8192)
                if not data:
                    break
                self.frames.put(data if isinstance(data, str) else decoder.decode(data))
        except (OSError, EOFError):
            pass
        finally:
            self.frames.put(None)

    def await_frame(self, *expected, exiting=False):
        deadline = time.monotonic() + 15
        while True:
            try:
                data = self.frames.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise AssertionError(f"Timed out waiting for {expected or 'terminal exit'}") from None
            if data is None:
                if exiting:
                    return
                raise AssertionError(
                    f"Unexpected exit while waiting for {expected}. "
                    f"Received {len(self.raw)} characters, "
                    f"alternate screen entered: {'?1049h' in self.raw}, "
                    f"cursor queried: {'[6n' in self.raw}"
                )
            self.raw = (self.raw + data)[-512_000:]
            if not exiting:
                self.stream.feed(data)
                grid = "\n".join(self.screen.display)
                if all(text in grid for text in expected):
                    return

    def close(self):
        if self.fd is None:
            if self.proc.isalive():
                self.proc.terminate(force=True)
            return self.proc.exitstatus
        try:
            if self.proc.poll() is None:
                try:
                    self.proc.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    self.proc.terminate()
            return self.proc.wait(timeout=5)
        finally:
            os.close(self.fd)


def smoke(binary, exit_key):
    with tempfile.TemporaryDirectory(prefix="capsule-pty-") as directory:
        root = pathlib.Path(directory)
        session = Session(binary, root / "storage")
        try:
            session.await_frame("Get started", "/inspect .")
            session.write("/lo")
            session.await_frame("/logs")
            session.write("\x15")
            session.await_frame("Get started")
            session.write("/inspect ./examples/fastapi-postgres\r")
            session.await_frame("FastAPI", "PostgreSQL")
            session.write("\x0c")
            session.await_frame("Get started")
            session.write("/run ./examples/hello\r")
            session.await_frame("Y  Launch", "E  Configure", "127.0.0.1")
            session.write("\x19")
            session.write("n")
            session.await_frame("Launch cancelled")
            session.write("\x0c")
            session.await_frame("Get started")
            session.write("\x10")
            session.await_frame("Command palette", "Run new application")
            session.write("\x1b")
            session.await_frame("Get started")
            session.write("/dashboard\r")
            session.await_frame("Dashboard", "Your workspace is empty")
            session.write("n")
            session.await_frame("New application", "Source")
            session.write("\r")
            session.await_frame("Local directory or GitHub repository")
            session.write("./examples/fastapi-postgres\r")
            session.await_frame("Configuration", "FastAPI", "Temporary credentials")
            session.write("\t")
            session.await_frame("PostgreSQL", "High")
            session.write(" ")
            session.await_frame("[x] PostgreSQL")
            session.write("\t")
            session.await_frame("Environment", "DATABASE_URL", "Managed")
            session.write("\t")
            session.await_frame("Review", "PostgreSQL 17", "Managed", "127.0.0.1")
            # Leave the wizard without authorizing any Docker actions.
            for screen in (
                "05   Environment", "04   Services", "03   Configuration",
                "Source", "Your workspace is empty",
            ):
                session.write("\x1b")
                session.await_frame(screen)
            session.write(exit_key)
            session.await_frame(exiting=True)
        finally:
            status = session.close()
        assert status == 0, f"Unexpected exit code {status}"
        for control in ("?1049h", "?1049l", "?25h"):
            assert control in session.raw, f"Missing terminal control {control}"
        print(f"{binary.name} passed PTY review and exit checks")


if __name__ == "__main__":
    folder = pathlib.Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "target/release"
    for command, key in (("cap", "\x03"), ("capsule", "q")):
        smoke(folder / (command + (".exe" if os.name == "nt" else "")), key)
