"""A runtime dir of its own for a nested test desktop (xshot.py, dnd-probe.py).

The private session bus starts its own document portal, which mounts
$XDG_RUNTIME_DIR/doc and unmounts it on exit. In the real runtime dir that took
away the session's mount, and no Flatpak app would start until the portal was
restarted.
"""
import os, shutil, subprocess, sys, tempfile, time

def enter():
    """Point this process, and what it starts, at a fresh runtime dir; returns
    its path. PipeWire (for mutter's screen cast) and the default session bus
    stay the real session's."""
    real = os.environ.get("XDG_RUNTIME_DIR")
    if real:
        os.environ.setdefault("PIPEWIRE_RUNTIME_DIR", real)
        os.environ.setdefault("DBUS_SESSION_BUS_ADDRESS", f"unix:path={real}/bus")
    path = tempfile.mkdtemp(prefix="attic-run-")
    os.environ["XDG_RUNTIME_DIR"] = path
    return path

def _mounts_under(path):
    with open("/proc/self/mountinfo") as f:
        points = [line.split()[4] for line in f]
    return sorted((p for p in points if p.startswith(path + "/")), key=len, reverse=True)

def remove(path):
    """Delete the dir once the desktop is gone. The mounts in it lead to real
    files, so never delete while one is left: leave the dir behind instead."""
    for _ in range(20):
        points = _mounts_under(path)
        if not points:
            shutil.rmtree(path, ignore_errors=True)
            return
        for point in points:
            subprocess.run(["fusermount3", "-u", point], stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, check=False)
        time.sleep(0.1)
    print("still mounted, left in place:", path, file=sys.stderr)
