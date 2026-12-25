"""Database selection safety tests: no PostgreSQL, Docker or GUI required."""

import os
import json
import sys
import unittest
from contextlib import nullcontext
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
smoke = import_module("native-smoke")

LOCAL = "postgres://test:test@127.0.0.1:55433/nerveboard_test"


class NativeDatabaseTests(unittest.TestCase):
    def test_environment_wins_without_reading_fallback(self):
        with patch.dict(os.environ, {"TEST_DATABASE_URL": LOCAL}, clear=True), \
                patch.object(Path, "read_text", side_effect=AssertionError("fallback read")):
            self.assertEqual(smoke.test_database_url(), LOCAL)

    def test_fallback_only_when_environment_is_absent(self):
        with patch.dict(os.environ, {"DATABASE_URL": "postgres://external/production"}, clear=True), \
                patch.object(Path, "read_text", return_value=f"# example\nTEST_DATABASE_URL={LOCAL}\n"):
            self.assertEqual(smoke.test_database_url(), LOCAL)

    def test_local_postgresql_urls(self):
        for host in ("127.0.0.1", "localhost", "[::1]"):
            for scheme in ("postgres", "postgresql"):
                url = f"{scheme}://test:test@{host}:55433/other_test"
                with self.subTest(url=url), patch.dict(os.environ, {"TEST_DATABASE_URL": url}, clear=True):
                    self.assertEqual(smoke.test_database_url(), url)

    def test_unsafe_environment_is_rejected_before_any_process(self):
        unsafe = [
            "", LOCAL.replace("nerveboard_test", "nerveboard"),
            LOCAL.replace("127.0.0.1", "db.example.org"),
            LOCAL.replace("127.0.0.1", "127.0.0.1.example.org"),
            LOCAL.replace("127.0.0.1", "0.0.0.0"),
            LOCAL.replace("postgres://", "https://"),
            LOCAL.replace("55433", "bad"), LOCAL.replace("55433", "0"),
            LOCAL.replace("55433", "65536"),
            LOCAL.replace("nerveboard_test", "production/other_test"),
            LOCAL.replace("nerveboard_test", "nerveboard%5ftest"),
            LOCAL + "?host=db.example.org", LOCAL + "?hostaddr=192.0.2.1",
            LOCAL + "?dbname=production", LOCAL + "?options=-csearch_path=public",
            LOCAL + "?", LOCAL + "#fragment", LOCAL + "#", "\n" + LOCAL,
            "postgres://[::1/nerveboard_test", "host=localhost dbname=nerveboard_test",
        ]
        for url in unsafe:
            with self.subTest(url=url), patch.dict(os.environ, {"TEST_DATABASE_URL": url}, clear=True), \
                    patch.object(Path, "read_text", side_effect=AssertionError("invalid env fell back")), \
                    patch.object(smoke.subprocess, "check_output") as sql, \
                    patch.object(smoke.subprocess, "Popen") as process:
                with self.assertRaisesRegex(RuntimeError, "TEST_DATABASE_URL must"):
                    with smoke.isolated_server():
                        self.fail("unsafe URL reached the server")
                sql.assert_not_called()
                process.assert_not_called()

    def test_unsafe_or_missing_fallback_is_rejected_before_sql(self):
        for config in ("", "TEST_DATABASE_URL=postgres://localhost/production\n",
                       "TEST_DATABASE_URL=postgres://external/nerveboard_test\n"):
            with self.subTest(config=config), patch.dict(os.environ, {}, clear=True), \
                    patch.object(Path, "read_text", return_value=config), \
                    patch.object(smoke.subprocess, "check_output") as sql, \
                    patch.object(smoke.subprocess, "Popen") as process:
                with self.assertRaises(RuntimeError):
                    with smoke.isolated_server():
                        self.fail("unsafe fallback reached the server")
                sql.assert_not_called()
                process.assert_not_called()

    def test_sql_uses_selected_url_and_ignores_libpq_environment(self):
        with patch.dict(os.environ, {"TEST_DATABASE_URL": LOCAL, "PGHOSTADDR": "192.0.2.1",
                                    "PGSERVICE": "production", "PGOPTIONS": "-csearch_path=public"}, clear=True), \
                patch.object(smoke.subprocess, "check_output", side_effect=RuntimeError("stop before SQL")) as sql, \
                patch.object(smoke.subprocess, "Popen") as process:
            with self.assertRaisesRegex(RuntimeError, "stop before SQL"):
                with smoke.isolated_server():
                    self.fail("unexpected server launch")
            command = sql.call_args.args[0]
            url = command[command.index("-d") + 1]
            self.assertTrue(url.startswith(LOCAL + "?options=-c%20search_path%3Dnerveboard_smoke_"))
            self.assertFalse(any(key.startswith("PG") for key in sql.call_args.kwargs["env"]))
            process.assert_not_called()

    def test_change_observer_reads_all_rows_from_the_servers_own_schema_each_time(self):
        log = [["page", "user", 1, "first", "00ff"], ["page", "user", 2, "duplicate", "00ff"]]
        queries = []
        def sql(command, **kwargs):
            url, statement = command[-3], command[-1]
            self.assertTrue(url.startswith(LOCAL + "?options=-c%20search_path%3Dnerveboard_smoke_"))
            schema = url.split("%3D")[-1]
            if "current_schema()" in statement:
                return schema
            if "page_changes" in statement:
                self.assertIn(f"FROM {schema}.page_changes ORDER BY page_id,revision", statement)
                self.assertIn("page_id,author_id,revision,change_id,encode(update_data,'hex')", statement)
                queries.append(url)
                return "\n".join(map(json.dumps, log[:len(queries)]))
            return ""
        server = SimpleNamespace(stdout=["Nervboard listening 127.0.0.1:49152"])
        with patch.dict(os.environ, {"TEST_DATABASE_URL": LOCAL}, clear=True), \
                patch.object(smoke.subprocess, "check_output", side_effect=sql), \
                patch.object(smoke, "child", return_value=nullcontext(server)) as child:
            with smoke.isolated_server(with_changes=True) as (address, changes):
                self.assertEqual(address, "127.0.0.1:49152")
                self.assertEqual(changes(), log[:1])
                self.assertEqual(changes(), log)
        self.assertEqual(queries, [child.call_args.kwargs["DATABASE_URL"]] * 2)


if __name__ == "__main__":
    unittest.main()
