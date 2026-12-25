"""B6.5d: refusal-choice evidence and relay gates, without GUI/PG/SQLite."""
import importlib
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

resolution = importlib.import_module("native-recovery-resolution")

IDS = [
    "00000000-0000-0000-0000-000000000101",
    "00000000-0000-0000-0000-000000000102",
    "00000000-0000-0000-0000-000000000103",
]
PAGE = "00000000-0000-0000-0000-000000000201"
USER = "00000000-0000-0000-0000-000000000202"
CHANGES = [
    dict(seq=1, id=IDS[0], update=[1, 2], rejected=False),
    dict(seq=2, id=IDS[1], update=[3, 4, 5], rejected=False),
    dict(seq=3, id=IDS[2], update=[6], rejected=False),
]
REJECTED = [dict(CHANGES[0], rejected=True), *CHANGES[1:]]
QUEUED = dict(snapshot=[9, 10], version=USER, changes=CHANGES,
              recorded_held=[], draft=None)
HELD = dict(server="http://127.0.0.1:49230", user=USER, page=PAGE, snapshot=[9, 10],
            version=USER, changes=REJECTED, recorded_held=REJECTED, draft="Да!")
EMPTY = dict(server="http://127.0.0.1:49230", user=USER, page=PAGE, snapshot=[11, 12],
             version=USER, changes=[], recorded_held=[], draft="Да!")
FRESH = dict(server="http://127.0.0.1:49230", user=USER, page=PAGE, snapshot=[13, 14],
             version=USER, changes=[], recorded_held=[], draft=None)


class ResolutionEvidenceTests(unittest.TestCase):
    def test_review_requires_exact_buttons_status_draft_and_fifo(self):
        elements = dict(status=resolution.STATUS_LABEL, retry=resolution.RETRY_LABEL,
                        discard=resolution.DISCARD_LABEL, draft="Да!", changes=[
                            "1. отклонена · 2 Б · " + IDS[0],
                            "2. зависимая · 3 Б · " + IDS[1],
                            "3. зависимая · 1 Б · " + IDS[2],
                        ])
        resolution.assert_review_controls(elements, REJECTED)
        for key, value in (("status", "forbidden: stale"), ("retry", "Повторить всё"),
                           ("discard", "Удалить всю очередь"), ("draft", "Да")):
            with self.subTest(key=key):
                changed = dict(elements, **{key: value})
                with self.assertRaises(RuntimeError):
                    resolution.assert_review_controls(changed, REJECTED)

    def test_review_rejects_reordered_or_mutated_packet_metadata(self):
        elements = dict(status=resolution.STATUS_LABEL, retry=resolution.RETRY_LABEL,
                        discard=resolution.DISCARD_LABEL, draft="Да!", changes=[
                            "1. отклонена · 2 Б · " + IDS[0],
                            "2. зависимая · 3 Б · " + IDS[1],
                            "3. зависимая · 1 Б · " + IDS[2],
                        ])
        for changes in (CHANGES[::-1], [dict(CHANGES[0], id=IDS[2]), *CHANGES[1:]],
                        [dict(CHANGES[0], update=[99]), *CHANGES[1:]],
                        [*CHANGES[:2], dict(CHANGES[2], rejected=True)]):
            with self.subTest(changes=changes):
                with self.assertRaises(RuntimeError):
                    resolution.assert_review_controls(elements, changes)

    def test_retry_requires_three_original_rows_and_empty_fifo(self):
        rows = [[PAGE, USER, i + 1, change["id"], bytes(change["update"]).hex()]
                for i, change in enumerate(CHANGES)]
        resolution.assert_replay_evidence(QUEUED, EMPTY, rows, PAGE, USER, EMPTY["snapshot"])
        variants = [
            rows[:2],
            [rows[1], rows[0], rows[2]],
            [rows[0][:4] + ["ff"], *rows[1:]],
            rows + [[PAGE, USER, 4, IDS[0], "0102"]],
        ]
        for changed_rows in variants:
            with self.subTest(rows=changed_rows), self.assertRaises(RuntimeError):
                resolution.assert_replay_evidence(HELD, EMPTY, changed_rows, PAGE, USER,
                                                  EMPTY["snapshot"])

    def test_retry_cannot_hide_dropped_draft_or_pending_change(self):
        rows = [[PAGE, USER, i + 1, change["id"], bytes(change["update"]).hex()]
                for i, change in enumerate(CHANGES)]
        for disk in (dict(EMPTY, draft=None), dict(EMPTY, changes=CHANGES[:1]),
                     dict(EMPTY, snapshot=[0])):
            with self.subTest(disk=disk), self.assertRaises(RuntimeError):
                resolution.assert_replay_evidence(QUEUED, disk, rows, PAGE, USER,
                                                  EMPTY["snapshot"])

    def test_discard_has_no_server_rows_and_fresh_edit_replaces_export(self):
        discarded = dict(EMPTY, snapshot=HELD["snapshot"], version=IDS[0])
        resolution.assert_discard_evidence(HELD, discarded, [], PAGE, USER)
        fresh_row = [[PAGE, USER, 1, "00000000-0000-0000-0000-000000000301", "aabb"]]
        resolution.assert_fresh_evidence(FRESH, fresh_row, PAGE, USER, set(IDS))
        with self.assertRaises(RuntimeError):
            resolution.assert_discard_evidence(HELD, discarded, fresh_row, PAGE, USER)
        for disk in (EMPTY, dict(discarded, version=HELD["version"])):
            with self.subTest(disk=disk), self.assertRaises(RuntimeError):
                resolution.assert_discard_evidence(HELD, disk, [], PAGE, USER)
        with self.assertRaises(RuntimeError):
            resolution.assert_fresh_evidence(dict(FRESH, draft="Да!"), fresh_row, PAGE, USER, set(IDS))
        with self.assertRaises(RuntimeError):
            resolution.assert_fresh_evidence(FRESH, [[PAGE, USER, 1, IDS[0], "aabb"]], PAGE, USER, set(IDS))

    def test_no_push_gate_is_strict_and_does_not_treat_review_as_ack(self):
        resolution.assert_no_push([])
        for events in (["push"], [("ack", {})], ["subscription-after-cancel"]):
            with self.subTest(events=events), self.assertRaises(RuntimeError):
                resolution.assert_no_push(events)

    def test_refusal_replay_uses_saved_fifo_head_not_phase_name(self):
        relay = resolution.ResolutionRelay()
        relay.originals = [{"id": IDS[0], "update": [1, 2]},
                           {"id": IDS[1], "update": [3]},
                           {"id": IDS[2], "update": [4]}]
        self.assertEqual(relay.refusal_head(), {"type": "push", "change_id": IDS[0], "update": [1, 2]})
        relay.originals = relay.originals[:2]
        with self.assertRaises(RuntimeError):
            relay.refusal_head()

    def test_review_view_uses_readonly_driver_selectors(self):
        ui = Mock()
        resolution.review_view(ui, REJECTED)
        ui.ready.assert_any_call('id:rejection-draft label:"Да!"')
        ui.ready.assert_any_call(f'id:rejection-change-2 label:"3. зависимая · 1 Б · {IDS[2]}"')
