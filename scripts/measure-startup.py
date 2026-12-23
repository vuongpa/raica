#!/usr/bin/env python3
import os
import statistics
import subprocess
import sys
import tempfile
import time

from Xlib import X, display, error


def raica_window(root):
    for child in root.query_tree().children:
        try:
            names = child.get_wm_class() or ()
            if "raica" in (name.lower() for name in names) and child.get_attributes().map_state == X.IsViewable:
                return child
        except error.BadWindow:
            pass
    return None


def has_drawn(root, window):
    offset = window.translate_coords(root, 0, 0)
    image = root.get_image(10 - offset.x, 10 - offset.y, 200, 60, X.ZPixmap, 0xFFFFFFFF)
    return len(set(image.data[0::4])) > 3


def wait_for(check, process):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if process.poll() is not None:
            sys.exit(f"raica exited with code {process.returncode}")
        result = check()
        if result:
            return result
        time.sleep(0.002)
    process.kill()
    sys.exit("raica did not draw a window within 30 seconds")


def resident_megabytes(pid):
    with open(f"/proc/{pid}/status") as status:
        return next(int(line.split()[1]) for line in status if line.startswith("VmRSS:")) / 1024


def measure(binary, root):
    with tempfile.TemporaryDirectory() as config:
        environment = dict(os.environ, RAICA_CONFIG_DIR=config, DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent")
        environment.pop("WAYLAND_DISPLAY", None)
        start = time.monotonic()
        process = subprocess.Popen([binary], env=environment, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            window = wait_for(lambda: raica_window(root), process)
            wait_for(lambda: has_drawn(root, window), process)
            milliseconds = (time.monotonic() - start) * 1000
            time.sleep(5)
            megabytes = resident_megabytes(process.pid)
        finally:
            process.terminate()
            process.wait()
    while raica_window(root):
        time.sleep(0.05)
    time.sleep(0.5)
    return milliseconds, megabytes


def report(name, unit, values):
    print(f"{name}: median {statistics.median(values):.0f} {unit}, range {min(values):.0f}-{max(values):.0f}, {len(values)} runs")


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: measure-startup.py <raica binary> [runs]")
    runs = int(sys.argv[2]) if len(sys.argv) > 2 else 11
    root = display.Display().screen().root
    if raica_window(root):
        sys.exit("close the running Raica window first, or run this under xvfb-run")
    results = [measure(sys.argv[1], root) for _ in range(runs)]
    report("window drawn", "ms", [milliseconds for milliseconds, _ in results])
    report("resident memory after 5 s idle", "MB", [megabytes for _, megabytes in results])


main()
