"""Where each screen's data comes from, how long it stays fresh, and how it is fetched.

``load(keys)`` is the whole policy, stale-while-revalidate:

* fresh in the local cache → returned at once, no network, no heavy imports;
* stale but recent enough → returned at once and refreshed by a detached background
  process, so the *next* command is fresh;
* missing, too old or ``force`` → fetched now, every key concurrently over a single
  Campus session (one login handshake for the whole screen).

``force`` (``--fresco``) is strict: nothing read from disk is served as an answer, so a
screen either shows what the Campus said just now or says why it could not ask.

Keys are ``name`` or ``name/param`` (``horario/2026-11-16``, ``contenidos/64462``). Every
list that Moodle pages is followed until it is exhausted; a list that cannot be finished
is an error, never a shorter answer pretending to be complete.
"""

from __future__ import annotations

import contextlib
import os
import sys
import time
from collections.abc import Awaitable, Callable
from dataclasses import dataclass
from datetime import date, datetime, timedelta
from typing import Any

from . import store

MINUTE, HOUR, DAY = 60, 3600, 86400

# Moodle pages every list. Walking a whole course is normal; walking hundreds of pages
# means the paging is broken, and saying so beats showing half a course as if it were all.
MAX_PAGES = 100
CONTENTS_PAGE = 100
NOTIFICATIONS_PAGE = 30
MESSAGES_PAGE = 50
EVENT_LIMIT = 200  # the Cronograma's ceiling (Moodle's own); asking for more is an error


class PaginationIncomplete(ValueError):
    """A list could not be walked to its end; the screen must show this, not a prefix."""


@dataclass(frozen=True, slots=True)
class Source:
    label: str
    ttl: float  # fresh for this long
    max_stale: float  # shown (and refreshed behind) up to this age
    fetch: Callable[[Any, str], Awaitable[Any]]  # (service, param) -> JSON data
    slow: bool = False  # warn that the first fetch can take a while


@dataclass(slots=True)
class Result:
    key: str
    data: Any = None
    age: float | None = None  # seconds since it was fetched; 0 when just fetched
    refreshing: bool = False  # a background refresh was started
    error: str | None = None  # why fresh data could not be fetched
    login_needed: bool = False
    truncated: bool = False  # the list stopped at the source's own ceiling
    persisted: bool = False  # the answer is (now) on disk, for this account only
    identity: str | None = None  # why the account could not be told (None: it was)

    @property
    def ok(self) -> bool:
        return self.data is not None


# --- fetchers (heavy imports stay inside: only a cache miss pays for them) -----------


async def _pendientes(service: Any, _param: str) -> Any:
    return await service.list_events(
        days=60, include_overdue=True, course_ids=None, limit=EVENT_LIMIT
    )


async def _cursos(service: Any, _param: str) -> Any:
    return await service.list_courses(include_archived=True)


async def _contenidos(service: Any, course_id: str) -> Any:
    """Every activity of the course, following Moodle's pages to the last one."""

    items: list[Any] = []
    offset, page = 0, {}
    for _ in range(MAX_PAGES):
        page = await service.list_course_contents(int(course_id), None, offset, CONTENTS_PAGE)
        batch = page.get("items") or []
        items.extend(batch)
        if not page.get("has_more") or not batch:
            return {**page, "items": items, "offset": 0, "returned": len(items), "has_more": False}
        offset = int(page.get("next_offset") or offset + len(batch))
    raise PaginationIncomplete(
        f"Moodle no terminó de listar las actividades del curso tras "
        f"{MAX_PAGES * CONTENTS_PAGE} elementos: no se muestra una lista incompleta."
    )


async def _notificaciones(service: Any, _param: str) -> Any:
    """Every notification, page by page (Moodle hands them out 30 at a time)."""

    keep = (
        "id",
        "subject",
        "smallmessage",
        "component",
        "eventtype",
        "timecreated",
        "read",
        "contexturl",
        "contexturlname",
    )
    from .text import html_to_text

    items = []
    unread = 0
    offset = 0
    for _ in range(MAX_PAGES):
        # "all" and the read/unread filter below: Moodle filters one page at a time, so a
        # filtered page is shorter than the page asked for and would end the walk early.
        result = await service.list_notifications("all", offset, NOTIFICATIONS_PAGE)
        payload = result.get("result") or {}
        unread = int(payload.get("unreadcount") or unread or 0)
        batch = [item for item in payload.get("notifications") or [] if isinstance(item, dict)]
        for item in batch:
            entry = {name: item.get(name) for name in keep}
            # The whole message, as text, so `campus notificaciones N` reads it offline.
            entry["text"] = html_to_text(item.get("fullmessagehtml") or item.get("fullmessage"))
            items.append(entry)
        if len(batch) < NOTIFICATIONS_PAGE:
            return {"unread": unread, "items": items}
        offset += len(batch)
    raise PaginationIncomplete(
        f"Moodle no terminó de listar las notificaciones tras "
        f"{MAX_PAGES * NOTIFICATIONS_PAGE}: no se muestra una lista incompleta."
    )


async def _perfil(service: Any, _param: str) -> Any:
    result = await service.get_my_profile()
    users = result.get("result") or []
    user = users[0] if users else {}
    # Only what the header shows: no e-mail, preferences or ids on disk.
    return {
        "fullname": user.get("fullname"),
        "firstname": user.get("firstname"),
        "lastname": user.get("lastname"),
    }


async def _confirmed(method: Any, *args: Any) -> Any:
    """Pages that leave the same trace as opening them on the web: the engine asks for a
    one-time confirmation even to read them; running the command is that confirmation."""

    preview = await method(*args, None)
    return await method(*args, preview["confirmation_token"])


async def _notas(service: Any, course_id: str) -> Any:
    return await _confirmed(service.inspect_my_grades, int(course_id) if course_id else None)


async def _foro(service: Any, course_module_id: str) -> Any:
    return await _confirmed(service.inspect_forum_discussions, int(course_module_id), 0)


async def _debate(service: Any, discussion_id: str) -> Any:
    preview = await service.inspect_discussion_posts(int(discussion_id), 0, 100, None)
    return await service.inspect_discussion_posts(
        int(discussion_id), 0, 100, preview["confirmation_token"]
    )


async def _message_page(service: Any, direction: str, sent: bool) -> list[dict[str, Any]]:
    """Every conversation of one direction, page by page."""

    items: list[dict[str, Any]] = []
    offset = 0
    for _ in range(MAX_PAGES):
        page = await service.list_messages(
            direction, "conversations", "all", offset, MESSAGES_PAGE, True
        )
        batch = page.get("items") or []
        items.extend({**item, "sent": sent} for item in batch)
        if len(batch) < MESSAGES_PAGE:
            return items
        offset += len(batch)
    raise PaginationIncomplete(
        f"Moodle no terminó de listar los mensajes ({direction}) tras "
        f"{MAX_PAGES * MESSAGES_PAGE}: no se muestra una lista incompleta."
    )


async def _mensajes(service: Any, _param: str) -> Any:
    items = await _message_page(service, "received", sent=False)
    items += await _message_page(service, "sent", sent=True)
    people = {int(item["user_id_to" if item["sent"] else "user_id_from"] or 0) for item in items}
    names = await service.message_member_names(sorted(people - {0}))
    return {"items": items, "names": {str(key): value for key, value in names.items()}}


async def _conversa(service: Any, other_user_id: str) -> Any:
    return await service.conversation_with(int(other_user_id), 50)


async def _cuestionario(service: Any, course_module_id: str) -> Any:
    return await _confirmed(service.inspect_quiz_page, int(course_module_id))


SOURCES: dict[str, Source] = {
    "pendientes": Source("Cronograma", 10 * MINUTE, 12 * HOUR, _pendientes),
    "cursos": Source("Os meus cursos", 6 * HOUR, 30 * DAY, _cursos),
    "contenidos": Source("Contido do curso", 30 * MINUTE, 7 * DAY, _contenidos),
    "notificaciones": Source("Notificacións", 5 * MINUTE, 6 * HOUR, _notificaciones),
    "perfil": Source("Perfil", 7 * DAY, 90 * DAY, _perfil),
    "notas": Source("Cualificacións", HOUR, 7 * DAY, _notas),
    "foro": Source("Foro", 30 * MINUTE, 7 * DAY, _foro),
    "debate": Source("Debate", 15 * MINUTE, 7 * DAY, _debate),
    "mensajes": Source("Mensaxes", 5 * MINUTE, 6 * HOUR, _mensajes),
    "conversa": Source("Conversa", 5 * MINUTE, 6 * HOUR, _conversa),
    "cuestionario": Source("Cuestionario", 30 * MINUTE, 7 * DAY, _cuestionario),
}


def split(key: str) -> tuple[str, str]:
    name, _, param = key.partition("/")
    return name, param


def source(key: str) -> Source:
    return SOURCES[split(key)[0]]


# --- key helpers shared by the views ------------------------------------------------


def monday_of(day: date) -> date:
    return day - timedelta(days=day.weekday())


def horario_key(day: date | None = None) -> str:
    return f"horario/{monday_of(day or date.today()).isoformat()}"


def academic_year(today: date | None = None) -> str:
    today = today or date.today()
    start = today.year if today.month >= 9 else today.year - 1
    return f"{start}/{start + 1}"


def examenes_key(year: str | None = None) -> str:
    return f"examenes/{(year or academic_year()).replace('/', '-')}"


# --- loading ----------------------------------------------------------------------


def load(
    keys: list[str],
    *,
    force: bool = False,
    background: bool = True,
    quiet: bool = False,
    defer_slow: bool = False,
) -> dict[str, Result]:
    """Results for ``keys``, from the cache when possible (see module docstring).

    ``defer_slow``: a slow source with nothing usable cached is not awaited; it is
    fetched in the background and returned empty with ``refreshing`` set. Screens that
    combine several blocks (the Taboleiro) use it so one slow block never blocks them.
    """

    results: dict[str, Result] = {}
    to_fetch: list[str] = []
    to_refresh: list[str] = []
    for key in dict.fromkeys(keys):
        spec = source(key)
        cached = None if force else store.read(key)
        if cached is not None:
            data, age = cached
            if age < spec.ttl:
                results[key] = Result(key, data, age, persisted=True)
                continue
            if age < spec.max_stale:
                results[key] = Result(key, data, age, persisted=True)
                to_refresh.append(key)
                continue
        if defer_slow and spec.slow and not force:
            results[key] = Result(key)
            to_refresh.append(key)
            continue
        to_fetch.append(key)
    if to_fetch:
        fetched = fetch_now(to_fetch, quiet=quiet)
        for key in to_fetch:
            result = fetched[key]
            if not result.ok and not force:
                # Offline or logged out: old data with a warning beats an empty screen.
                # `--fresco` is strict, so it never does this: it reports the failure.
                stale = store.read(key)
                if stale is not None:
                    result.data, result.age = stale
                    result.persisted = True
            results[key] = result
    if to_refresh and background and refresh_in_background(to_refresh):
        for result in (results[key] for key in to_refresh):
            result.refreshing = True
    for result in results.values():
        _flag_truncation(result)
    return results


def _flag_truncation(result: Result) -> None:
    """Mark a list that stopped at the ceiling of its source, so the screen can say so."""

    if result.key.split("/", 1)[0] == "pendientes" and isinstance(result.data, list):
        result.truncated = len(result.data) >= EVENT_LIMIT


def identity_note(results: dict[str, Result]) -> str | None:
    """Why nothing was stored this time, when the account could not be told."""

    reason = next((result.identity for result in results.values() if result.identity), None)
    if reason is None:
        return None
    return (
        "no se pudo saber con qué cuenta has entrado "
        f"({reason}): se muestra, pero no se guarda nada"
    )


def truncation_note(result: Result) -> str | None:
    """What to tell the person when a list stopped at its ceiling (never silently)."""

    if not result.truncated:
        return None
    return (
        f"Moodle entrega como mucho {EVENT_LIMIT} tareas a la vez y hay más: "
        "acota con --dias para verlas todas"
    )


def fetch_now(keys: list[str], *, quiet: bool = False) -> dict[str, Result]:
    """Fetch ``keys`` concurrently with one Campus session and store what succeeds."""

    import asyncio

    def fetch(wanted: list[str]) -> dict[str, Result]:
        slow = any(source(key).slow and store.read(key) is None for key in wanted)
        labels = ", ".join(dict.fromkeys(source(key).label for key in wanted))
        spinner = None if quiet else Spinner(labels, slow=slow)
        if spinner:
            spinner.start()
        try:
            return asyncio.run(_fetch_all(wanted))
        finally:
            if spinner:
                spinner.stop()

    results = fetch(keys)
    expired = [key for key, result in results.items() if result.login_needed]
    if expired and not os.environ.get("CAMPUS_NO_LOGIN"):
        # No session, or it expired: get in (silently if the login browser remembers
        # you, else a window when someone is here) and ask again.
        from . import auth

        here = not quiet and sys.stdin.isatty() and sys.stderr.isatty()
        if auth.ensure(interactive=here):
            results.update(fetch(expired))
    return results


async def _fetch_all(keys: list[str], service: Any = None) -> dict[str, Result]:
    import asyncio

    from campus_usc_core.academic_profile import AcademicProfileError
    from campus_usc_core.campus import AuthenticationRequired, CampusError
    from campus_usc_core.service import UscService

    from .text import scrub

    # `service` is injectable so the tests can interleave a logout or an account switch
    # between the request and the answer, which is exactly the case that must not leak.
    service = service if service is not None else UscService()

    async def one(key: str, *, operation: Any, identity: str | None) -> Result:
        name, param = split(key)
        try:
            data = await SOURCES[name].fetch(service, param)
        except AuthenticationRequired:
            return Result(key, error="La sesión del Campus Virtual caducó.", login_needed=True)
        except (CampusError, AcademicProfileError, ValueError) as exc:
            return Result(key, error=str(exc))
        except Exception as exc:  # noqa: BLE001 - one broken block must not sink the screen
            return Result(key, error=f"{type(exc).__name__}: {exc}")
        data = scrub(data)  # text from the Campus can never drive the terminal
        # Only stored if the account, the credential and the session are still the ones this
        # fetch started with (see `store.publish`): a logout or a switch in between makes the
        # answer worthless for the cache, and it is shown without being kept.
        persisted = store.publish(operation, key, data)
        return Result(key, data, 0.0, persisted=persisted, identity=identity)

    # Warm the session (sesskey, user id) once: it is cached per process, so the
    # concurrent calls below share it instead of each loading the preferences page.
    warmup = getattr(service._campus(), "_session_context", None)  # noqa: SLF001
    if warmup is not None:
        # Errors here are reported by each fetch below.
        with contextlib.suppress(Exception):
            await warmup()
    # Whose answers these are: learned *before* storing anything. If it cannot be told, the
    # screen still shows what the Campus said but **nothing is stored** — guessing would put
    # somebody's grades in the next account's folder. The reason travels with the result so
    # the footer and the `--json` metadata can say it instead of hiding it.
    identity_error: str | None = None
    try:
        user_id = int(await service.account_identity())
    except AuthenticationRequired:
        user_id = 0  # each fetch below reports the login problem
    except Exception as exc:  # noqa: BLE001 - reported, never swallowed
        user_id = 0
        identity_error = f"{type(exc).__name__}: {exc}"
    if user_id > 0:
        store.learn_identity(user_id)
        operation = store.operation()
    else:
        operation = None
        identity_error = identity_error or "el Campus no dijo con qué cuenta se ha entrado"
    calls = [one(key, operation=operation, identity=identity_error) for key in keys]
    done = await asyncio.gather(*calls)
    return {result.key: result for result in done}


def refresh_in_background(keys: list[str]) -> bool:
    """Start a detached ``python -m campus_usc --refrescar`` for keys nobody refreshes."""

    if os.environ.get("MCP_USC_NO_BACKGROUND"):
        return False
    import subprocess

    claimed = [key for key in keys if store.claim_refresh(key)]
    if not claimed:
        return True  # someone else is already on it
    command = [sys.executable, "-m", "campus_usc", "--refrescar", *claimed]
    options: dict[str, Any] = {
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.DEVNULL,
        "stderr": subprocess.DEVNULL,
        "close_fds": True,
    }
    if os.name == "nt":
        options["creationflags"] = 0x00000008 | 0x00000200  # DETACHED | NEW_PROCESS_GROUP
    else:
        options["start_new_session"] = True
    try:
        subprocess.Popen(command, **options)  # noqa: S603 - our own module, fixed args
    except OSError:
        for key in claimed:
            store.release_refresh(key)
        return False
    return True


def refresh_main(keys: list[str]) -> int:
    """Body of the background refresher."""

    from . import modulos

    modulos.loaded()  # installed modules register their data sources
    try:
        fetch_now([key for key in keys if split(key)[0] in SOURCES], quiet=True)
    finally:
        for key in keys:
            store.release_refresh(key)
    return 0


# --- metadata (the uniform `meta` of every `--json` answer) --------------------------


def metadata(results: dict[str, Result], *, strict: bool = False) -> dict[str, Any]:
    """How each answer was obtained: age, staleness, errors, and whether it is complete.

    It is the same object for every command, so a program reading ``campus --json``
    never has to guess: ``meta.ok``, ``meta.strict`` and one entry per source key.
    """

    sources: dict[str, Any] = {}
    for key, result in results.items():
        spec = SOURCES.get(split(key)[0])
        sources[key] = {
            "ok": result.ok,
            "age_seconds": None if result.age is None else round(float(result.age), 1),
            "stale": bool(spec and result.age is not None and result.age >= spec.ttl),
            "refreshing": result.refreshing,
            "truncated": result.truncated,
            "login_needed": result.login_needed,
            "persisted": result.persisted,
            "error": result.error,
        }
    identity_error = next((result.identity for result in results.values() if result.identity), None)
    return {
        "ok": all(entry["ok"] for entry in sources.values()),
        "strict": strict,
        "generated_at": datetime.now().astimezone().isoformat(timespec="seconds"),
        "error": None,  # a command-level failure; per-source ones live in `sources`
        "identity_error": identity_error,
        "sources": sources,
    }


def write_metadata(
    *, ok: bool, strict: bool, extra: dict[str, Any] | None = None
) -> dict[str, Any]:
    """The same shape for the commands that answer with the result of a write."""

    return {
        "ok": ok,
        "strict": strict,
        "generated_at": datetime.now().astimezone().isoformat(timespec="seconds"),
        "error": None,
        "identity_error": None,  # the same keys as `metadata`: one contract, two shapes
        "sources": {},
        **(extra or {}),
    }


# --- spinner ----------------------------------------------------------------------


class Spinner:
    """A small braille spinner on stderr while the Campus answers (TTY only)."""

    FRAMES = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"

    def __init__(self, label: str, *, slow: bool = False) -> None:
        import threading

        self.label = label
        self.slow = slow
        self._stop = threading.Event()
        self._thread: Any = None
        self._started = 0.0

    def start(self) -> None:
        if not sys.stderr.isatty():
            return
        self._started = time.monotonic()
        import threading

        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()

    def _run(self) -> None:
        from .style import BLUE, GRAY, paint

        index = 0
        while not self._stop.wait(0.08):
            elapsed = time.monotonic() - self._started
            hint = ""
            if self.slow and elapsed > 3:
                hint = "  la primera vez lee los planes de estudio de la USC; luego es instantáneo"
            frame = paint(self.FRAMES[index % len(self.FRAMES)], BLUE, bold=True)
            text = f"\r{frame} Consultando el Campus Virtual · {self.label} {elapsed:4.1f}s"
            sys.stderr.write(text + paint(hint, GRAY) + "\x1b[K")
            sys.stderr.flush()
            index += 1

    def stop(self) -> None:
        if self._thread is None:
            return
        self._stop.set()
        self._thread.join()
        sys.stderr.write("\r\x1b[K")
        sys.stderr.flush()


def describe_age(age: float | None) -> str:
    if age is None:
        return "sin datos"
    if age < 45:
        return "ahora mismo"
    minutes = age / 60
    if minutes < 60:
        return f"hace {round(minutes)} min"
    hours = minutes / 60
    if hours < 36:
        return f"hace {round(hours)} h"
    return f"hace {round(hours / 24)} días"


def today_iso() -> str:
    return datetime.now().date().isoformat()
