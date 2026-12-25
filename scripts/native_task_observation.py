"""Read-only task and block observations; no model writes."""
import json
import time
from importlib import import_module

smoke = import_module("native-smoke")
canonical_uuid = smoke.canonical_uuid


def task_markers(state):
    return [(block["id"], offset, canonical_uuid(task))
            for block in state["blocks"] for offset, task in block["tasks"]]


def note(ui, texts, *, ids, tasks=(), writable=True, styles=None, bold=None):
    """Wait for the exact acknowledged view, including readers with writable=false."""
    if styles is None:
        styles = [("paragraph", None)] * len(texts)
    ui.element(smoke.NOTE_INPUT)
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        state = smoke.read_note_state(ui.element(smoke.NOTE_STATE))
        if (state["ready"] and state["connected"] and state["pending"] == 0
                and state["writable"] is writable
                and [b["text"] for b in state["blocks"]] == list(texts)
                and [b["id"] for b in state["blocks"]] == list(ids)
                and [(b["kind"], b["number"]) for b in state["blocks"]] == list(styles)
                and (bold is None or [b["bold"] for b in state["blocks"]] == bold)
                and task_markers(state) == list(tasks)):
            return state
        ui.command("wait 100")
    ui.capture("failure-task-observation")
    raise RuntimeError(f"{ui.name} did not reach the acknowledged text/IDs/kinds/numbers/bold/UUIDs/access state")


def task_selector(state, task):
    """Button indices follow embedded marker order, never title or token geometry."""
    task = canonical_uuid(task)
    if (not state["ready"] or not state["connected"] or state["pending"]
            or state["held"] or state["unsubmitted"] or state["error"]):
        raise RuntimeError("Task navigation requires an acknowledged note")
    matches = [index for index, (_, _, found) in enumerate(task_markers(state)) if found == task]
    if len(matches) != 1:
        raise RuntimeError("Expected exactly one embedded task UUID before opening its button")
    # The named task buttons are siblings of the scrolling `editor` surface,
    # not its descendants. UUID/order above disambiguates the exact button.
    return f"role:button id:note-task-{matches[0]}"


def issue_selector(issue, name=None):
    label = f"{issue['key']} · {issue['title']}"
    if name is not None:
        label += f" · Ответственный — {name}"
    # UUID also disambiguates equal titles/names in Kanban and roadmap.
    return f"role:button id:{canonical_uuid(issue['id'])} label:{json.dumps(label, ensure_ascii=False)}"
