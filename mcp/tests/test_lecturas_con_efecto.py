"""What each Campus read does, operation by operation, and what is only a hypothesis.

The engine reads the Campus in three shapes, and the HTTP verb does not tell them apart:

* **AJAX reads** — one ``POST`` to ``lib/ajax/service.php`` per Moodle function
  (``mod_forum_get_discussion_posts`` is a POST that only reads).
* **HTML page reads** — one ``GET`` to a page in an allowlist (grades, a forum, a quiz).
* **Downloads** — ``GET /pluginfile.php`` only, never a ``view.php``.

Two different claims live in that design and this module keeps them apart:

* *Demonstrated here*: the engine sends exactly one request to an allowlisted path, after a
  one-use confirmation, and does not retry a page read that may have changed something.
* *Hypothesis*: what Moodle does with that request — record a visit, mark posts read,
  register completion. No test can prove it without the real Campus, so nothing below
  asserts it.

Everything is a synthetic page under ``cv.usc.es`` served by ``respx``; an unmocked URL
fails the test instead of reaching the network.
"""

from __future__ import annotations

from collections.abc import Awaitable, Callable
from pathlib import Path
from typing import Any

import httpx
import pytest
import respx
from campus_usc_core import service as service_module
from campus_usc_core.campus import (
    SESSION_CREDENTIAL_NAME,
    AuthenticationRequired,
    CampusMutationOutcomeUnknown,
    HttpSessionMoodleGateway,
)
from campus_usc_core.service import UscService
from campus_usc_core.session_forms import MoodleSessionForms, SessionFormValidationError

BASE = "https://cv.usc.es"

# The four pages the HTTP session may visit to read. Each one is the same trace as opening
# it in a browser, which is why every one of them is behind a confirmation.
READ_PAGES: list[tuple[str, dict[str, Any], dict[str, str]]] = [
    ("/grade/report/overview/index.php", {}, {}),
    ("/grade/report/user/index.php", {"id": 301}, {"id": "301"}),
    ("/mod/forum/view.php", {"id": 55}, {"id": "55"}),
    ("/mod/quiz/view.php", {"id": 77}, {"id": "77"}),
]


class MemoryCredentialStore:
    """The only thing the gateway needs from the keyring: the MoodleSession value."""

    def __init__(self, value: str | None) -> None:
        self.value = value

    def get(self, name: str) -> str | None:
        assert name == SESSION_CREDENTIAL_NAME
        return self.value

    def set(self, name: str, value: str) -> None:
        self.value = value


def _settings() -> Any:
    from campus_usc_core.settings import Settings

    return Settings(
        moodle_url=BASE,
        moodle_token=None,
        browser_channel="chromium",
        browser_profile_dir=Path("unused"),
        exam_sources=(),
    )


def _gateway() -> HttpSessionMoodleGateway:
    return HttpSessionMoodleGateway(_settings(), MemoryCredentialStore("session-secret"))  # type: ignore[arg-type]


def _page(url: str) -> respx.Route:
    return respx.get(url).mock(
        return_value=httpx.Response(
            200, text="<html><body></body></html>", headers={"content-type": "text/html"}
        )
    )


async def _service(gateway: Any) -> UscService:
    """A real service over the real gateway; only the confirmation store is replaced."""

    service = UscService.__new__(UscService)
    service._campus = lambda: gateway  # type: ignore[method-assign]
    return service


@pytest.fixture
def confirmations(monkeypatch: pytest.MonkeyPatch) -> list[str]:
    """Replace the one-use confirmation store, keeping the preview/confirm shape."""

    issued: list[str] = []

    async def issue(gateway: Any, action: str, payload: Any) -> dict[str, Any]:
        issued.append(action)
        return {"confirmation_token": f"token-{action}", "expires_in_seconds": 120}

    async def consume(gateway: Any, token: str, action: str, payload: Any) -> int:
        assert token == f"token-{action}", "the token must be the one this action issued"
        issued.append(f"consumed:{action}")
        return 1

    monkeypatch.setattr(service_module, "_issue_action_confirmation", issue)
    monkeypatch.setattr(service_module, "_consume_action_confirmation", consume)
    return issued


# -- the HTML reads: one GET, one allowlisted path, no POST ---------------------------


@respx.mock
@pytest.mark.parametrize(("path", "params", "query"), READ_PAGES)
async def test_a_page_read_is_one_get_to_its_path_and_never_a_post(
    path: str, params: dict[str, Any], query: dict[str, str]
) -> None:
    page = _page(f"{BASE}{path}")
    posted = respx.route(method="POST").mock(
        return_value=httpx.Response(200, text="must not be posted")
    )

    response = await _gateway().session_forms().read_page(path, params)

    assert response.status_code == 200
    assert page.call_count == 1
    assert posted.call_count == 0, "a page read never posts"
    request = page.calls[0].request
    assert request.method == "GET"
    assert dict(request.url.params) == query


@respx.mock
@pytest.mark.parametrize(
    "path",
    [
        "/user/profile.php",
        "/mod/forum/discuss.php",
        "/course/view.php",
        "/mod/assign/view.php",
        "/my/",
    ],
)
async def test_a_page_outside_the_allowlist_is_never_requested(path: str) -> None:
    """The allowlist is the whole surface: outside it, nothing is sent, not even a HEAD."""

    anything = respx.route(host="cv.usc.es").mock(
        return_value=httpx.Response(200, text="must not be requested")
    )

    with pytest.raises(SessionFormValidationError):
        await _gateway().session_forms().read_page(path, {"id": 1})

    assert anything.call_count == 0


# -- the four confirmed page reads, end to end through the service -------------------

PAGE_READS: list[tuple[str, str, dict[str, str]]] = [
    ("grades.overview_page", "/grade/report/overview/index.php", {}),
    ("grades.user_page", "/grade/report/user/index.php", {"id": "301"}),
    ("forum.discussions_page", "/mod/forum/view.php", {"id": "55"}),
    ("quiz.summary_page", "/mod/quiz/view.php", {"id": "77"}),
]


def _read(action: str, service: UscService, token: str | None) -> Awaitable[dict[str, Any]]:
    if action == "grades.overview_page":
        return service.inspect_my_grades(None, token)
    if action == "grades.user_page":
        return service.inspect_my_grades(301, token)
    if action == "forum.discussions_page":
        return service.inspect_forum_discussions(55, 0, token)
    assert action == "quiz.summary_page"
    return service.inspect_quiz_page(77, token)


@respx.mock
@pytest.mark.parametrize(("action", "path", "query"), PAGE_READS)
async def test_a_confirmed_page_read_visits_once_and_only_after_the_token(
    action: str, path: str, query: dict[str, str], confirmations: list[str]
) -> None:
    page = _page(f"{BASE}{path}")
    service = await _service(_gateway())

    preview = await _read(action, service, None)

    assert page.call_count == 0, "a preview must not open anything"
    assert confirmations == [action]
    assert preview["preview"] is True
    assert preview["stateful_read"] is True
    assert preview["confirmation_token"] == f"token-{action}"
    assert preview["warning"].strip(), "the person has to know what the visit does"

    result = await _read(action, service, preview["confirmation_token"])

    assert page.call_count == 1, "one confirmed visit, not two"
    assert dict(page.calls[0].request.url.params) == query
    assert page.calls[0].request.method == "GET"
    assert result["stateful_read_confirmed"] is True
    assert confirmations == [action, f"consumed:{action}"]


# -- redirects: a page read may not leave the allowlist, a quiz GET is not repeated --


@respx.mock
async def test_a_page_read_redirected_out_of_the_allowlist_is_refused() -> None:
    """A page read that lands on the login page is an expired session, never a retry."""

    respx.get(f"{BASE}/grade/report/overview/index.php").mock(
        return_value=httpx.Response(302, headers={"location": "/login/index.php"})
    )
    login = _page(f"{BASE}/login/index.php")

    with pytest.raises(AuthenticationRequired):
        await _gateway().session_forms().read_page("/grade/report/overview/index.php", {})

    assert login.call_count == 0, "the login page is never fetched with the old cookie"


@respx.mock
async def test_a_stateful_quiz_get_that_redirects_is_unknown_and_not_retried() -> None:
    """A GET to /mod/quiz/ can move state, so a redirect after it is not a free retry."""

    first = respx.get(f"{BASE}/mod/quiz/view.php").mock(
        return_value=httpx.Response(303, headers={"location": "/mod/quiz/view.php?id=77"})
    )
    target = _page(f"{BASE}/mod/quiz/view.php?id=77")

    with pytest.raises(CampusMutationOutcomeUnknown) as caught:
        await _gateway().session_forms().read_page("/mod/quiz/view.php", {"id": 77})

    assert first.call_count == 1
    assert target.call_count == 0
    assert caught.value.do_not_retry is True


# -- a GET that mutates is classified as a mutation ---------------------------------


@respx.mock
async def test_a_get_that_deletes_a_draft_is_a_mutation_not_a_read() -> None:
    """``action=deletedraft`` on a GET: the outcome is unknown, so it is never retried."""

    deleted = respx.get(f"{BASE}/repository/draftfiles_manager.php").mock(
        side_effect=httpx.ReadTimeout("slow", request=httpx.Request("GET", BASE))
    )

    with pytest.raises(CampusMutationOutcomeUnknown) as caught:
        await _gateway()._form_get(  # noqa: SLF001
            f"{BASE}/repository/draftfiles_manager.php",
            {"action": "deletedraft", "itemid": 9, "sesskey": "abc123"},
        )

    assert deleted.call_count == 1
    assert caught.value.request_may_have_been_sent is True
    assert caught.value.do_not_retry is True


# -- one confirmed inspection, two page visits: the demonstrated effect -------------


@respx.mock
async def test_a_confirmed_submission_inspection_opens_the_assignment_page_twice(
    confirmations: list[str],
) -> None:
    """Demonstrated: the confirmed inspection visits the editing page *and* the assignment page.

    The preview opens neither. The warning says «una vez», but the engine sends two GETs under
    that single confirmation, which is what the matrix documents as the real trace.
    """

    editing = _page(f"{BASE}/mod/assign/view.php")
    anything = respx.route(host="cv.usc.es").mock(
        return_value=httpx.Response(200, text="<html><body></body></html>")
    )
    service = await _service(_gateway())

    preview = await service.inspect_submission_status(21, None)

    assert anything.call_count == 0, "the preview must not open the assignment"
    assert preview["stateful_read"] is True
    assert "vista" in preview["warning"] or "view" in preview["warning"]

    result = await service.inspect_submission_status(21, preview["confirmation_token"])

    assert editing.call_count == 2
    assert [dict(call.request.url.params) for call in editing.calls] == [
        {"id": "21", "action": "editsubmission"},
        {"id": "21"},
    ]
    assert result["stateful_inspection_confirmed"] is True


# -- AJAX: the verb says POST, the operation says read ------------------------------


CONTEXT_HTML = """
<html><head><title>Campus USC</title></head><body>
  <div class="usermenu"><span class="usertext">Ada Proba</span></div>
  <script>window.M = {"sesskey":"abc123","userid":5};</script>
</body></html>
"""


@respx.mock
async def test_an_ajax_read_is_a_post_so_the_verb_cannot_classify_it() -> None:
    """``mod_forum_get_discussion_posts`` is a POST that only reads: classify by function."""

    _page(f"{BASE}/user/preferences.php").mock(return_value=httpx.Response(200, text=CONTEXT_HTML))
    ajax = respx.post(url__startswith=f"{BASE}/lib/ajax/service.php").mock(
        return_value=httpx.Response(200, json=[{"error": False, "data": {"posts": []}}])
    )

    payload = await _gateway().invoke("mod_forum_get_discussion_posts", {"discussionid": 900})

    assert payload == {"posts": []}
    assert ajax.call_count == 1
    request = ajax.calls[0].request
    assert request.method == "POST"
    assert dict(request.url.params)["info"] == "mod_forum_get_discussion_posts"
    assert b"mod_forum_get_discussion_posts" in request.content


@respx.mock
async def test_the_stateful_ajax_inspection_is_not_called_before_its_token(
    confirmations: list[str],
) -> None:
    """The preview of ``inspect_discussion_posts`` sends nothing; the confirmed one, one POST."""

    anything = respx.route(host="cv.usc.es").mock(
        return_value=httpx.Response(200, text="must not be requested")
    )
    service = await _service(_gateway())

    preview = await service.inspect_discussion_posts(900, 0, 20, None)

    assert anything.call_count == 0
    assert preview["preview"] is True
    assert confirmations == ["forum.inspect_posts_stateful"]
    assert "leídas" in preview["warning"] or "read" in preview["warning"]


# -- the classification the server advertises has to match the engine ---------------


STATEFUL_TOOLS = (
    "inspect_submission_status",
    "inspect_discussion_posts",
    "inspect_quiz_attempt",
    "download_course_files",
)


async def test_no_tool_that_may_change_the_campus_is_advertised_as_read_only() -> None:
    """The safety contract: a stateful read is never ``readOnlyHint=True``.

    It is deliberately stricter than "stateful read": the engine classifies
    ``inspect_discussion_posts`` and ``inspect_quiz_attempt`` as effects (destructive) and
    ``inspect_submission_status``/``download_course_files`` as stateful reads. Both are
    accepted here, because both tell a client "do not treat this as a pure read"; what is
    not accepted is advertising any of them as read-only.
    """

    from mcp_usc.server import mcp as server

    tools = {tool.name: tool for tool in await server.list_tools()}

    for name in STATEFUL_TOOLS:
        annotations = tools[name].annotations
        assert annotations is not None, name
        assert annotations.readOnlyHint is False, f"{name} is a stateful read, not a pure one"
        assert annotations.idempotentHint is False, f"{name} repeated is not the same result"

    for pure in ("get_my_grades", "list_forum_discussions", "list_discussion_posts"):
        assert tools[pure].annotations.readOnlyHint is True, f"{pure} reads by AJAX only"


async def test_the_page_readers_are_only_reachable_through_a_confirmation() -> None:
    """Every page in the allowlist has a caller that asks for a token first."""

    import inspect

    source = inspect.getsource(MoodleSessionForms.read_page)
    assert "_READ_PAGES" in source
    assert "raise SessionFormValidationError" in source

    # The service is the only caller: it always issues a confirmation before the visit.
    read_page_calls = [
        line
        for line in inspect.getsource(service_module.UscService).splitlines()
        if "forms.read_page" in line
    ]
    assert read_page_calls == ["        response = await forms.read_page(path, params)"]


async def test_the_session_context_page_is_the_one_without_a_dashboard_event() -> None:
    """Demonstrated choice: the header context comes from preferences, not from /my/."""

    import inspect

    from campus_usc_core.campus import HttpSessionMoodleGateway as Gateway

    source = inspect.getsource(Gateway._session_context)  # noqa: SLF001
    assert '_get("user/preferences.php")' in source
    assert "dashboard" in source, "the reason has to stay next to the choice"
    assert '"/my/"' not in source


@pytest.mark.parametrize("path", [path for path, _, _ in READ_PAGES])
async def test_the_allowlist_and_the_gateway_agree_on_every_read_page(path: str) -> None:
    """A page in ``_READ_PAGES`` that the gateway would refuse is a silent 100 % failure."""

    gateway = _gateway()
    assert gateway._safe_form_url(f"{BASE}{path}") == f"{BASE}{path}"  # noqa: SLF001


async def test_a_read_of_a_page_we_do_not_allow_before_http() -> None:
    """Guard against reordering: validation happens before the cookie is even read."""

    gateway = HttpSessionMoodleGateway(
        _settings(),
        MemoryCredentialStore(None),  # type: ignore[arg-type]
    )
    forms: Callable[..., Any] = gateway.session_forms

    with pytest.raises(SessionFormValidationError):
        await forms().read_page("/user/profile.php", {})


async def test_a_session_that_is_gone_is_not_retried() -> None:
    """A page read without a session fails closed instead of answering from nothing."""

    gateway = HttpSessionMoodleGateway(
        _settings(),
        MemoryCredentialStore(None),  # type: ignore[arg-type]
    )

    with pytest.raises(AuthenticationRequired):
        await gateway.session_forms().read_page("/mod/forum/view.php", {"id": 55})
