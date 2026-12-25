"""B7.2f observations and synthetic driver transcripts. No native processes or database."""
import copy
import json
import os
import sys
import unittest
from importlib import import_module
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_core_scripts import observation
from test_native_block_kinds import TASK, ui_with

bold = import_module("native-bold")
smoke, kinds = bold.smoke, bold.kinds


def span(start, end):
    return dict(start=start, end=end)


class BoldObservationTests(unittest.TestCase):
    def test_block_local_utf16_ranges_and_task_must_survive_both_readers(self):
        state = observation("🙂\nа\ufffc")
        state["blocks"][0].update(tasks=[[4, TASK]], bold=[span(0, 2), span(3, 5)])
        state["blocks"].append(dict(smoke.paragraph("🙂"), id="other", bold=[span(0, 2)]))
        self.assertEqual(kinds.recovery.read_observation(ui_with(state)), state)
        self.assertEqual(kinds.observe(ui_with(state), state["blocks"]), state)
        for spans in (None, {}, "missing", [None], [[0, 2]], [dict(start=0)], [span(False, 2)],
                      [span(0, 2.0)], [span(-1, 2)], [span(1, 2)], [span(0, 1)], [span(2, 2)],
                      [span(4, 2)], [span(2, 6)], [span(0, 2), span(2, 3)], [span(0, 3), span(2, 5)],
                      [span(3, 4), span(0, 2)]):
            broken = copy.deepcopy(state)
            if spans == "missing":
                del broken["blocks"][0]["bold"]
            else:
                broken["blocks"][0]["bold"] = spans
            with self.subTest(spans=spans), self.assertRaises(RuntimeError):
                smoke.read_note_state({"label": json.dumps(broken)})

    def test_matching_text_does_not_hide_stale_formatting_or_pending_edits(self):
        plain = observation("План🙂")
        marked = copy.deepcopy(plain)
        marked["blocks"][0]["bold"] = [span(4, 6)]
        ui = ui_with(plain, marked | dict(pending=1), marked)
        self.assertEqual(kinds.observe(ui, marked["blocks"]), marked)
        self.assertEqual(ui.command.call_args_list, [call("wait 100"), call("wait 100")])
        with patch("time.monotonic", side_effect=[0, 0, 9]), self.assertRaises(RuntimeError):
            kinds.observe(ui_with(marked), plain["blocks"])

    def test_button_requires_focus_direction_and_exact_checked_state(self):
        selection = dict(start=5, end=22, reversed=True)
        for focused, checked, reverse in ((False, True, True), (True, None, True), (True, 1, True),
                                          (True, False, True), (True, True, False)):
            ui = Mock()
            ui.element.side_effect = [dict(focused=focused), dict(checked=checked)]
            state = dict(selection=dict(selection, reversed=reverse))
            with self.subTest(focused=focused, checked=checked, reverse=reverse), self.assertRaises(RuntimeError):
                bold.check_selection(ui, state, selection, True)

    def test_journal_requires_contiguous_revisions_author_and_unique_nonempty_changes(self):
        log = [["page", "owner", 1, TASK, "01"], ["page", "peer", 2, TASK[:-1] + "c", "02"]]
        authors = ["owner", "peer"]
        bold.check_journal(log, "page", authors)
        for index, value in ((0, "other"), (1, "owner"), (2, 3), (2, 2.0), (3, TASK), (3, "bad"), (4, "")):
            broken = copy.deepcopy(log)
            broken[1][index] = value
            with self.subTest(index=index, value=value), self.assertRaises(RuntimeError):
                bold.check_journal(broken, "page", authors)
        for wrong in (log[:1], log + log[:1]):
            with self.assertRaises(RuntimeError):
                bold.check_journal(wrong, "page", authors)

    def test_no_implicit_database_or_launch(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(bold.duo, "pinned_client") as pin:
            with self.assertRaisesRegex(RuntimeError, "TEST_DATABASE_URL"):
                bold.main()
            pin.assert_not_called()

    def test_two_clients_follow_the_expected_history_and_single_revision_steps(self):
        owner, peer = Mock(), Mock()
        owner.note_blocks.side_effect = [dict(blocks=[dict(id="middle")]), dict(blocks=[dict(id="last")])]
        page = dict(id="page", revision=0)
        revisions = [13, 14, 15, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29]
        api = Mock(side_effect=[dict(page=dict(page, revision=r), update=[r]) for r in revisions])
        proof = dict(steps=[])
        forward = dict(start=5, end=12, reversed=False)
        backward = dict(start=5, end=22, reversed=True)
        shifted = dict(start=6, end=23, reversed=True)

        def caret(offset):
            return dict(start=offset, end=offset, reversed=False)

        def observe(ui, rows, *, empty_history=False):
            state = observation()
            state["blocks"] = copy.deepcopy(rows)
            if empty_history:
                return state
            step = len(proof["steps"])
            if ui is peer:
                # The peer moves to offset four, then inserts one character.
                offset = [0, 4, 5][peer.command.call_count]
                return state | dict(selection=caret(offset), can_undo=offset == 5)
            if step < 6:
                selection = caret([14, 15, 16, 21, 22, 23][step])
            elif step == 6:
                selection = forward
            elif step == 7:
                selection = backward
            else:
                selection = shifted
            return state | dict(selection=selection, can_undo=True, can_redo=step == 9)

        checked = iter([False, True, False, True, True, False, True, False, True])
        owner.element.side_effect = lambda selector: (dict(checked=next(checked))
                                                     if selector == bold.BUTTON else dict(focused=True))
        with patch.object(kinds, "observe", side_effect=observe):
            rows, saved, authors = bold.exercise(owner, peer, api, page, TASK, dict(owner="a", peer="b"), proof)
        self.assertEqual(authors, ["a"] * 24 + ["b"] + ["a"] * 4)
        self.assertEqual([saved[u]["update"] for u in ("owner", "peer")], [[29], [25]])
        self.assertEqual([step["revision"] for step in proof["steps"]], revisions)
        self.assertEqual([row["text"] for row in rows], ["Итоги встречи🙂", "", "План \ufffc."])
        self.assertEqual([row["bold"] for row in rows], [[span(6, 15)], [], [span(0, 6)]])
        self.assertEqual(rows[-1]["tasks"], [[5, TASK]])
        undo = proof["steps"][9]["owner"]["blocks"]
        self.assertEqual([row["bold"] for row in undo], [[span(6, 13)], [], []])
        self.assertEqual(owner.click_selector.call_args_list, [call(bold.BUTTON)] * 2)
        self.assertEqual(owner.command.call_args_list.count(call("key cmd-b")), 2)
