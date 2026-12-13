"""Linux USB seat classification, HDMI ownership and device detach."""
import collections
import fcntl
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch

seat = runpy.run_path(str(Path(__file__).with_name("rigol-usb-seat.py")))
Device, wire, event = (seat[k] for k in ("Device", "WIRE", "EVENT"))


def bits(*codes):
    return sum(1 << code for code in codes)


def report(*values):
    return b"".join(event.pack(0, 0, *value) for value in values)


class ExternalSeat(unittest.TestCase):
    def test_capabilities_exclude_panel_cec_and_consumer_only_inputs(self):
        classify = seat["classify"]
        self.assertEqual(classify(bits(0x14a), 0), (False, False))
        self.assertEqual(classify(bits(116, 225), 0), (False, False))
        self.assertEqual(classify(bits(16, 28, 30, 42, 44, 57), 0), (True, False))
        self.assertEqual(classify(bits(0x110, 0x111), bits(0, 1, 8)), (False, True))

    def test_unplug_releases_only_the_missing_devices_keys(self):
        counts = collections.Counter()
        first, second = Device(-1, True, False), Device(-1, True, False)
        self.assertEqual(list(wire.iter_unpack(first.filter(report((1, 42, 1), (1, 30, 1)), counts))),
                         [(1, 42, 1), (1, 30, 1)])
        self.assertFalse(second.filter(report((1, 42, 1), (2, 0, 10), (1, 0x110, 1)), counts))
        self.assertEqual(list(wire.iter_unpack(first.release(counts))), [(1, 30, 0)])
        self.assertEqual(list(wire.iter_unpack(second.release(counts))), [(1, 42, 0)])
        self.assertFalse(counts)

    def test_lost_report_releases_a_mouse_button_and_drops_old_motion(self):
        mouse, counts = Device(-1, False, True), collections.Counter()
        data = ((1, 30, 1), (1, 0x110, 1), (2, 0, 3), (0, 3, 0), (2, 0, 99), (0, 0, 0), (2, 1, 8))
        self.assertEqual(list(wire.iter_unpack(mouse.filter(report(*data), counts))),
                         [(1, 0x110, 1), (2, 0, 3), (1, 0x110, 0), (0, 0, 0), (2, 1, 8)])

    def test_presentation_requires_live_hdmi_and_the_exclusive_kernel_lock(self):
        presenting = seat["presenting"]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "status").write_text("connected")
            (root / "enabled").write_text("enabled")
            marker = root / "wm-hdmi-active"
            with patch.dict(presenting.__globals__, CONNECTOR=root, MARKER=marker):
                self.assertFalse(presenting())
                with marker.open("w") as owner:
                    self.assertFalse(presenting())
                    fcntl.flock(owner, fcntl.LOCK_EX)
                    self.assertTrue(presenting())
                    for name, value, restore in [("enabled", "disabled", "enabled"), ("status", "disconnected", "connected")]:
                        (root / name).write_text(value)
                        self.assertFalse(presenting())
                        (root / name).write_text(restore)
                self.assertFalse(presenting())


if __name__ == "__main__":
    unittest.main()
