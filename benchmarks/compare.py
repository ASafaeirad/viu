# /// script
# requires-python = ">=3.11"
# dependencies = ["python-xlib==0.33", "pillow==13.0.0", "nvidia-ml-py==13.620.70"]
# ///
"""Measure unmodified Viu release binaries on a private X server."""

import argparse
import json
import math
import os
import platform
import random
import statistics
import subprocess
import tempfile
import threading
import time
from pathlib import Path

import pynvml as nv
from metrics import MIB, distance, latency, summarize
from PIL import Image, ImageDraw
from Xlib import XK, X, display
from Xlib.ext import xtest

APPS = ("viu", "viu-gpui")
WIDTH, HEIGHT = 1040, 740
COLORS = ((225, 65, 50), (45, 165, 230))
HZ = 60
clock = time.perf_counter


def fixtures(directory, count):
    # Alternating warm/cool images make every selection detectable. The small
    # solid centre is a colour reference. The textured interior moves on pan.
    rng = random.Random(42)
    for i in range(count):
        color = COLORS[i % 2]
        noise = Image.frombytes("L", (1600, 1600), rng.randbytes(1600**2))
        photo = Image.merge(
            "RGB",
            [noise.point(lambda n, c=c: int(c + (n - 128) * 0.22)) for c in color],
        )
        ImageDraw.Draw(photo).rectangle((760, 760, 840, 840), fill=color)
        photo.save(directory / f"{i:03}.jpg", quality=90, subsampling=0)


def gpu_devices():
    try:
        nv.nvmlInit()
        return [
            nv.nvmlDeviceGetHandleByIndex(i) for i in range(nv.nvmlDeviceGetCount())
        ]
    except nv.NVMLError:
        return []


def vram(pid, devices):
    values = []
    for device in devices:
        try:
            for process in nv.nvmlDeviceGetGraphicsRunningProcesses(device):
                if process.pid == pid and process.usedGpuMemory is not None:
                    values.append(process.usedGpuMemory)
        except nv.NVMLError:
            continue
    return sum(values) / MIB if values else None


def memory(pid):
    fields = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith(("VmRSS:", "VmHWM:")):
            key, value, _ = line.split()
            fields[key] = int(value) / 1024
    return fields["VmRSS:"], fields["VmHWM:"]


def cpu_seconds(pid):
    # Fields 14 and 15, after the parenthesised process name.
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


class Monitor:
    def __init__(self, pid, devices):
        self.pid = pid
        self.devices = devices
        self.stop = threading.Event()
        self.gpu = []
        self.worker = threading.Thread(target=self.sample)
        self.worker.start()

    def sample(self):
        while self.devices and not self.stop.is_set():
            value = vram(self.pid, self.devices)
            if value is not None:
                self.gpu.append(value)
            self.stop.wait(0.05)

    def idle(self, seconds):
        start = clock()
        cpu = cpu_seconds(self.pid)
        samples = []
        while clock() - start < seconds:
            samples.append(memory(self.pid)[0])
            time.sleep(0.1)
        return {
            "idle_cpu_pct": 100 * (cpu_seconds(self.pid) - cpu) / (clock() - start),
            "idle_rss_mib": statistics.median(samples),
        }

    def close(self):
        self.stop.set()
        self.worker.join()


class Screen:
    def __init__(self):
        self.display = display.Display()
        self.root = self.display.screen().root
        self.window = None
        self.origin = None

    def find(self, proc, deadline):
        while clock() < deadline and proc.poll() is None:
            for child in self.root.query_tree().children:
                geometry = child.get_geometry()
                if (geometry.width, geometry.height) == (WIDTH, HEIGHT) and (
                    child.get_attributes().map_state == X.IsViewable
                ):
                    self.window = child
                    return
            time.sleep(0.001)
        raise RuntimeError(f"No {WIDTH}x{HEIGHT} window (exit {proc.poll()})")

    def strip(self):
        # One XGetImage samples the backdrop and photo in the same frame.
        return self.window.get_image(
            0, HEIGHT // 2, WIDTH, 1, X.ZPixmap, 0xFFFFFFFF
        ).data

    def colors(self):
        row = self.strip()

        def pixel(x):
            return tuple(row[x * 4 : x * 4 + 3][::-1])  # Xvfb 24-bit BGRX

        return pixel(WIDTH // 2), pixel(60)

    def key(self, name):
        code = self.display.keysym_to_keycode(XK.string_to_keysym(name))
        for kind in (X.KeyPress, X.KeyRelease):
            xtest.fake_input(self.display, kind, code)
        self.display.flush()

    def move(self, offset):
        xtest.fake_input(
            self.display, X.MotionNotify, x=self.origin.x + offset, y=self.origin.y
        )
        self.display.flush()

    def button(self, number, down):
        xtest.fake_input(
            self.display, X.ButtonPress if down else X.ButtonRelease, number
        )
        self.display.flush()

    def observe(self, index, start, baseline):
        samples = []
        target = COLORS[index % 2]
        reached = None
        while clock() - start < 15:
            photo, blur = self.colors()
            now = clock()
            samples.append(((now - start) * 1000, photo, blur))
            if (
                distance(photo, target) < 12
                and (blur[0] - blur[2]) * (-1) ** index > 30
            ):
                reached = reached or now
                if now - reached >= 0.35:
                    return latency(samples, baseline)
            else:
                reached = None
            time.sleep(0.001)
        raise RuntimeError(f"Image {index} did not settle: {photo=}, {blur=}")

    def navigate(self, index):
        baseline = self.colors()
        start = clock()
        self.key("Right")
        return self.observe(index, start, baseline)

    def motion(self, action, seconds):
        self.key("0")
        self.move(0)
        time.sleep(0.4)
        if action == "pan":
            for _ in range(4):
                self.key("equal")
            time.sleep(0.5)
            self.button(1, True)
        previous = self.strip()
        stamps = []
        inputs = []
        start = clock()
        step = 0
        while (elapsed := clock() - start) < seconds:
            if elapsed >= step / HZ:
                if action == "zoom":
                    # The viewers map wheel ticks differently. Both use the same
                    # five keyboard zoom steps from 1x to 4x and back.
                    self.key("equal" if step % 10 < 5 else "minus")
                else:
                    self.move(round(180 * math.sin(step * math.pi / 30)))
                inputs.append((clock() - start) * 1000)
                step += 1
            row = self.strip()
            if row != previous:
                stamps.append((clock() - start) * 1000)
                previous = row
            time.sleep(0.001)
        if action == "pan":
            self.button(1, False)
        if len(stamps) < 3:
            raise RuntimeError(f"No sustained visible changes during {action}")
        return {"changes_ms": stamps, "input_ms": inputs, "seconds": seconds}


def run(binary, directory, devices, args):
    screen = Screen()
    env = dict(os.environ, XDG_STATE_HOME=str(directory / "state"))
    start = clock()
    with subprocess.Popen([binary, directory / "000.jpg"], env=env) as proc:
        monitor = Monitor(proc.pid, devices)
        try:
            screen.find(proc, start + 15)
            startup = screen.observe(0, start, None)
            screen.window.set_input_focus(X.RevertToParent, X.CurrentTime)
            screen.origin = screen.root.translate_coords(
                screen.window, WIDTH // 2, HEIGHT // 2
            )
            screen.move(0)
            screen.display.sync()
            # Allow thumbnail workers, control auto-hide and fades to finish.
            time.sleep(3)
            result = {"app": binary.name, "startup": startup, **monitor.idle(args.idle)}
            for visit in ("first", "repeat"):
                result[visit] = [
                    {"index": i, **screen.navigate(i)} for i in range(1, args.images)
                ]
                if visit == "first":
                    # Match the starting photo and hidden toolbar on both passes.
                    screen.navigate(0)
                    time.sleep(3)
            for action in ("zoom", "pan"):
                result[action] = screen.motion(action, args.motion)
            result["peak_rss_mib"] = memory(proc.pid)[1]
            result["peak_vram_mib"] = max(monitor.gpu, default=None)
            return result
        finally:
            monitor.close()
            screen.display.close()
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()


def report(summary):
    def cell(value):
        if value is None:
            return "unavailable"
        if isinstance(value, dict):
            return f"{value['median']:.2f} / {value['p95']:.2f} / {value['p99']:.2f}"
        return f"{value:.2f}"

    print("\nDistributions show median / p95 / p99")
    print(f"{'Metric':<26}{'Rune':>29}{'GPUI CE':>29}")
    for metric in summary[APPS[0]]:
        print(
            f"{metric:<26}"
            + "".join(f"{cell(summary[app][metric]):>29}" for app in APPS)
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=3, help="paired runs")
    parser.add_argument("--images", type=int, default=8, help="even number of JPEGs")
    parser.add_argument("--idle", type=float, default=5, help="idle sampling seconds")
    parser.add_argument("--motion", type=float, default=3, help="seconds per motion")
    parser.add_argument(
        "--output", type=Path, default=Path("target/benchmarks/latest.json")
    )
    args = parser.parse_args()
    if (
        args.images < 2
        or args.images % 2
        or args.runs < 1
        or not all(math.isfinite(x) and x >= 1 for x in (args.idle, args.motion))
    ):
        parser.error(
            "Use an even image count >= 2, at least one pair and durations >= 1s"
        )
    if os.environ.get("VIU_BENCH_XVFB") != "1":
        parser.error("Start with ./benchmarks/run to isolate keyboard and mouse input")
    devices = gpu_devices()
    release = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release"
    runs = []
    with tempfile.TemporaryDirectory() as folder:
        directory = Path(folder)
        fixtures(directory, args.images)
        for i in range(args.runs):
            for app in APPS if i % 2 == 0 else reversed(APPS):
                print(f"Pair {i + 1}/{args.runs} — {app}", flush=True)
                runs.append(run(release / app, directory, devices, args))
    summary = {
        app: summarize([r for r in runs if r["app"] == app], release / app)
        for app in APPS
    }
    data = {
        "settings": {
            **vars(args),
            "output": str(args.output),
            "input_hz": HZ,
            "window": [WIDTH, HEIGHT],
            "backend": "X11/Xvfb",
        },
        "host": platform.platform(),
        "nvml_devices": [nv.nvmlDeviceGetName(device) for device in devices],
        "summary": summary,
        "runs": runs,
    }
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_text(json.dumps(data, indent=2) + "\n")
    report(summary)
    print(f"Raw samples and summary saved to {args.output}")


if __name__ == "__main__":
    main()
