"""Real offline Editor packets. Only the HTTP and WebSocket peers are mocked."""
import copy
import hashlib
import json
import os
import sys
import unittest
import uuid
from contextlib import nullcontext
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import block_pushes as packets

team = import_module("native-pilot-team")
deployment = import_module("check-deployment")
TASK = "da1721ed-891d-43c2-b794-2db703929f61"
PAGE = dict(id=str(uuid.UUID(int=101)), title="Meeting", revision=0)


def socket(initial, pushes):
    ws = Mock()
    events = [dict(type="snapshot", snapshot=dict(page=PAGE, update=initial))]
    events.extend(dict(push, type="applied", revision=i) for i, push in enumerate(pushes, 1))
    ws.recv.side_effect = [json.dumps(event) for event in events]
    return ws


def snapshot(page):
    return dict(page=dict(PAGE, revision=len(page["pushes"])), update=page["snapshot"])


class BlockPushTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.team = packets.generate("team")
        cls.deployment = packets.generate("deployment", TASK)

    def test_rust_outputs_have_exact_ids_and_bytes(self):
        self.assertEqual(self.team["initial"], self.deployment["initial"])
        self.assertEqual(self.deployment["task_id"], TASK)
        pushes = (self.team["team"]["pushes"] + self.deployment["pilot"]["pushes"]
                  + self.deployment["restored"]["pushes"])
        self.assertEqual([p["change_id"] for p in pushes], [str(uuid.UUID(int=i)) for i in range(1, 84)])
        # Pin the two synthetic Rust outputs, including the opaque updates and full snapshots.
        for fixture, digest in (
            (self.team, "7dc6f60476e58185a314a71acf0d9ba63d096728ec2d01565bcb24f105af8e54"),
            (self.deployment, "d98a4d9954457ad7734efe4a7963f554e39c2e4e249d05707ba8d8f6d6aa6c5b"),
        ):
            raw = json.dumps(fixture, sort_keys=True, separators=(",", ":")) + "\n"
            self.assertEqual(hashlib.sha256(raw.encode()).hexdigest(), digest)

    def test_bad_task_ids_fail_before_invoking_cargo(self):
        with patch.object(packets.subprocess, "check_output") as cargo:
            for task in (None, 1, "", str(uuid.UUID(int=0)), TASK.upper(), TASK.replace("-", "")):
                with self.subTest(task=task), self.assertRaises(RuntimeError):
                    packets.generate("deployment", task)
            cargo.assert_not_called()

    def test_cargo_receives_no_database_or_profile_settings(self):
        hidden = {"DATABASE_URL", "TEST_DATABASE_URL", "NERVEBOARD_DATA_DIR", "PGPASSWORD"}
        with patch.dict(os.environ, dict.fromkeys(hidden, "synthetic")), \
             patch.object(packets.subprocess, "check_output", return_value=json.dumps(self.deployment)) as cargo:
            packets.generate("deployment", TASK)
        self.assertTrue(hidden.isdisjoint(cargo.call_args.kwargs["env"]))
        self.assertEqual(cargo.call_args.args[0][-3:], ["--", "deployment", TASK])

    def test_malformed_output_rejected_before_send(self):
        fixture = self.deployment
        pilot = fixture["pilot"]
        text, link = pilot["pushes"]
        for raw in (b"{", b"null", json.dumps(self.team), json.dumps(dict(fixture, format="legacy")),
                    json.dumps(dict(fixture, task_id=PAGE["id"])), json.dumps(dict(fixture, initial=[]))):
            with patch.object(packets.subprocess, "check_output", return_value=raw), self.assertRaises(RuntimeError):
                packets.generate("deployment", TASK)
        bad = [dict(link, update=u) for u in ([], [True], [-1], [256], [1.0], [0] * (256 * 1024 + 1))]
        bad.extend([dict(link, change_id=text["change_id"]), dict(link, update=text["update"]),
                    dict(link, type="applied"), dict(link, extra=True)])
        pages = [dict(pilot, pushes=[text, push]) for push in bad]
        pages.extend([dict(pilot, pushes=[text]), dict(pilot, pushes=[link, text]), dict(pilot, snapshot=[False])])
        for page in pages:
            raw = json.dumps(dict(fixture, pilot=page))
            with patch.object(packets.subprocess, "check_output", return_value=raw), self.assertRaises(RuntimeError):
                packets.generate("deployment", TASK)

    def run_team(self, change=None):
        page = self.team["team"]
        pushes = page["pushes"]
        # Commits need not arrive in submission order within a round.
        order = [push for start in range(0, 80, 8) for push in reversed(pushes[start:start + 8])]
        clients = []
        for index in range(8):
            events = copy.deepcopy(order)
            if index == 7 and change:
                change(events)
            clients.append(socket(self.team["initial"], events))
        connect = Mock(side_effect=[nullcontext(ws) for ws in clients])
        api = Mock(side_effect=lambda path, **kw: snapshot(page) if path.startswith("pages/") else {"token": "test"})
        seed = api, dict(id="space", workspace_id="workspace"), PAGE
        with patch.dict(sys.modules, {"websockets.sync.client": SimpleNamespace(connect=connect)}), \
             patch.object(team.smoke, "seed_page", return_value=seed), patch("builtins.print") as printed:
            team.exercise("127.0.0.1:49152", self.team)
        printed.assert_called_once_with("8 accounts, 80 edits, 640 ordered deliveries")
        for index, ws in enumerate(clients):
            self.assertEqual([json.loads(c.args[0]) for c in ws.send.call_args_list], pushes[index::8])
            self.assertEqual(ws.recv.call_count, 81)

    def test_all_eight_receive_the_same_80_commits(self):
        self.run_team()

    def test_single_reader_disagreement_duplicate_and_modified_update_fail(self):
        for change in (lambda events: events.__setitem__(slice(0, 2), events[1::-1]),
                       lambda events: events.__setitem__(1, events[0]),
                       lambda events: events[0].update(update=[1])):
            with self.assertRaises(RuntimeError):
                self.run_team(change)

    def test_write_pilot_and_restored_with_reader(self):
        for name in ("pilot", "restored"):
            page = self.deployment[name]
            writer, reader = [socket(self.deployment["initial"], page["pushes"]) for _ in range(2)]
            api = Mock()
            api.socket.side_effect = [nullcontext(writer), nullcontext(reader)]
            api.api.return_value = snapshot(page)
            observer = "viewer" if name == "restored" else None
            deployment.write_page(api, PAGE, "owner", self.deployment["initial"], page, observer=observer)
            self.assertEqual([json.loads(c.args[0]) for c in writer.send.call_args_list], page["pushes"])
            calls = [call(PAGE["id"], "owner")]
            if observer:
                calls.append(call(PAGE["id"], observer))
            self.assertEqual(api.socket.call_args_list, calls)
            self.assertEqual(reader.recv.call_count, 2 if observer else 0)
            reader.send.assert_not_called()
            api.api.assert_called_once_with("pages/" + PAGE["id"], "owner")

    def test_bad_first_ack_stops_before_task_link(self):
        initial = self.deployment["initial"]
        page = self.deployment["pilot"]
        text, link = page["pushes"]
        for wrong in (link, dict(text, update=[1]), dict(text, change_id=link["change_id"])):
            writer = socket(initial, [wrong])
            api = Mock()
            api.socket.return_value = nullcontext(writer)
            with self.assertRaises(RuntimeError):
                deployment.write_page(api, PAGE, "owner", initial, page)
            writer.send.assert_called_once()
            api.api.assert_not_called()

    def test_bad_restored_reader_ack_and_wrong_saved_snapshot_fail(self):
        initial = self.deployment["initial"]
        page = self.deployment["restored"]
        for corrupt_reader in (True, False):
            api = Mock()
            writer = socket(initial, page["pushes"])
            reader = socket(initial, [dict(page["pushes"][0], update=[1])] if corrupt_reader else page["pushes"])
            api.socket.side_effect = [nullcontext(writer), nullcontext(reader)]
            api.api.return_value = dict(snapshot(page), update=initial)
            with self.assertRaises(RuntimeError):
                deployment.write_page(api, PAGE, "owner", initial, page, observer="viewer")
            self.assertEqual(api.api.call_count, 0 if corrupt_reader else 1)

    def test_wrong_initial_or_boolean_wire_values_fail(self):
        initial = self.team["initial"]
        for wrong in ([], initial[:-1], [True, *initial[1:]]):
            with self.assertRaises(RuntimeError):
                packets.check_open(socket(wrong, []), PAGE, initial)
        push = self.team["team"]["pushes"][0]
        event = dict(push, type="applied", revision=1)
        for wrong in (dict(event, revision=True), dict(event, revision=1.0), dict(event, type="push"),
                      dict(event, update=[True, *push["update"][1:]])):
            with self.assertRaises(RuntimeError):
                packets.check_applied(wrong, push, 1)
