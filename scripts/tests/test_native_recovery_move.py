"""B9.3 Kit transcripts with synthetic observations. No clients, server or network."""
import copy
import json
import os
import sys
import threading
import unittest
import uuid
from contextlib import contextmanager, nullcontext
from importlib import import_module
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_core_scripts import observation

move = import_module("native-recovery-move")
smoke = move.smoke


class RecoveryMoveTests(unittest.TestCase):
    def setUp(self):
        self.first = smoke.paragraph("План")
        self.second = dict(smoke.paragraph("Срок"), id="split")
        self.edited = dict(self.second, text="Срок!")
        initial = observation() | dict(blocks=[self.first, self.second],
                                       selection=dict(start=9, end=9, reversed=False))
        disconnected = initial | dict(connected=False, error="offline")
        queued = disconnected | dict(blocks=[self.second, self.first], pending=1)
        final = observation() | dict(blocks=[self.edited, self.first])
        self.states = dict(
            empty=observation(), initial=initial, disconnected=disconnected, queued=queued,
            editing=initial, edited=initial | dict(blocks=[self.first, self.edited]),
            isolated=queued, reconnecting=final | dict(pending=1), owner=final, peer=final,
        )
        self.journal = [["page", author, n, str(uuid.UUID(int=n)), "ff"]
                        for n, author in enumerate(["a"] * 9 + ["b", "a"], 1)]

    def exercise(self, *, phase=None, wrong=None, before=None, after=None):
        self.offline = threading.Event()
        self.events = []

        def window(name, phases):
            ui = Mock()
            ui.name = name
            steps = iter(phases)

            def element(selector):
                if selector == smoke.NOTE_INPUT:
                    return {}
                self.assertEqual(selector, smoke.NOTE_STATE)
                ui.step = next(steps)
                self.events.append((name, ui.step, self.offline.is_set()))
                state = self.states[ui.step]
                if ui.step == phase:
                    state = state | wrong
                return {"label": json.dumps(state)}

            def command(line):
                if line == "wait 100":
                    # A mismatched synthetic view never advances on its own.
                    raise RuntimeError(f"stuck at {ui.step}")
                self.events.append((name, line, self.offline.is_set()))

            ui.element.side_effect = element
            ui.command.side_effect = command
            return ui

        self.owner = window("owner", ["empty", "initial", "disconnected", "queued", "isolated",
                                      "reconnecting", "owner"])
        self.owner.note_blocks.return_value = dict(blocks=[self.first, dict(self.second, text="")])
        self.peer = window("peer", ["empty", "initial", "editing", "edited", "peer"])

        def changes():
            if self.offline.is_set():
                return self.journal[:-1] if before is None else before
            return self.journal if after is None else after

        return move.exercise(self.owner, self.peer, self.offline, changes, "page", dict(owner="a", peer="b"))

    def test_move_stays_queued_while_peer_edits_same_id_in_original_position(self):
        proof = self.exercise()
        self.assertEqual(self.owner.append.call_args_list, [call("План"), call("Срок")])
        self.peer.at_end.assert_called_once_with()
        self.assertEqual(self.events, [
            ("owner", "empty", False), ("peer", "empty", False), ("owner", "key enter", False),
            ("owner", "initial", False), ("peer", "initial", False),
            ("owner", "disconnected", True), ("owner", "key alt-up", True), ("owner", "queued", True),
            ("peer", "editing", True), ("peer", 'type "!"', True), ("peer", "edited", True),
            ("owner", "isolated", True), ("owner", "reconnecting", False),
            ("owner", "owner", False), ("peer", "peer", False),
        ])
        self.assertEqual(proof["offline"]["revision"], 10)
        self.assertEqual(proof["journal"], self.journal)
        for side in ("owner", "peer"):
            self.assertEqual(proof["final"][side]["blocks"], [self.edited, self.first])
            self.assertEqual(proof["final"][side]["pending"], 0)

    def test_no_move_before_disconnect_or_early_delivery_in_either_direction(self):
        for phase, wrong in (
            ("disconnected", dict(connected=True, error=None)), ("disconnected", dict(pending=1)),
            ("queued", dict(pending=0)), ("queued", dict(blocks=[self.first, self.second])),
            ("editing", dict(blocks=[self.second, self.first])), ("edited", dict(pending=1)),
            ("edited", dict(blocks=[self.edited, self.first])), ("isolated", dict(pending=0)),
            ("isolated", dict(blocks=[self.edited, self.first])),
        ):
            with self.subTest(phase=phase, wrong=wrong):
                with self.assertRaisesRegex(RuntimeError, f"stuck at {phase}"):
                    self.exercise(phase=phase, wrong=wrong)
                self.assertFalse(self.offline.is_set())
                if phase == "disconnected":
                    self.assertNotIn(call("key alt-up"), self.owner.command.call_args_list)
                if phase in ("disconnected", "queued", "editing"):
                    self.assertNotIn(call('type "!"'), self.peer.command.call_args_list)

    def test_both_final_views_require_original_ids_exact_text_order_and_empty_queues(self):
        for side in ("owner", "peer"):
            for wrong in (dict(blocks=[self.second, self.first]), dict(blocks=[self.first, self.edited]),
                          dict(blocks=[dict(self.edited, id="copy"), self.first]),
                          dict(blocks=[self.edited, dict(self.first, id="other")]),
                          dict(blocks=[self.edited]), dict(pending=1), dict(connected=False)):
                with self.subTest(side=side, wrong=wrong), self.assertRaisesRegex(RuntimeError, f"stuck at {side}"):
                    self.exercise(phase=side, wrong=wrong)

    def test_detects_early_move_duplicate_wrong_author_and_rewritten_history(self):
        swapped = copy.deepcopy(self.journal)
        swapped[-1][1] = "b"
        changed = copy.deepcopy(self.journal)
        changed[-2][-1] = "00"
        for kwargs in (dict(before=self.journal), dict(after=self.journal[:-1]),
                       dict(after=self.journal + [self.journal[-1]]), dict(after=swapped), dict(after=changed)):
            with self.subTest(kwargs=kwargs), self.assertRaises(RuntimeError):
                self.exercise(**kwargs)
            self.assertFalse(self.offline.is_set())

    def test_no_pin_or_server_before_explicit_test_database_validation(self):
        for env in ({}, {"TEST_DATABASE_URL": ""}, {"TEST_DATABASE_URL": "postgres://db.example.org/run_test"}):
            with self.subTest(env=env), patch.dict(os.environ, env, clear=True), \
                 patch.object(move.duo, "pinned_client") as pin, patch.object(smoke, "isolated_server") as server:
                with self.assertRaisesRegex(RuntimeError, "TEST_DATABASE_URL"):
                    move.main()
                pin.assert_not_called()
                server.assert_not_called()

    def test_only_owner_uses_proxy_and_both_writers_exit_before_disk_checks(self):
        binary = Path("run/artifact/client")
        page = dict(id="page", revision=0)
        api = Mock(side_effect=[dict(id="a"), dict(page=dict(page, revision=11), update=[1])])
        changes = Mock(return_value=self.journal)
        endpoints, exited = {}, []

        @contextmanager
        def window(pin, server, screens, name, email, password):
            self.assertEqual(pin, binary)
            endpoints[name] = server
            ui = Mock()
            ui.name = name
            yield ui
            exited.append(name)

        def disk(ui, server, user, page_id, phase):
            self.assertCountEqual(exited, ["owner", "peer"])
            self.assertEqual((server, user, page_id, phase),
                             (endpoints[ui.name], {"owner": "a", "peer": "b"}[ui.name], "page", "after-ack"))
            return {}

        with patch.dict(os.environ, {"TEST_DATABASE_URL": "postgres://localhost/run_test"}, clear=True), \
             patch.object(move.duo, "pinned_client", return_value=nullcontext(binary)), \
             patch.object(smoke, "isolated_server", return_value=nullcontext(("server", changes))), \
             patch.object(smoke, "seed_page", return_value=(api, {}, page)), \
             patch.object(move.recovery, "invite_peer", return_value=(dict(id="b"), "email", "password")), \
             patch.object(move.recovery.proxy, "dropping_proxy", return_value=nullcontext(("proxy", []))) as proxy, \
             patch.object(move.duo, "window", window), patch.object(move.kinds, "closed_disk", disk), \
             patch.object(move, "exercise", return_value=dict(journal=self.journal)) as exercise, \
             patch.object(Path, "write_text") as save, patch("builtins.print"):
            move.main()
        self.assertEqual(endpoints, dict(owner="proxy", peer="server"))
        proxy.assert_called_once_with("server", exercise.call_args.args[2])
        self.assertEqual(set(json.loads(save.call_args.args[0])["disk"]), {"owner", "peer"})


if __name__ == "__main__":
    unittest.main()
