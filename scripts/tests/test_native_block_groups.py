"""B7.3f synthetic observations and Kit transcripts. No windows, clipboard or database."""
import copy
import os
import sys
import unittest
from importlib import import_module
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_block_kinds import TASK
from test_native_core_scripts import observation

groups = import_module("native-block-groups")
smoke, kinds = groups.smoke, groups.kinds


class BlockGroupTests(unittest.TestCase):
    def test_no_implicit_database_or_client_launch(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(groups.duo, "pinned_client") as pin:
            with self.assertRaisesRegex(RuntimeError, "TEST_DATABASE_URL"):
                groups.main()
            pin.assert_not_called()

    def test_observation_requires_exact_ids_in_document_order_and_focus(self):
        rows = [smoke.paragraph(""), dict(smoke.paragraph(""), id="b")]
        ui = Mock()
        for selected, focused in (([], True), (["p"], True), (["b", "p"], True), (["p", "b"], False)):
            ui.element.return_value = dict(focused=focused)
            with self.subTest(selected=selected, focused=focused), \
                    patch.object(kinds, "observe", return_value=dict(group=selected)), \
                    self.assertRaises(RuntimeError):
                groups.observe(ui, rows, rows)

    def test_drop_uses_target_handle_quarter_not_source_height_or_center(self):
        ui = Mock()
        ui.element.side_effect = [dict(bounds=dict(x=30, y=90, width=26, height=26)),
                                  dict(bounds=dict(x=70, y=30, width=28, height=22))]
        groups.drag_before(ui, 2, 0)
        self.assertEqual(ui.element.call_args_list, [call("id:block-handle-2"), call("id:block-handle-0")])
        ui.command.assert_called_once_with("drag id:block-handle-2 to 84.0 35.5 steps=8")
        ui.element.side_effect = [{}, dict(bounds=dict(width=26, height=0))]
        with self.assertRaises(RuntimeError):
            groups.drag_before(ui, 2, 0)

    def test_distinct_local_snapshots_must_each_survive_restart(self):
        disks = dict(owner=dict(snapshot=[1]), peer=dict(snapshot=[2]))
        proof = dict(snapshot=dict(update=[3]), journal=[["change"]], issues=[dict(id=TASK)])
        proof["after-ack-disk"] = disks
        expected = [proof["snapshot"], proof["journal"], proof["issues"], disks]
        groups.verify_persistence(proof, "reopened", *copy.deepcopy(expected))
        for index in range(5):
            broken = copy.deepcopy(expected)
            if index < 3:
                broken[index] = None
            else:
                broken[3][("owner", "peer")[index - 3]]["snapshot"] = [3]
            with self.subTest(index=index), self.assertRaises(RuntimeError):
                groups.verify_persistence(proof, "reopened", *broken)

    def test_driver_transcript_follows_copies_through_peer_edit_and_both_undos(self):
        owner, peer = Mock(), Mock()
        owner.note_blocks.side_effect = [dict(blocks=[dict(id=i) for i in ids])
                                         for ids in ("pq", "pqrs")]
        owner.element.return_value = dict(focused=True, bounds=dict(x=5, y=32, width=26, height=26))
        page = dict(id="page", revision=0)
        revisions = [1, 6, 7, 11, 12, 13, 13, 13, 14, 14, 15, 16, 17, 18, 19, 20, 21]
        api = Mock(side_effect=[dict(page=dict(page, revision=r), update=[r]) for r in revisions])
        proof = dict(steps=[])

        def observe(ui, rows, *, empty_history=False):
            state = observation() | dict(group=[], blocks=copy.deepcopy(rows))
            if empty_history:
                return state
            step = len(proof["steps"])
            if ui is owner:
                offset = [0, 6, 7, 11, 12, 0, 0, 7, 25, 13, 7, 0, 0, 7, 13, 7, 0][step]
                group = {6: "p", 7: "pq", 9: "rs", 10: "rs", 11: "rs", 12: "rs"}
                state.update(group=list(group.get(step, "")), can_undo=True, can_redo=13 <= step <= 15)
            elif not peer.command.called:
                self.assertEqual(peer.at_start.called, step >= 9)
                offset = 13 if step == 11 else 0
            elif peer.command.call_count == 1:
                offset = 12
            else:
                offset = [13, 20, 26, 20, 13][step - 12]
                state["can_undo"] = True
            state["selection"].update(start=offset, end=offset)
            return state

        with patch.object(kinds, "observe", side_effect=observe):
            rows, saved, authors = groups.exercise(owner, peer, api, page, TASK, dict(owner="a", peer="b"), proof)
        self.assertEqual(authors, ["a"] * 16 + ["b"] + ["a"] * 4)
        self.assertEqual(saved["page"]["revision"], 21)
        self.assertEqual([s["revision"] for s in proof["steps"]], revisions)
        self.assertEqual(["".join(r["id"] for r in step["owner"]["blocks"]) for step in proof["steps"][9:]],
                         ["pqrs", "prsq", "rspq", "rspq", "prsq", "pqrs", "prsq", "rspq"])
        self.assertEqual([row["text"] for row in rows], ["План🙂", "Шаг \ufffc!", "План🙂", "Шаг \ufffc"])
        self.assertEqual([r["tasks"] for r in rows], [[], [[4, TASK]], [], [[4, TASK]]])
        for index in (0, 2):
            self.assertEqual(rows[index]["kind"], "heading")
            self.assertEqual(rows[index]["bold"], [dict(start=0, end=6)])
        self.assertEqual([c.args[0] for c in owner.command.call_args_list][-9:], [
            "key shift-down", "key cmd-d", "key cmd-shift-l shift-up", "key alt-up",
            "drag id:block-handle-2 to 18.0 38.5 steps=8", "key cmd-z", "key cmd-z",
            "key cmd-shift-z", "key cmd-shift-z",
        ])
        peer.at_start.assert_called_once_with()
        self.assertEqual(peer.command.call_args_list, [call("key left"), call('type "!"')])
