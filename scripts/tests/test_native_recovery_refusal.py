"""B6.4h: synthetic streams and observations only; no sockets, GUI or database."""
import json
import sys
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from importlib import import_module
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_core_scripts import observation
from test_native_recovery_before_ack import APPLIED, CHANGE, INITIAL, PAGE, PUSH, frame, streams

refusal = import_module("native-recovery-refusal")
DENIED = dict(type="error", error=dict(code="forbidden", message="This page is read-only"))
WIRE = frame(PUSH, b"abcd")
USER = "00000000-0000-0000-0000-000000000003"
CHANGES = [dict(seq=1, id=CHANGE, update=PUSH["update"], rejected=False),
           dict(seq=2, id="00000000-0000-0000-0000-000000000005", update=[12, 13], rejected=False),
           dict(seq=3, id="00000000-0000-0000-0000-000000000004", update=[21, 23], rejected=False)]
QUEUED = dict(snapshot=[9, 11], version=USER, changes=CHANGES, recorded_held=[], draft=None)
HELD = [dict(CHANGES[0], rejected=True), *CHANGES[1:]]
REFUSED = dict(QUEUED, changes=HELD, recorded_held=HELD, draft="Да!")


class RefusalRelayTests(unittest.TestCase):
    def test_only_the_replayed_head_crosses_the_role_change_gate(self):
        relay = refusal.RefusalRelay()
        relay.expected.put((INITIAL, "queued"))
        client, peer, opened, sent = streams(INITIAL, WIRE)
        relay(client, peer)
        self.assertEqual(relay.wait("withheld"), PUSH)
        relay.wait("closed")
        self.assertEqual(sent.getvalue(), b"")
        self.assertEqual(client.wfile.getvalue(), opened)

        relay.expected.put((INITIAL, PUSH))
        replay = frame(PUSH, b"wxyz")
        client, peer, opened, sent = streams(INITIAL, replay, DENIED)
        with ThreadPoolExecutor(max_workers=1) as pool:
            job = pool.submit(relay, client, peer)
            try:
                self.assertEqual(relay.wait("replay"), PUSH)
                self.assertEqual(sent.getvalue(), b"")
                self.assertEqual(client.wfile.getvalue(), opened)
                relay.release.set_result(None)
                job.result()
            finally:
                relay.release.cancel()
        self.assertEqual(relay.wait("forwarded"), DENIED)
        self.assertEqual(client.wfile.getvalue(), opened + frame(DENIED))
        self.assertEqual(sent.getvalue(), replay)
        relay.wait("closed")

    def test_wrong_error_or_applied_cannot_become_a_refusal(self):
        for reply in (APPLIED, dict(type="error", error=dict(code="forbidden", message="No access")),
                      dict(type="error", error=dict(code="page_full", message="Page size limit reached"))):
            with self.subTest(reply=reply):
                relay = refusal.RefusalRelay()
                relay.expected.put((INITIAL, PUSH))
                client, peer, opened, sent = streams(INITIAL, WIRE, reply)
                relay.release.set_result(None)
                relay(client, peer)
                relay.wait("replay")
                with self.assertRaises(RuntimeError) as failure:
                    relay.wait("forwarded")
                self.assertRegex(str(failure.exception.__cause__), "read-only Push refusal")
                self.assertEqual(client.wfile.getvalue(), opened)
                self.assertEqual(sent.getvalue(), WIRE)

    def test_buffered_tail_or_reopened_push_cannot_look_like_eof(self):
        for phase, first, events in (("queued", WIRE, ["withheld"]), (PUSH, WIRE, ["replay", "forwarded"]),
                                     ("reopened", b"", ["snapshot"])):
            with self.subTest(phase=phase):
                relay = refusal.RefusalRelay()
                relay.expected.put((INITIAL, phase))
                client, peer, _, sent = streams(INITIAL, first + WIRE, DENIED)
                relay.release.set_result(None)
                relay(client, peer)
                for event in events:
                    relay.wait(event)
                with self.assertRaises(RuntimeError) as failure:
                    relay.wait("closed")
                self.assertRegex(str(failure.exception.__cause__), "Unexpected additional")
                self.assertEqual(sent.getvalue(), WIRE if phase == PUSH else b"")

    def test_reopen_requires_snapshot_and_rejects_extra_subscription(self):
        relay = refusal.RefusalRelay()
        relay.expected.put((INITIAL, "reopened"))
        client, peer, opened, sent = streams(INITIAL, b"")
        relay(client, peer)
        relay.wait("snapshot")
        relay.wait("closed")
        self.assertEqual(client.wfile.getvalue(), opened)
        self.assertEqual(sent.getvalue(), b"")
        relay(client, peer)
        with self.assertRaisesRegex(RuntimeError, "Unexpected subscription"):
            relay.wait("snapshot")


class RefusalEvidenceTests(unittest.TestCase):
    def test_baseline_requires_all_native_changes_and_exact_wire_head(self):
        refusal.check_queued(QUEUED, PUSH, INITIAL)
        for edit in (dict(changes=CHANGES[:2]), dict(changes=HELD), dict(draft="Да!"),
                     dict(changes=CHANGES[::-1]), dict(snapshot=INITIAL["update"]),
                     dict(changes=[dict(CHANGES[0], update=[1]), *CHANGES[1:]])):
            with self.subTest(edit=edit), self.assertRaises(RuntimeError):
                refusal.check_queued(QUEUED | edit, PUSH, INITIAL)

    def test_retained_tail_requires_first_rejection_and_readable_draft(self):
        refusal.check_refused(QUEUED, REFUSED)
        for edit in (dict(recorded_held=HELD[:1]), dict(draft=None), dict(draft="Да"),
                     dict(snapshot=[9]), dict(version=CHANGE), dict(changes=CHANGES),
                     dict(changes=[HELD[0], HELD[2], HELD[1]]), dict(changes=HELD[:2])):
            with self.subTest(edit=edit), self.assertRaises(RuntimeError):
                refusal.check_refused(QUEUED, REFUSED | edit)
        for edit in (dict(seq=7), dict(id=PAGE), dict(update=[23, 21]), dict(rejected=True)):
            changed = [*HELD[:2], HELD[2] | edit]
            with self.subTest(edit=edit), self.assertRaises(RuntimeError):
                refusal.check_refused(QUEUED, dict(REFUSED, changes=changed, recorded_held=changed))

    def test_reopen_shows_server_prefix_and_recorded_refusal_not_read_only_access(self):
        ui = Mock()
        state = observation("Да!", ready=False) | dict(connected=False, pending=3, held=3,
                                                       error="forbidden: This page is read-only")
        label = "Не готов · Нет связи · очередь 3 · удержано 3 · черновик: на диске"
        ui.element.side_effect = lambda key: dict(label=label if key == "id:note-live-state" else json.dumps(state))
        refusal.held_view(ui, reopened=False)
        state["error"] = "Block queue held: recorded server refusal"
        with self.assertRaises(RuntimeError):
            refusal.held_view(ui, reopened=True)
        state["blocks"][0]["text"] = ""
        refusal.held_view(ui, reopened=True)
        state["error"] = "Block queue held: note is read only or archived"
        with self.assertRaises(RuntimeError):
            refusal.held_view(ui, reopened=True)

    def test_role_gate_restarts_and_closed_writer_evidence(self):
        binary = Path("synthetic/artifact/client")
        profile = Path("synthetic/client-writer")
        endpoint = "127.0.0.1:49230"
        writer = dict(id=USER, email="writer@example.test", display_name="Борис")
        page = dict(INITIAL["page"], space_id="space")  # false archived omitted by serde
        space = dict(id="space", workspace_id="workspace")
        relay = refusal.RefusalRelay()
        phases, logins, exits = [], [], []
        role = "member"

        def api(path, **kwargs):
            nonlocal role
            if path == "auth/register":
                return dict(user=writer)
            if path == f"pages/{PAGE}":
                return dict(INITIAL, page=page)
            if path == f"spaces/space/members/{USER}":
                self.assertEqual(kwargs["method"], "PATCH")
                self.assertEqual((len(logins), len(phases), relay.release.done()),
                                 (2, 1, False) if kwargs["role"] == "viewer" else (2, 2, True))
                role = kwargs["role"]
            member = dict(user=writer, role=role)
            return member if kwargs else [member]

        @contextmanager
        def window(*args, **kwargs):
            self.assertEqual(role, "member")
            self.assertEqual(kwargs, dict(profile=profile) if logins else {})
            self.assertEqual(len(logins), len(phases))
            logins.append(args)
            ui = Mock(profile=profile)
            ui.proc.pid, ui.proc.returncode = len(logins), None
            yield ui
            ui.proc.returncode = 0
            exits.append(ui.proc.pid)

        def disk(path, server, user, page_id, *, writer_closed, wal_copy):
            self.assertTrue(writer_closed)
            self.assertEqual(len(exits), len(phases) + 1)
            self.assertEqual((path, server, user, page_id), (profile, endpoint, USER, PAGE))
            phases.append(wal_copy.name)
            return QUEUED if len(phases) == 1 else REFUSED

        def wait(event):
            if event == "forwarded":
                self.assertEqual(role, "viewer")
                self.assertTrue(relay.release.done())
                return DENIED
            if event in ("replay", "withheld"):
                return PUSH

        with patch.object(refusal.duo, "window", window), patch.object(refusal, "switch"), \
             patch.object(refusal.ack, "pending_view", return_value={}), patch.object(relay, "wait", wait), \
             patch.object(refusal, "held_view", return_value={}), patch.object(Path, "write_text"), \
             patch.object(refusal.recovery, "disk_evidence", disk):
            refusal.exercise(binary, endpoint, api, space, page, lambda: [], relay)
        self.assertEqual(logins, [logins[0]] * 3)
        self.assertEqual(logins[0][1], endpoint)
        self.assertEqual(logins[0][4], writer["email"])
        self.assertEqual(phases, [f"disk-evidence-client-writer-{p}" for p in ("queued", "refused", "reopened")])
