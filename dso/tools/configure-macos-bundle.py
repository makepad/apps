"""Set the DSO viewer's LAN discovery metadata before signing its .app bundle."""
import argparse
import plistlib
from pathlib import Path


def configure(app):
    info = app / "Contents/Info.plist"
    raw = info.read_bytes()
    data = plistlib.loads(raw)
    services = data.setdefault("NSBonjourServices", [])
    if "_scpi-raw._tcp" not in services:
        services.append("_scpi-raw._tcp")
    data.setdefault("NSLocalNetworkUsageDescription", "Find your oscilloscope and display its live waveforms.")
    # Older installers pinned the viewer to a local SSH tunnel at startup.
    env = data.get("LSEnvironment", {})
    if env.get("MAKEPAD_DSO_ADDR") == "127.0.0.1:15555":
        del env["MAKEPAD_DSO_ADDR"]
        if not env:
            del data["LSEnvironment"]
    fmt = plistlib.FMT_BINARY if raw.startswith(b"bplist") else plistlib.FMT_XML
    info.write_bytes(plistlib.dumps(data, fmt=fmt, sort_keys=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    configure(parser.parse_args().app)
