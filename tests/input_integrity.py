"""Check the input file throughout a viewer or reader session on Linux."""

from contextlib import contextmanager
import ctypes
import hashlib
import os
import struct


def fingerprint(path):
    stat = path.stat()
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            digest.update(block)
    # Linux can update the access time during a read.
    return (digest.hexdigest(), stat.st_dev, stat.st_ino, stat.st_size, stat.st_mode, stat.st_uid, stat.st_gid,
            stat.st_nlink, stat.st_mtime_ns, stat.st_ctime_ns)


@contextmanager
def unchanged_input(path):
    """Watch the inode and its directory entry, including writes that restore the original bytes."""
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "Cannot start the input file watch")
    events = {0x2: "modify", 0x4: "attributes", 0x8: "close after write access", 0x40: "move from", 0x80: "move to",
              0x100: "create", 0x200: "delete", 0x400: "delete self", 0x800: "move self", 0x2000: "unmount",
              0x4000: "event queue overflow", 0x8000: "watch removed"}
    try:
        inode = libc.inotify_add_watch(fd, os.fsencode(path), 0x2 | 0x4 | 0x8 | 0x400 | 0x800)
        parent = libc.inotify_add_watch(fd, os.fsencode(path.parent), 0x40 | 0x80 | 0x100 | 0x200)
        if min(inode, parent) < 0:
            raise OSError(ctypes.get_errno(), f"Cannot watch {path} and its directory")
        before = fingerprint(path)
        try:
            yield
        finally:
            after = fingerprint(path)
            header = struct.Struct("iIII")  # Linux struct inotify_event
            while True:
                try:
                    data = os.read(fd, 65536)
                except BlockingIOError:
                    break
                pos = 0
                while pos < len(data):
                    watch, mask, _, size = header.unpack_from(data, pos)
                    pos += header.size
                    name = os.fsdecode(data[pos:pos + size].rstrip(b"\0"))
                    pos += size
                    if watch == inode or watch == -1 or (watch == parent and (not name or name == path.name)):
                        operations = ", ".join(label for bit, label in events.items() if mask & bit)
                        raise AssertionError(f"{path}: {operations} (mask {mask:#x})")
            if before != after:
                raise AssertionError(f"Input file changed: {path}\nbefore {before}\nafter  {after}")
    finally:
        os.close(fd)
