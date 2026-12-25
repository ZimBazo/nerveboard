"""Synthetic WebSocket streams and outbox evidence; no sockets or profiles."""
import json
import sys
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from importlib import import_module
from io import BytesIO
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
ack = import_module("native-recovery-before-ack")

PAGE = "00000000-0000-0000-0000-000000000001"
CHANGE = "00000000-0000-0000-0000-000000000002"
INITIAL = dict(page=dict(id=PAGE, revision=0), update=[9])
SAVED = dict(page=dict(id=PAGE, revision=1), update=[9, 8, 7])
PUSH = dict(type="push", change_id=CHANGE, update=[0, 128, 255, 1])
APPLIED = dict(PUSH, type="applied", revision=1)
UPGRADE = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n"


def frame(message, key=b""):
    data = json.dumps(message).encode()
    size = len(data)
    length = bytes([size]) if size < 126 else b"\x7e" + size.to_bytes(2, "big")
    if key:
        length = bytes([length[0] | 128]) + length[1:]
        data = bytes(b ^ key[i % 4] for i, b in enumerate(data))
    return b"\x81" + length + key + data


def streams(snapshot, push_wire, applied=APPLIED):
    opened = UPGRADE + frame(dict(type="snapshot", snapshot=snapshot))
    client = SimpleNamespace(path=f"/api/v1/pages/{PAGE}/sync", rfile=BytesIO(push_wire), wfile=BytesIO())
    sent = BytesIO()
    peer = SimpleNamespace(makefile=lambda mode: BytesIO(opened + frame(applied)), sendall=sent.write)
    return client, nullcontext(peer), opened, sent


class BeforeAckTests(unittest.TestCase):
    def test_first_ack_is_lost_and_only_exact_replay_gets_released_ack(self):
        relay = ack.AckRelay()
        relay.expected.put((INITIAL, None))
        first = frame(PUSH, b"abcd")
        client, peer, opened, sent = streams(INITIAL, first)
        relay(client, peer)
        held = relay.wait("held")
        self.assertEqual(held, dict(push=PUSH, applied=APPLIED))
        relay.wait("closed")
        self.assertEqual(sent.getvalue(), first)
        self.assertEqual(client.wfile.getvalue(), opened)

        # A new socket uses a different mask; the queued ID and update must match.
        relay.expected.put((SAVED, held["push"]))
        retry = frame(PUSH, b"wxyz")
        client, peer, opened, sent = streams(SAVED, retry)
        with ThreadPoolExecutor(max_workers=1) as worker:
            run = worker.submit(relay, client, peer)
            try:
                self.assertEqual(relay.wait("held"), held)
                self.assertEqual(sent.getvalue(), retry)
                self.assertEqual(client.wfile.getvalue(), opened)
                relay.check_open()
                relay.release.set_result(None)
                run.result()
            finally:
                relay.release.cancel()
        relay.wait("forwarded")
        relay.wait("closed")
        self.assertEqual(client.wfile.getvalue(), opened + frame(APPLIED))
        self.assertTrue(relay.events.empty())

    def test_changed_replay_is_stopped_before_upstream_write(self):
        for change in (dict(change_id=PAGE), dict(update=[0, 255, 128, 1])):
            with self.subTest(change=change):
                relay = ack.AckRelay()
                relay.expected.put((SAVED, PUSH))
                client, peer, opened, sent = streams(SAVED, frame(PUSH | change, b"mask"))
                relay(client, peer)
                with self.assertRaises(RuntimeError) as failure:
                    relay.wait("held")
                self.assertRegex(str(failure.exception.__cause__), "queued ID or bytes")
                self.assertEqual(sent.getvalue(), b"")
                self.assertEqual(client.wfile.getvalue(), opened)

    def test_mismatched_applied_is_never_held_or_forwarded(self):
        for change in (dict(change_id=PAGE), dict(update=[0, 128, 254, 1]), dict(revision=2), dict(revision=True)):
            with self.subTest(change=change):
                relay = ack.AckRelay()
                relay.expected.put((SAVED, PUSH))
                relay.release.set_result(None)
                wire = frame(PUSH, b"mask")
                client, peer, opened, sent = streams(SAVED, wire, APPLIED | change)
                relay(client, peer)
                with self.assertRaises(RuntimeError) as failure:
                    relay.wait("held")
                self.assertRegex(str(failure.exception.__cause__), "Expected Applied")
                self.assertEqual(sent.getvalue(), wire)
                self.assertEqual(client.wfile.getvalue(), opened)

    def test_crash_evidence_requires_one_exact_pending_packet_and_saved_snapshot(self):
        packet = dict(id=CHANGE, update=[0, 128, 255, 1], rejected=False)
        disk = dict(changes=[packet], snapshot=[9, 8, 7], recorded_held=[], draft=None)
        ack.check_durable(disk, PUSH, SAVED)
        for change in (dict(changes=[]), dict(changes=[packet, packet]), dict(changes=[dict(packet, id=PAGE)]),
                       dict(changes=[dict(packet, update=[0, 128, 255])]), dict(changes=[dict(packet, rejected=True)]),
                       dict(snapshot=INITIAL["update"]), dict(recorded_held=[packet]), dict(draft="held")):
            with self.subTest(change=change), self.assertRaisesRegex(RuntimeError, "unconfirmed packet"):
                ack.check_durable(disk | change, PUSH, SAVED)
