"""Two students, two tokens, and no way to reach across.

This is the test file the whole prototype exists for. It checks the HTTP surface (a course id
that belongs to the other student is "not found", with no hint that it exists), the cache (a hit
is namespaced by principal, so a warm cache cannot answer for somebody else) and the verifier
(a token whose subject is not a principal here is refused).
"""

from __future__ import annotations

from campus_usc_remote.config import READ_SCOPE
from campus_usc_remote.contract import Principal
from campus_usc_remote.isolation import PrincipalCache

from .conftest import ALFA, BETA, call_tool, tokens_for


async def test_each_principal_sees_only_their_courses(client) -> None:
    alfa = await tokens_for(client, subject=ALFA)
    beta = await tokens_for(client, subject=BETA)

    alfa_body = (await call_tool(client, alfa["access_token"], "cursos")).json()
    beta_body = (await call_tool(client, beta["access_token"], "cursos")).json()

    assert alfa_body["result"]["principal"] == ALFA
    assert beta_body["result"]["principal"] == BETA
    assert {course["id"] for course in alfa_body["result"]["courses"]} == {9101, 9102}
    assert {course["id"] for course in beta_body["result"]["courses"]} == {9201}
    assert not {course["short_name"] for course in alfa_body["result"]["courses"]} & {
        course["short_name"] for course in beta_body["result"]["courses"]
    }


async def test_asking_for_the_other_students_course_is_not_found(client) -> None:
    alfa = await tokens_for(client, subject=ALFA)
    response = await call_tool(client, alfa["access_token"], "contenido", {"course_id": 9201})
    assert response.status_code == 404
    # The answer must not confirm that 9201 exists, nor name it.
    assert "Beta" not in response.text
    assert "Ficticia Beta" not in response.text


async def test_a_warm_cache_does_not_answer_for_another_principal(client) -> None:
    alfa = await tokens_for(client, subject=ALFA)
    beta = await tokens_for(client, subject=BETA)

    first = (await call_tool(client, alfa["access_token"], "novedades")).json()
    second = (await call_tool(client, alfa["access_token"], "novedades")).json()
    third = (await call_tool(client, beta["access_token"], "novedades")).json()

    assert first["result"]["cached"] is False
    assert second["result"]["cached"] is True
    # Same principal, same answer: the cache returns exactly what was computed for Alfa.
    assert first["result"]["events"] == second["result"]["events"]
    assert first["result"]["principal"] == second["result"]["principal"] == ALFA
    # Beta's call must be a miss with Beta's data, not Alfa's cached answer.
    assert third["result"]["cached"] is False
    assert third["result"]["principal"] == BETA
    assert third["result"]["events"] != first["result"]["events"]


async def test_a_token_for_an_unknown_principal_is_refused(client, store) -> None:
    pair = store.issue_tokens(
        client_id="cliente_ajeno",
        subject="prc_intruso",
        scopes=(READ_SCOPE,),
        resource="http://127.0.0.1:9080/v1",
        access_ttl=900,
        refresh_ttl=3_600,
    )
    response = await call_tool(client, pair.access_token, "cursos")
    assert response.status_code == 401


async def test_cache_entries_are_namespaced_per_principal() -> None:
    cache = PrincipalCache()
    alfa = Principal(ALFA, "Alfa")
    beta = Principal(BETA, "Beta")
    audience = "http://127.0.0.1:9080/v1"

    cache.put(alfa, audience, "cursos:abc", ["alfa"])
    assert cache.get(alfa, audience, "cursos:abc") == ["alfa"]
    assert cache.get(beta, audience, "cursos:abc") is None
    assert cache.get(alfa, "http://127.0.0.1:9080/otra", "cursos:abc") is None

    cache.put(beta, audience, "cursos:abc", ["beta"])
    assert cache.get(alfa, audience, "cursos:abc") == ["alfa"]
    assert cache.get(beta, audience, "cursos:abc") == ["beta"]


async def test_invalidating_one_principal_leaves_the_other_alone() -> None:
    cache = PrincipalCache()
    alfa = Principal(ALFA, "Alfa")
    beta = Principal(BETA, "Beta")
    audience = "http://127.0.0.1:9080/v1"

    cache.put(alfa, audience, "k", 1)
    cache.put(beta, audience, "k", 2)
    assert cache.invalidate(alfa) == 1
    assert cache.get(alfa, audience, "k") is None
    assert cache.get(beta, audience, "k") == 2


async def test_cache_entries_expire_on_their_own(clock) -> None:
    cache = PrincipalCache(ttl=30.0, clock=clock)
    alfa = Principal(ALFA, "Alfa")
    audience = "http://127.0.0.1:9080/v1"
    cache.put(alfa, audience, "k", "valor")
    clock.advance(31)
    assert cache.get(alfa, audience, "k") is None
