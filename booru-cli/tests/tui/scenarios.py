"""Drive the compiled TUI in a Linux PTY. All catalogue and disk data are local."""
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import sqlite3
import subprocess
import sys
import tempfile
import termios
import time
from contextlib import contextmanager, closing

SITE, RATINGS, QUEUE = b"\x1bOQ", b"\x1bOR", b"\x1bOS"
QUIT, PAGE_DOWN, PAGE_UP = b"\x1b[21~", b"\x1b[6~", b"\x1b[5~"
DOWN, UP = b"\x1b[B", b"\x1b[A"
SIZE = (24, 180)


class Terminal:
    def __init__(self, process, master):
        self.process = process
        self.master = master
        self.pending = b""

    def send(self, keys):
        os.write(self.master, keys)

    def expect(self, text):
        marker = text.encode()
        deadline = time.monotonic() + 6
        while marker not in self.pending:
            delay = deadline - time.monotonic()
            if delay <= 0 or not select.select([self.master], [], [], delay)[0]:
                raise AssertionError(f"Expected {text!r}, terminal output {self.pending[-3000:]!r}")
            self.pending += os.read(self.master, 65536)
        self.pending = self.pending.split(marker, 1)[1]

    def resize(self, height):
        termios.tcsetwinsize(self.master, (height, SIZE[1]))

    def finish(self, keys=QUIT):
        self.send(keys)
        self.expect("\x1b[?25h")  # Cursor shown
        self.expect("\x1b[?1049l")  # Main screen restored
        assert self.process.wait(timeout=5) == 0


@contextmanager
def terminal(root, online=False, height=SIZE[0]):
    master, slave = pty.openpty()
    termios.tcsetwinsize(slave, (height, SIZE[1]))
    original = termios.tcgetattr(slave)

    def control_terminal():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)

    env = dict(os.environ, TERM="xterm-256color",
               XDG_CONFIG_HOME=str(root / "config"), XDG_CACHE_HOME=str(root / "cache"),
               XDG_DATA_HOME=str(root / "data"))
    args = [sys.argv[1], "tui"]
    if online:
        args.append("--online")
    with subprocess.Popen(args, env=env, stdin=slave, stdout=slave, stderr=slave,
                          preexec_fn=control_terminal) as process:
        try:
            yield Terminal(process, master)
            assert termios.tcgetattr(slave) == original
        finally:
            if process.poll() is None:
                process.kill()
            os.close(slave)
            os.close(master)


def suggest_and_search(term, site):
    term.send(b"sk")
    term.expect("Suggestion: sky (1/1)")
    term.send(b"\t")
    term.expect("Tags: sky ")
    term.send(b"\r")
    term.expect(f"{site} #101")


def online(root):
    config = root / "config/boorur/config.json"
    config.parent.mkdir(parents=True)
    config.write_text(json.dumps({"ratings": []}))
    with terminal(root, online=True) as term:
        term.expect("Search | yande.re | Ratings: None")
        term.send(SITE)
        term.expect("Search | danbooru | Ratings: None")
        term.send(b"\r")
        term.expect("No matching posts")
        term.finish(b"\x03")
    assert not (root / "data").exists()


def search(root):
    with terminal(root, height=8) as term:
        term.expect("Default (Safe, General)")
        suggest_and_search(term, "yande.re")
        term.expect("Preview: ready")
        term.send(PAGE_DOWN)
        term.expect("Page 2 | Skipped: 0 | Next page available")
        term.expect("No matching posts")
        term.send(PAGE_DOWN)
        term.expect("Page 3 | Skipped: 1 | Next page available")
        term.send(PAGE_DOWN)
        term.expect("yande.re #104")
        term.expect("Original: unavailable")
        term.send(b"d")
        term.expect("Original unavailable")
        term.send(PAGE_UP)
        term.expect("Page 3 | Skipped: 1")
        term.resize(24)
        term.send(SITE)
        term.expect("Search | danbooru")
        suggest_and_search(term, "danbooru")
        term.expect("Preview: ready")
        # Only the selected row fits after resizing this multi-result page.
        term.send(RATINGS + b"5\r\r")
        term.expect("danbooru #102 | Explicit")
        term.resize(8)
        term.send(DOWN)
        term.expect("> danbooru #102 | Explicit | Preview: ready")
        term.send(UP)
        term.expect("> danbooru #101 | General")
        term.resize(24)
        term.send(SITE)
        term.expect("Search | gelbooru")
        term.send(RATINGS + b"0\r")
        term.expect("Default (Safe, General)")
        suggest_and_search(term, "gelbooru")
        term.expect("> gelbooru #101 | General | Preview: ready")
        term.send(SITE)
        term.expect("Search | yande.re")
        term.send(SITE)
        term.expect("Search | danbooru")
        term.send(RATINGS + b"012\r\r")
        term.expect("Search | danbooru | Ratings: None")
        term.expect("No matching posts")
        term.send(b"d" + QUEUE)
        term.expect("Queue is empty")
        term.finish()
    with closing(sqlite3.connect(root / "cache/boorur/offline/cache.sqlite3")) as cache:
        assert cache.execute("select namespace, entry_key from cache_entries order by namespace, entry_key").fetchall() == [
            ("danbooru", "101"), ("danbooru", "102"), ("gelbooru", "101"), ("yande.re", "101")]


def queue(root):
    data = root / "data/boorur/offline"
    downloads = data / "downloads"
    database = data / "metadata.sqlite3"
    saved = downloads / "post-yande.re-101.bin"
    with terminal(root) as term:
        suggest_and_search(term, "yande.re")
        term.send(b"dd" + SITE + QUEUE)
        term.expect("yande.re #101 | Running | Attempt 1 | 8/17 bytes")
        term.send(b"c")
        term.expect("yande.re #101 | Cancelled")
        assert list(downloads.iterdir()) == []
        # Fail metadata after publishing the complete file, then repair and retry.
        with closing(sqlite3.connect(database)) as db:
            db.execute("CREATE TRIGGER fail BEFORE INSERT ON posts BEGIN SELECT RAISE(FAIL,'test metadata error'); END")
        term.send(b"r")
        term.expect("yande.re #101 | Failed")
        term.expect(f"Saved: {saved} (17 bytes)")
        term.expect("Error: original saved, but metadata failed: SQLite failure")
        before = saved.stat()
        assert saved.read_bytes() == b"offline original\n"
        with closing(sqlite3.connect(database)) as db:
            db.execute("DROP TRIGGER fail")
        term.send(b"r")
        term.expect("yande.re #101 | Succeeded")
        term.expect(f"Saved: {saved} (17 bytes)")
        assert saved.stat().st_ino == before.st_ino
        assert list(downloads.iterdir()) == [saved]
        # Queue is shared. The next download belongs to the active Danbooru session.
        term.send(QUEUE)
        term.expect("Search | danbooru")
        suggest_and_search(term, "danbooru")
        term.send(b"d" + QUEUE)
        term.expect("danbooru #101 | Running | Attempt 1 | 8/17 bytes")
        term.send(b"\x03")
        term.expect("Active downloads:")
        term.send(b"\x1b")
        term.expect("F4 Search/Queue")
        term.send(QUIT)
        term.expect("Active downloads:")
        term.finish(b"x")
    assert list(downloads.iterdir()) == [saved]
    with closing(sqlite3.connect(database)) as db:
        assert db.execute("select site, hex(number), rating from posts").fetchall() == [
            ("yande.re", "0000000000000065", "safe")]
        assert db.execute("select site, position, tag from post_tags order by position").fetchall() == [
            ("yande.re", 0, "sky")]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        {"online": online, "search": search, "queue": queue}[sys.argv[2]](Path(directory))
