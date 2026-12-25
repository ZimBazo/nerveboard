"""Synthetic Kit observations and exited-writer evidence. Never start clients or a server."""
import copy
import json
import sys
import unittest
from importlib import import_module
from pathlib import Path
from unittest.mock import Mock, call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from test_native_core_scripts import observation

kinds = import_module("native-block-kinds")
ack = import_module("native-recovery-before-ack")
smoke, recovery = kinds.smoke, kinds.recovery
TASK = "019b2be7-1234-7000-8000-0123456789ab"


def ui_with(*states):
    ui = Mock()
    labels = iter(json.dumps(state) for state in states)
    ui.element.side_effect = lambda selector: {"label": next(labels)} if selector == smoke.NOTE_STATE else {}
    return ui


def numbered():
    state = observation()
    state["blocks"] = [dict(smoke.paragraph(""), id=str(i), kind="numbered", number=i) for i in range(1, 11)]
    return state


class BlockKindObservationTests(unittest.TestCase):
    def test_both_readers_require_v1_tags_and_exact_visible_runs_including_empty_items(self):
        state = numbered()
        state["blocks"].extend([dict(smoke.paragraph(""), id=tag, kind=tag) for tag in
                                ("heading", "heading2", "bulleted", "unchecked", "checked", "paragraph")])
        state["blocks"].append(dict(state["blocks"][0], id="restart"))
        self.assertEqual(recovery.read_observation(ui_with(state)), state)
        self.assertEqual(smoke.read_note_state({"label": json.dumps(state)}), state)
        for index, field, value in ((0, "number", True), (0, "number", 1.0), (1, "number", None),
                                    (9, "number", 9), (-1, "number", 11), (-2, "number", 0),
                                    (-2, "kind", "h1"), (0, "kind", None), (-2, "number", "omit"),
                                    (-2, "kind", "omit"), (1, "tasks", None)):
            broken = copy.deepcopy(state)
            block = broken["blocks"][index]
            if value == "omit":
                del block[field]
            else:
                block[field] = value
            with self.subTest(index=index, field=field, value=value):
                with self.assertRaises(RuntimeError):
                    recovery.read_observation(ui_with(broken))
                with self.assertRaises(RuntimeError):
                    smoke.read_note_state({"label": json.dumps(broken)})

    def test_exact_single_paragraph_comparisons_before_ack_and_offline(self):
        pending = observation("Ж") | dict(pending=1, can_undo=True)
        offline = pending | dict(connected=False, error="offline")
        self.assertEqual(ack.pending_view(ui_with(pending), restarted=False, text="Ж"), pending)
        self.assertEqual(recovery.offline_view(ui_with(offline), "Ж", pending=1), offline)
        pending["blocks"][0].update(kind="heading")
        with patch("time.monotonic", side_effect=[0, 0, 9]), self.assertRaises(RuntimeError):
            ack.pending_view(ui_with(pending), restarted=False, text="Ж")
        with patch("time.monotonic", side_effect=[0, 0, 9]), self.assertRaises(RuntimeError):
            recovery.offline_view(ui_with(offline), "Ж", pending=1)

    def test_waits_for_ack_and_type_only_change_and_checks_peer_text_order_and_uuid(self):
        state = observation("П!лан🙂")
        state["blocks"][0].update(kind="heading")
        state["blocks"].append(dict(smoke.paragraph("\ufffc"), id="link", kind="checked", tasks=[[0, TASK]]))
        old = copy.deepcopy(state)
        old["blocks"][-1].update(kind="unchecked")
        ui = ui_with(old, state | dict(pending=1), state)
        self.assertEqual(kinds.observe(ui, state["blocks"]), state)
        self.assertEqual(ui.command.call_args_list, [call("wait 100"), call("wait 100")])
        for mutate in (lambda b: b[0].update(text="План🙂"), lambda b: b.reverse(),
                       lambda b: b[1].update(id="different"), lambda b: b[1].update(tasks=[[0, TASK[:-1] + "c"]])):
            changed = copy.deepcopy(state)
            mutate(changed["blocks"])
            with patch("time.monotonic", side_effect=[0, 0, 9]), self.assertRaises(RuntimeError):
                kinds.observe(ui_with(changed), state["blocks"])
        with self.assertRaises(RuntimeError):
            kinds.observe(ui_with(state | dict(can_redo=True)), state["blocks"], empty_history=True)

    def test_home_must_land_inside_tenth_item_not_on_logical_line_or_literal_newline(self):
        state = numbered()
        state["blocks"][-1].update(text="🙂abc")  # starts at 9 and ends at 14

        def at(offset):
            return state | dict(selection=dict(start=offset, end=offset, reversed=False))

        self.assertEqual(kinds.check_wrap(ui_with(at(14), at(12), at(14)), state["blocks"]), 12)
        for position in (8, 9, 10, 14):  # previous item, start, half a surrogate, end
            with self.assertRaises(RuntimeError):
                kinds.check_wrap(ui_with(at(14), at(position)), state["blocks"])
        state["blocks"][-1].update(text="🙂\nbc")
        with self.assertRaises(RuntimeError):
            kinds.check_wrap(ui_with(at(14), at(12)), state["blocks"])

    def test_adjacent_targets_use_document_utf16_and_inline_uuid_not_toolbar_button(self):
        ui = Mock()
        rows = [dict(text="🙂!"), dict(text="\ufffc", kind="checked")]
        box = dict(bounds=dict(x=10, y=50, width=26))
        ui.element.side_effect = [box, dict(bounds=dict(x=44, y=50))]
        self.assertEqual(kinds.markers(ui, rows, TASK), ('id:block-checkbox-4 label:"Выполнено"',
                         f'role:button id:inline-task-4 label:"Открыть задачу {TASK}"'))
        for x, y in ((35, 50), (44, 51)):
            ui.element.side_effect = [box, dict(bounds=dict(x=x, y=y))]
            with self.assertRaises(RuntimeError):
                kinds.markers(ui, rows, TASK)

    def test_card_save_must_change_only_the_expected_uuid_among_decoys(self):
        target = dict(id=TASK, version=1, title="Макет")
        issues = [dict(target, id="other"), target, dict(target, id="third")]
        saved = [issues[0], dict(target, title="Согласовано", version=2), issues[2]]
        ui = Mock()
        kinds.follow_inline(ui, "inline", Mock(return_value=saved), "issues", issues)
        ui.click_selector.assert_called_once_with("inline")
        for wrong in (issues, [saved[0], saved[1], dict(saved[2], version=2)],
                      [dict(saved[1], id="other"), target, saved[2]]):
            with self.assertRaises(RuntimeError):
                kinds.follow_inline(ui, "inline", Mock(return_value=wrong), "issues", issues)

    def test_disk_checks_require_exit_and_distinct_wal_destinations_for_reused_profile(self):
        ui = Mock(profile=Path("run/client-peer"))
        clean = dict(changes=[], recorded_held=[], draft=None)
        with patch.object(recovery, "disk_evidence", return_value=clean) as read:
            for code in (None, 1):
                ui.proc.poll.return_value = code
                with self.assertRaises(RuntimeError):
                    kinds.closed_disk(ui, "address", "user", "page", "after-ack")
            read.assert_not_called()
            ui.proc.poll.return_value = 0
            for phase in ("after-ack", "reopened"):
                self.assertEqual(kinds.closed_disk(ui, "address", "user", "page", phase), clean)
                read.assert_called_with(ui.profile, "address", "user", "page", writer_closed=True,
                                        wal_copy=Path(f"run/disk-evidence-client-peer-{phase}"))
            for residue in (dict(changes=[1]), dict(recorded_held=[1]), dict(draft="")):
                read.return_value = clean | residue
                with self.assertRaises(RuntimeError):
                    kinds.closed_disk(ui, "address", "user", "page", "reopened")
