"""B6.3b3 pure/mock witnesses. No GUI, PostgreSQL, HTTP or production model writes.

SQLite fixtures are synthetic opaque storage bytes, not a Python v1 codec. Undo
witnesses test the harness assertions, not execution of the Rust history engine.
"""
import ast
import base64
import copy
import hashlib
import io
import json
import lzma
import os
import sqlite3
import sys
import tempfile
import unittest
import uuid
from contextlib import ExitStack, contextmanager, nullcontext
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import native_identity as identity
import native_task_observation as task
from test_native_core_scripts import observation

archive = import_module("native-archive")
cycle = import_module("native-task-cycle")
recovery = import_module("native-recovery")
links = archive.links
duo, smoke = archive.duo, archive.smoke
TASK, USER, PAGE, DEPENDENT, INDEPENDENT = [str(uuid.UUID(int=i)) for i in (91, 92, 93, 95, 94)]
ADDRESS = "127.0.0.1:49152"
SPACE = dict(id="space", workspace_id="workspace")
ISSUE = dict(id=TASK, key="DEV-1", title="Проверить архив", status="todo", archived=False,
             version=1, start_date="2026-12-16", due_date="2026-12-18", assignee=None)
SAVED = dict(page=dict(id=PAGE, title="План", revision=1, archived=False), update=[1, 2, 3])


def ui_state(state):
    ui = Mock(name="readonly-ui")
    ui.element.side_effect = lambda selector: {"label": json.dumps(state)} if selector == smoke.NOTE_STATE else {}
    return ui


class RecoveryObservationTests(unittest.TestCase):
    def held(self):
        state = observation("prefix \ufffc")
        state["blocks"][0]["tasks"] = [[7, TASK]]
        state.update(ready=False, connected=False, writable=False, pending=3, held=3, error="recorded refusal")
        return state

    def test_separate_readonly_reader_accepts_held_without_weakening_core_error_gate(self):
        state = self.held()
        ui = ui_state(state)
        self.assertEqual(recovery.read_observation(ui), state)
        with self.assertRaises(RuntimeError):
            smoke.read_note_state({"label": json.dumps(state)})
        with self.assertRaises(RuntimeError):
            task.note(ui, ["prefix \ufffc"], ids=["p"], tasks=[("p", 7, TASK)], writable=False)
        ui.command.assert_not_called()
        ui.click.assert_not_called()
        ui.click_selector.assert_not_called()

    def test_held_view_requires_exact_uuid_tail_and_separate_durable_host_claim(self):
        state = self.held()
        ui = ui_state(state)
        details = "Не готов · Нет связи · очередь 3 · удержано 3 · draft: на диске"
        ui.element.side_effect = lambda selector: {"label": json.dumps(state) if selector == smoke.NOTE_STATE else details}
        args = dict(ids=["p"], tasks=[("p", 7, TASK)], pending=3, held=3, durable=True)
        self.assertEqual(recovery.held_observation(ui, ["prefix \ufffc"], **args), state)
        for changed in (dict(ids=["wrong"]), dict(tasks=[("p", 7, USER)]), dict(pending=4),
                        dict(held=2), dict(held=0), dict(durable=False)):
            with self.subTest(changed=changed), self.assertRaises(RuntimeError):
                recovery.held_observation(ui, ["prefix \ufffc"], **(args | changed))
        for change in (dict(unsubmitted=True), dict(ready=True), dict(connected=True), dict(writable=True), dict(error=None)):
            bad = state | change
            ui.element.side_effect = lambda selector: {"label": json.dumps(bad) if selector == smoke.NOTE_STATE else details}
            with self.subTest(change=change), self.assertRaises(RuntimeError):
                recovery.held_observation(ui, ["prefix \ufffc"], **args)
        ui.command.assert_not_called()

    def test_memory_draft_is_not_disk_or_ui_unsubmitted_draft(self):
        state = self.held()
        ui = ui_state(state)
        ui.element.side_effect = lambda selector: {"label": json.dumps(state) if selector == smoke.NOTE_STATE else
                                                  "Не готов · Нет связи · очередь 3 · удержано 3 · draft: в памяти"}
        recovery.held_observation(ui, ["prefix \ufffc"], ids=["p"], tasks=[("p", 7, TASK)],
                                  pending=3, held=3, durable=False)
        with self.assertRaises(RuntimeError):
            recovery.held_observation(ui, ["prefix \ufffc"], ids=["p"], tasks=[("p", 7, TASK)],
                                      pending=3, held=3, durable=True)

    def test_readonly_reader_rejects_malformed_projection_status_and_utf16_boundaries(self):
        base = observation("🙂\ufffc")
        base["blocks"][0]["tasks"] = [[2, TASK]]
        for mutate in (lambda s: s.update(protocol="old"), lambda s: s.update(pending=True),
                       lambda s: s.update(held=1), lambda s: s.update(error=42),
                       lambda s: s["selection"].update(start=1),
                       lambda s: s["blocks"].append(copy.deepcopy(s["blocks"][0])),
                       lambda s: s["blocks"][0].update(tasks=[[1, TASK]]),
                       lambda s: s["blocks"][0].update(tasks=[[2, TASK], [2, TASK]]),
                       lambda s: s["blocks"][0].update(tasks=[[2, TASK.upper() + "X"]])):
            state = copy.deepcopy(base)
            mutate(state)
            with self.assertRaises(RuntimeError):
                recovery.read_observation(ui_state(state))
        self.assertEqual(recovery.read_observation(ui_state(base)), base)

    def test_undo_refusal_witness_preserves_deleted_document_selection_and_both_stacks(self):
        before = observation("!")  # Remote input after the large local deletion.
        before.update(can_undo=True, can_redo=True)
        refused = before | dict(unsubmitted=True, writable=False, can_undo=False, can_redo=False)
        recovery.assert_undo_refusal(before, refused, before, SAVED, copy.deepcopy(SAVED))
        for change in (dict(blocks=[smoke.paragraph("x" * 262144 + "!")]),
                       dict(selection=dict(start=1, end=1, reversed=False)), dict(pending=1), dict(held=1),
                       dict(can_undo=True), dict(can_redo=True), dict(connected=False), dict(error="refused"),
                       dict(unsubmitted=False), dict(writable=True)):
            with self.subTest(change=list(change)), self.assertRaises(RuntimeError):
                recovery.assert_undo_refusal(before, refused | change, before, SAVED, SAVED)
        for change in (dict(can_undo=False), dict(can_redo=False), dict(blocks=[]), dict(pending=1),
                       dict(selection=dict(start=1, end=1, reversed=False))):
            with self.assertRaises(RuntimeError):
                recovery.assert_undo_refusal(before, refused, before | change, SAVED, SAVED)
        with self.assertRaises(RuntimeError):
            recovery.assert_undo_refusal(before, refused, before, SAVED, SAVED | dict(update=[4]))

    def test_offline_reader_accepts_only_exact_offline_pending_without_input_or_retry(self):
        state = observation(recovery.BASE + "Б") | dict(connected=False, pending=1)
        ui = ui_state(state)
        self.assertEqual(recovery.offline_view(ui, recovery.BASE + "Б", pending=1), state)
        ui.command.assert_not_called()
        state["error"] = "connection reset by peer"
        self.assertEqual(recovery.offline_view(ui_state(state), recovery.BASE + "Б", pending=1), state)
        for change in (dict(held=1), dict(error="denied", ready=False), dict(unsubmitted=True),
                       dict(error="denied", connected=True)):
            ui = ui_state(state | change)
            with self.assertRaises(RuntimeError):
                recovery.offline_view(ui, recovery.BASE + "Б", pending=1)
            ui.command.assert_not_called()
        for change in (dict(connected=True, error=None), dict(pending=2), dict(blocks=[])):
            ui = ui_state(state | change)
            with patch.object(recovery.time, "monotonic", side_effect=[0, 0, 9]), self.assertRaises(RuntimeError):
                recovery.offline_view(ui, recovery.BASE + "Б", pending=1)
            ui.command.assert_called_once_with("wait 100")
        healthy = observation(recovery.FINAL)
        ui = ui_state(healthy)
        self.assertEqual(recovery.wait_reconnected(ui), healthy)
        ui.command.assert_not_called()
        ui = Mock()
        ui.element.side_effect = [{"label": json.dumps(state)}, {"label": json.dumps(healthy)}]
        self.assertEqual(recovery.wait_reconnected(ui), healthy)
        ui.command.assert_called_once_with("wait 100")
        for change in (dict(held=1, pending=1), dict(unsubmitted=True), dict(ready=False), dict(error="denied")):
            ui = ui_state(healthy | change)
            with self.assertRaises(RuntimeError):
                recovery.wait_reconnected(ui)
            ui.command.assert_not_called()


class RecoveryDiskTests(unittest.TestCase):
    def setUp(self):
        root = identity.TARGET / "native-runs"
        root.mkdir(parents=True, exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix="unit-b63b3-disk-", dir=root)
        self.addCleanup(self.tmp.cleanup)
        self.profile = Path(self.tmp.name) / "client-peer"
        scope = hashlib.sha256(("http://" + ADDRESS + "\n" + USER).encode()).hexdigest()
        self.path = self.profile / "notes-v1" / scope / "outbox.sqlite3"
        self.path.parent.mkdir(parents=True)
        self.draft = "local \n[task:" + TASK + "] dependent independent"
        db = sqlite3.connect(self.path)
        try:
            db.executescript("""
                PRAGMA journal_mode=WAL;
                CREATE TABLE outbox (seq INTEGER PRIMARY KEY,server TEXT,user_id BLOB,page_id BLOB,change_id BLOB,update_data BLOB);
                CREATE TABLE outbox_recovery (seq INTEGER PRIMARY KEY);
                CREATE TABLE outbox_local (server TEXT,user_id BLOB,page_id BLOB,version BLOB,snapshot BLOB,draft TEXT);
            """)
            scope_values = ("http://" + ADDRESS, uuid.UUID(USER).bytes, uuid.UUID(PAGE).bytes)
            db.execute("INSERT INTO outbox_local VALUES (?,?,?,?,?,?)",
                       (*scope_values, uuid.UUID(TASK).bytes, b"opaque full v1 snapshot", self.draft))
            # Non-monotonic UUID order, deliberately gapped FIFO seq. Outbox is
            # opaque: Python must retain even undecodable/dependent bytes.
            for seq, change, data in ((4, TASK, b"rejected"), (8, DEPENDENT, b"dependent"),
                                      (19, INDEPENDENT, b"independent")):
                db.execute("INSERT INTO outbox VALUES (?,?,?,?,?,?)", (seq, *scope_values, uuid.UUID(change).bytes, data))
            db.execute("INSERT INTO outbox_recovery VALUES (4)")
            db.commit()
            self.assertEqual(db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0], 0)
        finally:
            db.close()

    def evidence(self, **kwargs):
        return recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=kwargs.get("writer_closed", True))

    def mutate(self, statement):
        db = sqlite3.connect(self.path)
        try:
            db.execute(statement)
            db.commit()
        finally:
            db.close()

    def test_closed_checkpointed_wal_blob_uuid_fifo_snapshot_and_draft_are_readonly(self):
        files = {p.name: p.read_bytes() for p in self.path.parent.iterdir()}
        first = self.evidence()
        self.assertEqual(first["draft"], self.draft)
        self.assertEqual(first["snapshot"], list(b"opaque full v1 snapshot"))
        self.assertEqual([c["seq"] for c in first["changes"]], [4, 8, 19])
        self.assertEqual([c["id"] for c in first["recorded_held"]], [TASK, DEPENDENT, INDEPENDENT])
        self.assertEqual([c["rejected"] for c in first["recorded_held"]], [True, False, False])
        recovery.assert_retained(first, self.evidence())
        self.assertEqual(files, {p.name: p.read_bytes() for p in self.path.parent.iterdir()})

    def test_no_immutable_read_with_open_writer_or_uncheckpointed_wal(self):
        with patch.object(recovery.sqlite3, "connect") as connect, self.assertRaises(RuntimeError):
            self.evidence(writer_closed=False)
        connect.assert_not_called()
        wal = self.path.with_name(self.path.name + "-wal")
        wal.write_bytes(b"uncheckpointed writer frames")
        with patch.object(recovery.sqlite3, "connect") as connect, self.assertRaises(RuntimeError):
            self.evidence()
        connect.assert_not_called()
        self.assertEqual(wal.read_bytes(), b"uncheckpointed writer frames")

    def test_empty_checkpointed_wal_is_kept_and_opened_only_readonly_immutable(self):
        wal = self.path.with_name(self.path.name + "-wal")
        wal.touch()
        connect = recovery.sqlite3.connect
        with patch.object(recovery.sqlite3, "connect", wraps=connect) as opened:
            self.evidence()
        opened.assert_called_once_with(self.path.as_uri() + "?mode=ro&immutable=1", uri=True)
        self.assertTrue(wal.exists())
        self.assertEqual(wal.read_bytes(), b"")

    def test_retained_wal_copy_reads_latest_commits_without_touching_original_files(self):
        # Keep a real WAL after the last writer closes, as a native process may.
        db = sqlite3.connect(self.path)
        db.execute("UPDATE outbox_local SET draft='latest WAL draft'")
        db.commit()
        base, wal = self.path.read_bytes(), self.path.with_name(self.path.name + "-wal").read_bytes()
        db.close()
        self.path.write_bytes(base)
        self.path.with_name(self.path.name + "-wal").write_bytes(wal)
        files = {p.name: p.read_bytes() for p in self.path.parent.iterdir()}
        destination = self.profile.parent / "disk-evidence-client-peer"
        connect = recovery.sqlite3.connect
        with patch.object(recovery.sqlite3, "connect", wraps=connect) as opened:
            evidence = recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=True,
                                              wal_copy=destination)
        self.assertEqual(evidence["draft"], "latest WAL draft")
        self.assertEqual([c["id"] for c in evidence["recorded_held"]], [TASK, DEPENDENT, INDEPENDENT])
        opened.assert_called_once_with((destination / self.path.name).as_uri() + "?mode=ro", uri=True)
        self.assertEqual(files, {p.name: p.read_bytes() for p in self.path.parent.iterdir()})
        self.assertEqual((destination / self.path.name).read_bytes(), base)
        self.assertEqual((destination / (self.path.name + "-wal")).read_bytes(), wal)
        hashes = json.loads((destination / "source-hashes.json").read_text())
        self.assertEqual(hashes["before"], hashes["after"])
        self.assertTrue((destination / (self.path.name + "-shm")).exists())
        with self.assertRaises(FileExistsError):
            recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=True, wal_copy=destination)

    def test_nonempty_wal_never_opens_original_immutable_or_unsafe_copy_destination(self):
        self.path.with_name(self.path.name + "-wal").write_bytes(b"opaque nonempty WAL")
        for destination in (self.profile, self.profile.parent / "wrong", identity.TARGET / "elsewhere"):
            with patch.object(recovery.sqlite3, "connect") as connect, self.assertRaises(RuntimeError):
                recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=True,
                                       wal_copy=destination)
            connect.assert_not_called()

    def test_crash_and_ack_observe_separate_retained_wals_for_the_same_profile(self):
        # Only the WAL distinguishes pending from acknowledged in these two images.
        db = sqlite3.connect(self.path)
        try:
            db.executescript("""
                DELETE FROM outbox_recovery;
                DELETE FROM outbox WHERE seq != 4;
                UPDATE outbox_local SET draft=NULL;
            """)
            wal = self.path.with_name(self.path.name + "-wal")
            base, pending = self.path.read_bytes(), wal.read_bytes()
            db.execute("DELETE FROM outbox")
            db.commit()
            acknowledged = wal.read_bytes()
        finally:
            db.close()
        self.path.write_bytes(base)
        def observe(phase, image):
            wal.write_bytes(image)
            dest = self.profile.parent / f"disk-evidence-client-peer-{phase}-ack"
            result = recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=True, wal_copy=dest)
            self.assertEqual((self.path.read_bytes(), wal.read_bytes()), (base, image))
            return result
        before = observe("before", pending)
        self.assertEqual(before["changes"], [dict(seq=4, id=TASK, update=list(b"rejected"), rejected=False)])
        self.assertEqual(observe("after", acknowledged), dict(before, changes=[]))
        self.assertEqual((self.profile.parent / "disk-evidence-client-peer-before-ack" / wal.name).read_bytes(), pending)

    def test_refusal_phases_use_distinct_readonly_wal_copies(self):
        db = sqlite3.connect(self.path)
        try:
            db.execute("UPDATE outbox_local SET draft='Да!'")
            db.commit()
            wal = self.path.with_name(self.path.name + "-wal")
            base, image = self.path.read_bytes(), wal.read_bytes()
        finally:
            db.close()
        self.path.write_bytes(base)
        wal.write_bytes(image)
        for phase in ("queued", "refused", "reopened"):
            dest = self.profile.parent / f"disk-evidence-client-peer-{phase}"
            evidence = recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=True, wal_copy=dest)
            self.assertEqual(evidence["draft"], "Да!")
            self.assertEqual((dest / wal.name).read_bytes(), image)
            self.assertEqual((self.path.read_bytes(), wal.read_bytes()), (base, image))

    def test_second_scope_or_hardlinked_database_cannot_be_single_profile_evidence(self):
        with patch.object(recovery.sqlite3, "connect") as connect:
            (self.profile / "notes-v1/other").mkdir()
            with self.assertRaisesRegex(RuntimeError, "second scope"):
                self.evidence()
            os.link(self.path, self.profile.parent / "alias")
            with self.assertRaisesRegex(RuntimeError, "redirected"):
                self.evidence()
            connect.assert_not_called()

    def test_wal_evidence_rejects_redirected_copy_and_open_writer_before_reading(self):
        self.path.with_name(self.path.name + "-wal").write_bytes(b"opaque nonempty WAL")
        destination = self.profile.parent / "disk-evidence-client-peer"
        destination.symlink_to(self.profile, target_is_directory=True)
        with patch.object(recovery.sqlite3, "connect") as connect:
            with self.assertRaises(RuntimeError):
                recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=True, wal_copy=destination)
            with self.assertRaises(RuntimeError):
                recovery.disk_evidence(self.profile, ADDRESS, USER, PAGE, writer_closed=False, wal_copy=destination)
        connect.assert_not_called()

    def test_wal_reader_detects_any_original_profile_mutation(self):
        self.path.with_name(self.path.name + "-wal").write_bytes(b"opaque nonempty WAL")
        destination = self.profile.parent / "disk-evidence-client-peer"
        with patch.object(recovery.sqlite3, "connect", return_value=Mock()):
            with self.assertRaisesRegex(RuntimeError, "changed the application profile"):
                with recovery.disk_connection(self.path, self.profile, destination):
                    self.path.with_name(self.path.name + "-wal").write_bytes(b"changed")

    def test_disk_scope_and_blob_ids_do_not_accept_legacy_text_or_wrong_server_user_page(self):
        for statement in ("UPDATE outbox_local SET server='http://127.0.0.1:49153'",
                          "UPDATE outbox_local SET user_id=X'00000000000000000000000000000000'",
                          "UPDATE outbox_local SET page_id=X'00000000000000000000000000000000'",
                          "UPDATE outbox_local SET version='text-uuid'", "UPDATE outbox_local SET snapshot=X''",
                          "UPDATE outbox SET change_id='" + TASK + "' WHERE seq=8",
                          "UPDATE outbox SET page_id=X'00000000000000000000000000000000'",
                          "UPDATE outbox SET update_data=NULL", "INSERT INTO outbox_recovery VALUES (999)"):
            # Roll back each negative fixture; reader never mutates or repairs it.
            original = self.path.read_bytes()
            self.mutate(statement)
            with self.subTest(statement=statement), self.assertRaises(RuntimeError):
                self.evidence()
            self.path.write_bytes(original)

    def test_retention_rejects_tail_loss_independent_skip_reordering_reject_clear_or_draft_retire(self):
        first = self.evidence()
        for mutate in (lambda e: e["changes"].pop(), lambda e: e["changes"].reverse(),
                       lambda e: e["changes"][0].update(rejected=False),
                       lambda e: e["changes"][1].update(update=[99]),
                       lambda e: e.update(draft=None), lambda e: e.update(snapshot=[0]),
                       lambda e: e.update(version=USER)):
            after = copy.deepcopy(first)
            mutate(after)
            with self.assertRaises(RuntimeError):
                recovery.assert_retained(first, after)
        with self.assertRaises(RuntimeError):
            recovery.assert_retained(first | dict(recorded_held=[]), first)

    def test_explicit_disk_reader_rejects_product_paths_unsafe_server_and_symlinks(self):
        for profile in (identity.TARGET / "dev/nerveboard2-client-a", Path("relative/client"), self.profile.parent):
            with self.assertRaises(RuntimeError):
                recovery.disk_evidence(profile, ADDRESS, USER, PAGE, writer_closed=True)
        for server in ("", "external.test:49152", "127.0.0.1:8787", "127.0.0.1:8788"):
            with self.assertRaises(RuntimeError):
                recovery.disk_evidence(self.profile, server, USER, PAGE, writer_closed=True)
        alias = self.path.parent / "alias"
        self.path.rename(alias)
        self.path.symlink_to(alias)
        with self.assertRaises(RuntimeError):
            self.evidence()
        self.assertTrue(self.path.is_symlink())


class ArchiveCycleScenarioTests(unittest.TestCase):
    def archive(self, corruption=None):
        owner, reader = Mock(), Mock()
        for ui in (owner, reader):
            ui.command.return_value = {"count": 0}
            ui.element.return_value = {"bounds": {"x": 10, "y": 10}}
        current = copy.deepcopy(SAVED)
        issue, board = dict(ISSUE), []
        revoked = False
        def click(field):
            nonlocal issue
            if field == "create-submit":
                if current["page"]["title"] == "План":
                    current["page"]["title"] = archive.RENAMED
                else:
                    current["page"]["archived"] = True
                    if corruption == "archive-bytes":
                        current["update"] = [9]
            elif field == "task-archive":
                issue = dict(issue, archived=True, version=2)
                if corruption == "task-uuid":
                    issue["id"] = USER
        owner.click.side_effect = click
        def reader_command(command):
            if corruption == "reader-write" and command == 'type "!"':
                current["update"] = [99]
            if corruption == "denial-card" and command == "find id:task-editor":
                return {"count": 1}
            return {"count": 0}
        reader.command.side_effect = reader_command
        def api(path, **fields):
            nonlocal revoked
            if path == "spaces/space/issues":
                return copy.deepcopy(issue) if fields else ([] if issue["archived"] else [dict(issue)])
            if path == f"issues/{TASK}":
                return dict(issue)
            if path == "spaces/space/board":
                if fields:
                    card = copy.deepcopy(fields)
                    if corruption == "board-uuid":
                        card["kind"]["issue_id"] = USER
                    board.append(card)
                    return card
                return copy.deepcopy(board)
            if path == f"pages/{PAGE}":
                return copy.deepcopy(current)
            if path == "spaces/space/pages":
                return []
            if path == "spaces/space/members/" + USER:
                self.assertEqual(fields, {"method": "DELETE"})
                revoked = True
            return None
        with patch.object(archive, "note") as note, patch.object(links, "follow_link") as follow, \
             patch("sys.stdout", new_callable=io.StringIO):
            state = observation("\ufffc")
            state["blocks"][0]["tasks"] = [[0, TASK]]
            state["writable"] = False
            def observed(*args, **kwargs):
                if revoked:
                    raise AssertionError("Healthy task reader cannot assert expected denial after revocation")
                return state
            note.side_effect = observed
            result = archive.exercise(owner, reader, api, SPACE, SAVED["page"], USER)
        return result, note, follow, owner, reader

    def test_archive_keeps_note_task_board_uuid_exact_bytes_reader_no_write_and_denial(self):
        result, note, follow, owner, reader = self.archive()
        archived, saved, card = result
        self.assertEqual(archived, dict(ISSUE, archived=True, version=2))
        self.assertEqual(saved, SAVED | dict(page=SAVED["page"] | dict(title=archive.RENAMED, archived=True)))
        self.assertEqual(card["kind"]["issue_id"], TASK)
        self.assertTrue(all(c.args[1] == TASK for c in follow.call_args_list))
        self.assertTrue(all(c.kwargs["tasks"] == [("p", 0, TASK)] for c in note.call_args_list[1:]))
        self.assertIn('type "!"', [c.args[0] for c in reader.command.call_args_list])
        self.assertIn("key enter cmd-z", [c.args[0] for c in owner.command.call_args_list])
        self.assertTrue(any(c.kwargs.get("writable") is False for c in note.call_args_list))
        self.assertEqual(reader.click_selector.call_args.args, ("role:button id:note-task-0",))

    def test_archive_does_not_hide_changed_snapshot_or_canonical_task_board_ids(self):
        for corruption in ("archive-bytes", "task-uuid", "board-uuid", "reader-write", "denial-card"):
            with self.subTest(corruption=corruption), self.assertRaises(RuntimeError):
                self.archive(corruption)

    def test_archived_card_rejects_each_write_control_for_both_roles(self):
        for field in ("task-save", "task-archive", "task-title"):
            ui = Mock()
            ui.command.side_effect = lambda cmd: {"count": int(cmd == "find id:" + field)}
            with self.subTest(field=field), self.assertRaises(RuntimeError):
                archive.archived_card(ui, ISSUE | dict(archived=True))

    def task_cycle(self, corruption=None):
        a, b = Mock(), Mock()
        for ui in (a, b):
            ui.element.return_value = {"bounds": {"x": 10, "y": 10}}
        bob = dict(id=USER, display_name="Борис")
        issue, board, saved = dict(ISSUE), [], copy.deepcopy(SAVED)
        def click_a(field):
            nonlocal issue
            if field == "task-save":
                issue = issue | dict(assignee=bob, version=2)
        def click_b(field):
            nonlocal issue
            if field == "task-save":
                if issue["version"] == 2 and issue["status"] == "todo":
                    # First save conflicts, next after explicit rebase succeeds.
                    b.click.side_effect = click_rebased
        def click_rebased(field):
            nonlocal issue
            if field == "task-save":
                issue = issue | dict(status="in_progress" if issue["version"] == 2 else "done",
                                     version=issue["version"] + 1)
                if corruption == "dates":
                    issue["due_date"] = None
        a.click.side_effect, b.click.side_effect = click_a, click_b
        def api(path, **fields):
            nonlocal issue
            if path == "spaces/space/issues":
                if fields:
                    issue = issue | fields
                    return dict(issue)
                return [dict(issue)]
            if path == f"issues/{TASK}":
                return dict(issue)
            if path == "spaces/space/board":
                if fields:
                    card = copy.deepcopy(fields)
                    if corruption == "board":
                        card["kind"]["issue_id"] = USER
                    board.append(card)
                    return card
                return board
            if path == f"pages/{PAGE}":
                if corruption == "note" and issue["version"] > 1:
                    saved["update"] = [99]
                return copy.deepcopy(saved)
            raise AssertionError(path)
        with patch.object(cycle, "note") as note, patch.object(links, "follow_link") as follow, \
             patch("sys.stdout", new_callable=io.StringIO):
            result = cycle.exercise(a, b, api, "spaces/space", bob, f"pages/{PAGE}")
        return result, note, follow, a, b

    def test_task_cycle_conflict_explicit_rebase_preserves_fields_note_and_uuid(self):
        (expected, card, saved), note, follow, a, b = self.task_cycle()
        self.assertEqual(expected["id"], TASK)
        self.assertEqual((expected["version"], expected["status"], expected["due_date"]), (4, "done", ISSUE["due_date"]))
        self.assertEqual(card["kind"]["issue_id"], TASK)
        self.assertEqual(saved, SAVED)
        self.assertTrue(all(c.args[1] == TASK for c in follow.call_args_list))
        self.assertEqual([c.args[0] for c in b.click.call_args_list].count("task-rebase"), 1)
        self.assertEqual(note.call_args_list[-1].kwargs["tasks"], [("p", 0, TASK)])

    def test_cycle_rejects_wrong_dates_board_or_note_writes(self):
        for corruption in ("dates", "board", "note"):
            with self.subTest(corruption=corruption), self.assertRaises(RuntimeError):
                self.task_cycle(corruption)

    def test_reconnect_uses_scalar_revisions_one_offline_input_and_personal_history(self):
        a, b, offline = Mock(), Mock(), Mock()
        snapshots = [dict(page=dict(revision=len(recovery.BASE) + n), update=[n]) for n in (1, 2, 4)]
        with patch.object(recovery, "note") as note, patch.object(recovery, "offline_view") as view, \
             patch.object(recovery, "wait_reconnected") as connected:
            result = recovery.reconnect(a, b, offline, Mock(side_effect=snapshots))
        self.assertEqual(result, snapshots[-1])
        offline.set.assert_called_once()
        offline.clear.assert_called_once()
        connected.assert_called_once_with(b)
        self.assertEqual([c.args[0] for c in b.command.call_args_list], ['type "Б"', "key cmd-z", "key cmd-shift-z"])
        a.command.assert_called_once_with('type "А"')
        a.append.assert_called_once_with(recovery.BASE)
        self.assertEqual([c.kwargs["pending"] for c in view.call_args_list], [0, 1, 1])
        self.assertEqual(note.call_args_list[-1].args[1], [recovery.FINAL])

    def test_reconnect_refusal_is_not_retried_and_always_clears_offline_gate(self):
        a, b, offline = Mock(), Mock(), Mock()
        with patch.object(recovery, "note"), patch.object(recovery, "offline_view", side_effect=RuntimeError("refused")):
            with self.assertRaises(RuntimeError):
                recovery.reconnect(a, b, offline, Mock())
        offline.clear.assert_called_once()
        b.command.assert_not_called()


class OversizedUndoTests(unittest.TestCase):
    # Exact stdout from the B6.6a Rust example, compressed only for these tests.
    # No dependency on ignored target files, Cargo, a Yjs encoder or a WS install.
    RAW = lzma.decompress(base64.b64decode(
        "/Td6WFoAAATm1rRGAgAhARYAAAB0L+Wj/AKaAlRdAD2IiEcEHE6KPoJ7VreB+CvbjaLVD1ByyYVJc2P/uRYgr3SgSC558yprcpRZ"
        "1/A8AqmH+zczW0HgptnWfSGOCo+RvE7UCrajVsXiCEKPwNBUGsQ9xj7BoCwL3QCCzGhpof887m4N2NG3R9wv4A1gDJJp1fFzCN0o"
        "lBywg1sJwBNbIOBYK8VeUaLnu9VoUM8ZMIX5buhg44Om2mx2tb/Bk5bu0EzjkSpbe6uWBqQLtb11pP3e/nZ6MqpdJfg60qsx04oV"
        "kZw7S0vq2L9IDeTGy/Na5bHH6X7gvdH9wWsJDfqTgk0Fq5AC5qKJbRB88iTawfJ/qKkk+cZKZRiJLt2rLM8xjcUJ6O80g8A7Eb/M"
        "v7ZFwoMT1WkPj7UZWlU54b2iPlZlfkj00HRWg5wEbsy92eiKrZct/y7rmh26zrCOCXX3t5cy2Ie/7VnndlBBe9NmMfd4N1dGuguC"
        "RfocLkYggxDVgRBrTyS6wxiroUwfR//+rQVhzT9YMKDmy1xNG9RXc22m4cj+eSG1qDOPYoR9WlFiknRJXMRogODIgAFCB6+PXCOY"
        "dkS4jonQViY0zI3ND4wn+qFVcm8PkdqERmqc6/rn52ieeAmbasKh+61C+d1TPfgpZAk7gMsqbN+1O/DEvS5fqg8+S2ZCkBMO/xCT"
        "+HF4WfgLzf+VKEYPqfx83vuaMC5WwI+F84OBwGXEJVP49ZE2MQWlsO5vwXBNRwzRkRGqrWAdus6xJxhcWYbpZlJYvul2bdukPTEc"
        "13i58ri85wB+oC9ZiUumBPUvL5IBaNi1uAAAAGT20bYO5rffAAHwBJuFcAA8rceBscRn+wIAAAAABFla"))

    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        self.run = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        self.path = self.run / "rust.json"
        self.path.write_bytes(self.RAW)
        self.fixture = json.loads(self.RAW)
        self.text = self.fixture["blocks"][0]["text"]
        self.page = dict(SAVED["page"], revision=0)
        self.page.pop("archived")  # Page skips false on the wire.
        self.empty = dict(page=self.page, update=[17])
        self.seeded = dict(page=dict(self.page, revision=2), update=self.fixture["snapshot"])
        self.deleted = dict(page=dict(self.page, revision=3), update=[3])
        self.saved = dict(page=dict(self.page, revision=4), update=[4])
        self.ws = Mock()
        self.connect = Mock(return_value=nullcontext(self.ws))
        stack.enter_context(patch.dict(sys.modules, {"websockets.sync.client": SimpleNamespace(connect=self.connect)}))
        self.a, self.b = Mock(), Mock()
        self.a.profile, self.b.profile = self.run / "client-owner", self.run / "client-peer"
        # The selector's center is outside the 1280 × 801 driver window.
        self.surface = dict(bounds=dict(x=302, y=227, width=920, height=66594), focused=True)
        self.warning = dict(label="UI-ввод не сохранён · черновик только в памяти")
        self.a.element.side_effect = [self.surface, self.surface, dict(label="Скопировать UI-черновик"),
                                      dict(label="Вернуться к заметке"), self.warning, dict(label="Синхронизировано")]
        before = observation("!") | dict(can_undo=True)
        self.refused = before | dict(unsubmitted=True, writable=False, can_undo=False)
        self.views = [observation(self.text), observation(self.text), observation(), observation(),
                      before, before, before.copy(), before.copy()]
        self.note = stack.enter_context(patch.object(recovery, "note", side_effect=self.views))
        stack.enter_context(patch.object(recovery, "read_observation", side_effect=[self.refused, before]))
        self.snapshots = [self.seeded, self.deleted, self.saved, self.saved, self.saved]

    def exercise(self):
        return recovery.oversized_undo(self.a, self.b, Mock(side_effect=self.snapshots), [self.text],
                                       ids=["p"], seeded=self.seeded)

    def test_large_undo_drives_native_refusal_and_reset_without_restoring_large_text(self):
        witness = self.exercise()
        self.assertEqual(witness["before"], witness["restored"])
        self.assertEqual([c.args[0] for c in self.a.command.call_args_list],
                         ["click 762.0 239", "key cmd-a backspace", "key cmd-z"])
        self.b.command.assert_called_once_with('type "!"')
        self.a.click.assert_called_once_with("reset-block-draft")
        self.assertEqual([c.args[0] for c in self.a.element.call_args_list],
                         [smoke.NOTE_INPUT, smoke.NOTE_INPUT, "id:copy-block-draft", "id:reset-block-draft",
                          "id:note-sync-status", "id:note-sync-status"])
        self.a.reset_mock()
        with self.assertRaises(RuntimeError):
            recovery.oversized_undo(self.a, self.b, Mock(), ["small"], ids=["p"], seeded=self.seeded)
        self.a.command.assert_not_called()

    def test_large_undo_detects_legacy_oversized_live_restore_before_warning_reset(self):
        self.refused["blocks"] = observation(self.text)["blocks"]
        with self.assertRaisesRegex(RuntimeError, "document/history"):
            self.exercise()
        self.a.click.assert_not_called()

    def test_large_undo_stops_before_select_all_if_surface_not_focused(self):
        self.surface.update(focused=False)
        self.surface["bounds"].update(width=601)
        with self.assertRaisesRegex(RuntimeError, "focus"):
            self.exercise()
        self.a.command.assert_called_once_with("click 602.5 239")

    def test_wrong_warning_is_not_dismissed(self):
        self.warning.update(label="Синхронизировано")
        with self.assertRaisesRegex(RuntimeError, "Russian"):
            self.exercise()
        self.a.click.assert_not_called()

    def test_server_mutation_during_warning_is_not_hidden_by_reset(self):
        self.snapshots[3] = dict(self.saved, update=[5])
        with self.assertRaisesRegex(RuntimeError, "document/history"):
            self.exercise()
        self.a.click.assert_not_called()

    def test_reset_cannot_clear_undo_or_leave_a_queue(self):
        self.views[6].update(can_undo=False, pending=1)
        with self.assertRaisesRegex(RuntimeError, "document/history"):
            self.exercise()
        self.a.click.assert_called_once_with("reset-block-draft")

    def test_oversized_fixture_validation_rejects_schema_order_limits_and_block_corruption(self):
        self.assertEqual(recovery.load_oversized_fixture(self.path)["fixture"], self.fixture)
        # Exercise field validation independently of the pin, as for a new Rust export.
        for name, change in (
            ("unknown-key", lambda f: f.update(extra=True)),
            ("wrong-format", lambda f: f.update(format="legacy")),
            ("missing-key", lambda f: f.pop("blocks")),
            ("reordered-pushes", lambda f: f["seed_pushes"].reverse()),
            ("missing-push", lambda f: f["seed_pushes"].pop()),
            ("duplicate-id", lambda f: f["seed_pushes"][1].update(change_id=f["seed_pushes"][0]["change_id"])),
            ("wrong-type", lambda f: f["seed_pushes"][0].update(type="applied")),
            ("extra-push-field", lambda f: f["seed_pushes"][0].update(revision=1)),
            ("oversized-update", lambda f: f["seed_pushes"][0].update(update=[0] * (256 * 1024 + 1))),
            ("boolean-byte", lambda f: f["seed_pushes"][0].update(update=[True])),
            ("empty-update", lambda f: f["seed_pushes"][0].update(update=[])),
            ("invalid-snapshot-byte", lambda f: f["snapshot"].append(256)),
            ("wrong-block-order", lambda f: f["blocks"].append(dict(id="q", text=""))),
            ("invalid-block-id", lambda f: f["blocks"][0].update(id="")),
            ("short-block", lambda f: f["blocks"][0].update(text="short")),
            ("extra-block-field", lambda f: f["blocks"][0].update(tasks=[])),
            ("empty-snapshot", lambda f: f.update(snapshot=[])),
        ):
            value = json.loads(self.RAW)
            change(value)
            raw = json.dumps(value).encode()
            self.path.write_bytes(raw)
            with self.subTest(case=name), patch.object(recovery, "FIXTURE_SHA256", hashlib.sha256(raw).hexdigest()), \
                 self.assertRaisesRegex(RuntimeError, "fields or limits"):
                recovery.load_oversized_fixture(self.path)

    def test_json_wire_and_snapshot_have_separate_limits(self):
        for key in ("MAX_WS_BYTES", "MAX_SNAPSHOT_BYTES"):
            with self.subTest(limit=key), patch.object(recovery, key, 262144), self.assertRaises(RuntimeError):
                recovery.load_oversized_fixture(self.path)

    def test_oversized_seed_rejects_external_endpoint_before_http_or_websocket(self):
        api = Mock()
        for address in ("example.com:80", "127.0.0.1:8787", ADDRESS + "/path"):
            with self.subTest(address=address), self.assertRaises(RuntimeError):
                recovery.seed_oversized_fixture(address, api, self.page, self.fixture)
        api.assert_not_called()
        self.connect.assert_not_called()

    def test_oversized_entrypoint_rejects_bad_fixture_before_pin_server_or_gui(self):
        with patch.object(duo, "pinned_client", side_effect=AssertionError("unexpected pin")) as pin, \
             patch.object(smoke, "isolated_server") as server, \
             patch.object(duo, "window") as window:
            snapshot_byte = self.RAW.rindex(b",97,") + 1
            for raw in (b"", b"{", b'{"blocks":[],"blocks":[]}', self.RAW[:-1],
                        self.RAW.replace(b"aaa", b"baa", 1), self.RAW.replace(b",97,", b",96,", 1),
                        self.RAW[:snapshot_byte] + b"98" + self.RAW[snapshot_byte+2:]):
                self.path.write_bytes(raw)
                with self.assertRaises(RuntimeError):
                    recovery.main(["--oversized-undo", "--fixture", str(self.path)])
            pin.assert_not_called()
            server.assert_not_called()
            window.assert_not_called()

    def run_entry(self, *, bad_ack=None, saved=None, disk=None, initial=None):
        binary = self.run / "artifact/nerveboard-desktop"
        replies = [dict(type="snapshot", snapshot=self.empty)] + [
            dict(p, type="applied", revision=i) for i, p in enumerate(self.fixture["seed_pushes"], 1)]
        if bad_ack:
            index, fields = bad_ack
            replies[index].update(fields)
        self.ws.recv.side_effect = map(json.dumps, replies)
        snapshots = iter([initial or self.empty, saved or self.seeded, *self.snapshots, self.saved])
        closed = []
        def api(path, **fields):
            if path == "me":
                return dict(id=TASK)
            if path == "auth/register":
                return dict(user=dict(id=USER))
            if path == "auth/login":
                return dict(token="synthetic-token")
            if path.endswith("/members"):
                return
            self.assertEqual(path, f"pages/{PAGE}")
            self.assertFalse(fields)
            return next(snapshots)

        @contextmanager
        def editor(pin, address, screens, name, email, password):
            self.assertEqual((pin, address, screens), (binary, ADDRESS, self.run / "screens"))
            self.assertEqual([c[0] for c in self.ws.method_calls], ["recv", "send", "recv", "send", "recv"])
            yield {"owner": self.a, "peer": self.b}[name]
            closed.append(name)

        def evidence(*args, **kwargs):
            self.assertEqual(closed, ["peer", "owner"])
            self.assertTrue(kwargs["writer_closed"])
            return dict(changes=[], draft=None, recorded_held=[]) | (disk or {})

        with patch.object(duo, "pinned_client", return_value=nullcontext(binary)), \
             patch.object(smoke, "isolated_server", return_value=nullcontext(ADDRESS)), \
             patch.object(smoke, "seed_page", return_value=(api, SPACE, self.page)), \
             patch.object(duo, "window", side_effect=editor) as window, \
             patch.object(recovery, "disk_evidence", side_effect=evidence), \
             patch.object(sys, "stdout", new_callable=io.StringIO):
            self.window = window
            recovery.main(["--oversized-undo", "--fixture", str(self.path)])

    def test_oversized_entrypoint_acks_exact_rust_messages_before_two_logins_and_records_proof(self):
        self.run_entry()
        self.assertEqual(self.connect.call_args.args[0], f"ws://{ADDRESS}/api/v1/pages/{PAGE}/sync")
        self.assertIsNone(self.connect.call_args.kwargs["proxy"])
        self.assertEqual(self.connect.call_args.kwargs["additional_headers"], {"Authorization": "Bearer synthetic-token"})
        self.assertEqual([json.loads(c.args[0]) for c in self.ws.send.call_args_list], self.fixture["seed_pushes"])
        for ui, call in zip((self.a, self.b), self.note.call_args_list):
            ui.login.assert_called_once_with()
            self.assertEqual(call.args, (ui, [self.text]))
            self.assertEqual(call.kwargs, {"ids": ["p"]})
        raw = (self.run / "oversized-undo-proof.json").read_text()
        self.assertNotIn("synthetic-token", raw)
        proof = json.loads(raw)
        self.assertEqual(proof["fixture"]["sha256"], hashlib.sha256(self.RAW).hexdigest())
        self.assertEqual(proof["seeded"]["saved"], self.seeded)
        self.assertEqual(proof["witness"]["server_after"], self.saved)
        self.assertEqual(proof["witness"]["refused"], self.refused)
        self.assertEqual(len(proof["disk"]), 2)

    def test_seed_rejects_archived_or_malformed_page_before_login(self):
        for archived in (True, None, 0):
            page = dict(self.page, archived=archived)
            api = Mock(return_value=dict(self.empty, page=page))
            with self.subTest(archived=archived), self.assertRaisesRegex(RuntimeError, "fresh empty page"):
                recovery.seed_oversized_fixture(ADDRESS, api, page, self.fixture)
            api.assert_called_once_with(f"pages/{PAGE}")
        self.connect.assert_not_called()

    def test_seed_failures_gate_windows_and_stop_at_first_mismatched_ack(self):
        for count, kwargs in (
                (0, dict(initial=dict(self.empty, update=[]))),
                (0, dict(initial=dict(self.empty, page=dict(self.page, revision=1)))),
                (0, dict(initial=dict(self.empty, update=[99]))),
                (1, dict(bad_ack=(1, dict(change_id=USER)))),
                (1, dict(bad_ack=(1, dict(revision=True)))),
                (1, dict(bad_ack=(1, dict(type="error")))),
                (2, dict(bad_ack=(2, dict(update=[1])))),
                (2, dict(saved=dict(self.seeded, update=[2]))),
                (2, dict(saved=dict(self.seeded, page=dict(self.page, revision=3))))):
            self.ws.reset_mock()
            with self.subTest(pushes=count), self.assertRaises(RuntimeError):
                self.run_entry(**kwargs)
            self.window.assert_not_called()
            self.assertEqual(self.ws.send.call_count, count)
        self.assertFalse((self.run / "oversized-undo-proof.json").exists())

    def test_durable_tail_after_shutdown_prevents_success_proof(self):
        with self.assertRaisesRegex(RuntimeError, "SQLite queue"):
            self.run_entry(disk=dict(changes=[dict(rejected=False)]))
        self.assertFalse((self.run / "oversized-undo-proof.json").exists())


class ArchiveRecoveryEntrypointTests(unittest.TestCase):
    def setUp(self):
        root = identity.TARGET / "native-runs"
        root.mkdir(parents=True, exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix="unit-b63b3-entry-", dir=root)
        self.addCleanup(self.tmp.cleanup)
        self.run = Path(self.tmp.name)
        self.binary = self.run / "artifact/nerveboard-desktop"

    def run_main(self, module):
        events, launches = [], []
        archived = ISSUE | dict(archived=True, version=2)
        card = dict(kind=dict(type="issue", issue_id=TASK))
        @contextmanager
        def server():
            events.append("server")
            yield ADDRESS
        @contextmanager
        def child(binary, **settings):
            identity.verify_pinned_client(binary)
            env = identity.launch_environment(settings)
            launches.append((binary, env))
            events.append("launch")
            yield SimpleNamespace(wait=lambda timeout: 0)
            events.append("reaped")
        @contextmanager
        def proxy(address, offline):
            self.assertEqual(address, ADDRESS)
            yield "127.0.0.1:49153", []
        def api(path, **fields):
            if path == "auth/register":
                return dict(user=dict(id=USER, display_name="Борис"))
            if path == "me":
                return dict(id=TASK)
            if path.startswith("pages/"):
                return SAVED
            if path.startswith("issues/"):
                return archived if module is archive else ISSUE
            if path.endswith("/issues"):
                return [ISSUE]
            if path.endswith("/board"):
                return [card]
            return None
        def disk(profile, address, user, page, *, writer_closed, wal_copy):
            self.assertTrue(writer_closed)
            self.assertEqual(events[-2:], ["reaped", "reaped"])
            self.assertEqual(page, PAGE)
            self.assertEqual(wal_copy, self.run / ("disk-evidence-" + profile.name))
            return dict(changes=[], draft=None)
        with ExitStack() as stack:
            def stub(obj, name, **kwargs):
                return stack.enter_context(patch.object(obj, name, **kwargs))
            stub(identity, "create_run", return_value=self.run)
            def pin(run):
                events.append("pin")
                return self.binary
            stub(identity, "pin_client", side_effect=pin)
            verify = stub(identity, "verify_pinned_client", return_value=self.binary)
            stub(smoke, "isolated_server", new=server)
            stub(smoke, "child", new=child)
            stub(smoke, "seed_page", return_value=(api, SPACE, SAVED["page"]))
            stub(duo, "Window", side_effect=lambda proc, screens, *args:
                 Mock() if screens == self.run / "screens" else self.fail("Shared screenshot path"))
            stub(duo.signal, "signal")
            stub(duo.signal, "alarm")
            stub(module, "note", return_value=observation("\ufffc"))
            stub(links, "follow_link")
            stack.enter_context(patch.dict(os.environ, dict(OPENAI_API_KEY="must-not-leak", HTTPS_PROXY="foreign",
                                                           NERVEBOARD_TEST_KEYCHAIN="synthetic-local")))
            stack.enter_context(patch("sys.stdout", new_callable=io.StringIO))
            if module is archive:
                stub(archive, "exercise", return_value=(archived, SAVED, card))
                stub(archive, "archived_card")
            elif module is cycle:
                stub(cycle, "exercise", return_value=(ISSUE, card, SAVED))
            else:
                stub(recovery.proxy, "dropping_proxy", new=proxy)
                stub(recovery, "reconnect", return_value=SAVED)
                stub(recovery, "disk_evidence", side_effect=disk)
            module.main()
            self.assertEqual(verify.call_count, len(launches))
        self.assertEqual(events[:2], ["pin", "server"])
        for binary, env in launches:
            self.assertEqual(binary, self.binary)
            self.assertEqual(identity.profile_path(env["NERVEBOARD_DATA_DIR"]).parent, self.run)
            self.assertEqual(env["NERVEBOARD_TEST_SYNTHETIC"], "1")
            for secret in ("OPENAI_API_KEY", "HTTPS_PROXY", "NERVEBOARD_TEST_KEYCHAIN"):
                self.assertNotIn(secret, env)
        return launches

    def test_archive_entrypoint_restarts_same_pin_owned_profile_explicit_server(self):
        launches = self.run_main(archive)
        self.assertEqual(len(launches), 3)
        self.assertEqual(launches[0], launches[2])
        self.assertNotEqual(launches[0], launches[1])
        self.assertTrue(all(env["NERVEBOARD_SERVER_URL"] == "http://" + ADDRESS for _, env in launches))

    def test_cycle_entrypoint_restarts_both_profiles_and_resupplies_server(self):
        launches = self.run_main(cycle)
        self.assertEqual(len(launches), 4)
        self.assertEqual(launches[:2], launches[2:])
        self.assertNotEqual(launches[0], launches[1])
        self.assertTrue(all(env["NERVEBOARD_SERVER_URL"] == "http://" + ADDRESS for _, env in launches))

    def test_recovery_entrypoint_restarts_peer_through_same_owned_proxy(self):
        launches = self.run_main(recovery)
        self.assertEqual(len(launches), 4)
        self.assertEqual(launches[:2], launches[2:])
        self.assertEqual([env["NERVEBOARD_SERVER_URL"] for _, env in launches],
                         ["http://" + ADDRESS, "http://127.0.0.1:49153"] * 2)
        proof = json.loads((self.run / "recovery-proof.json").read_text())
        self.assertEqual(proof["remaining"], list(recovery.GAPS))

    def test_all_three_fail_before_server_without_checked_isolated_bundle(self):
        for module in (archive, cycle, recovery):
            with patch.object(identity, "create_run", return_value=self.run), \
                 patch.object(identity, "pin_client", side_effect=RuntimeError("missing test bundle")), \
                 patch.object(smoke, "isolated_server") as server, self.assertRaises(RuntimeError):
                module.main()
            server.assert_not_called()

    def test_all_three_have_no_legacy_input_fixture_file_archive_or_launch_fallback(self):
        for module in (archive, cycle, recovery):
            source = Path(module.__file__).read_text()
            tree = ast.parse(source)
            if module is not recovery:
                self.assertNotIn("websockets.sync", source)
            for obsolete in ("target/screens", "/tmp", "[[issue:", "Textarea", "UndoDraft", "*chunk.encode()",
                             "copy-local-note", "revert-local-note", "draft_id", "set_model", "keychain=True"):
                self.assertNotIn(obsolete, source)
            for call in (n for n in ast.walk(tree) if isinstance(n, ast.Call)):
                if isinstance(call.func, ast.Attribute) and call.func.attr in ("ready", "element") and len(call.args) > 1:
                    self.assertFalse(isinstance(call.args[0], ast.Attribute) and call.args[0].attr == "NOTE_INPUT")
                if isinstance(call.func, ast.Attribute) and call.func.attr == "window":
                    self.assertEqual(ast.unparse(call.args[0]), "binary")
                    self.assertGreaterEqual(len(call.args), 6)
            self.assertNotIn(".unlink(", source)
            self.assertNotIn(".rmtree(", source)


if __name__ == "__main__":
    unittest.main()
