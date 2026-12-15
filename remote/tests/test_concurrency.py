"""Concurrency: interleaved requests, and two clients racing for the same grant.

``asyncio.gather`` here is not decoration. On one process, the interesting failure is not a data
race inside a dictionary — it is a request for Alfa picking up the principal variable left by
Beta's request, or a code being exchanged twice with both exchanges succeeding. Both are
asserted below.
"""

from __future__ import annotations

import asyncio

from .conftest import (
    ALFA,
    BETA,
    call_tool,
    consent,
    exchange,
    pkce,
    query_of,
    refresh,
    register,
    start_authorization,
    tokens_for,
)

_ALFA_COURSES = {9101, 9102}
_BETA_COURSES = {9201}


async def test_interleaved_requests_keep_their_principal(client) -> None:
    alfa = await tokens_for(client, subject=ALFA)
    beta = await tokens_for(client, subject=BETA)
    plan = [(ALFA, alfa["access_token"])] * 12 + [(BETA, beta["access_token"])] * 12

    responses = await asyncio.gather(*(call_tool(client, token, "cursos") for _, token in plan))

    for (expected_principal, _), response in zip(plan, responses, strict=True):
        assert response.status_code == 200, response.text
        body = response.json()
        assert body["result"]["principal"] == expected_principal
        course_ids = {course["id"] for course in body["result"]["courses"]}
        expected = _ALFA_COURSES if expected_principal == ALFA else _BETA_COURSES
        assert course_ids == expected


async def test_the_same_code_cannot_be_redeemed_twice_at_once(client) -> None:
    registered = await register(client)
    verifier, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    code = query_of(await consent(client, request_id))["code"]

    first, second = await asyncio.gather(
        exchange(client, registered["client_id"], code, verifier),
        exchange(client, registered["client_id"], code, verifier),
    )
    assert sorted([first.status_code, second.status_code]) == [200, 400]


async def test_two_refreshes_racing_leave_nobody_with_a_live_family(client) -> None:
    tokens = await tokens_for(client)
    client_id = tokens["client"]["client_id"]

    first, second = await asyncio.gather(
        refresh(client, client_id, tokens["refresh_token"]),
        refresh(client, client_id, tokens["refresh_token"]),
    )
    statuses = sorted([first.status_code, second.status_code])
    assert statuses == [200, 400]

    # Whichever won, the reuse is treated as theft: the family is dead, including its access
    # token. A client that retries with a stale refresh token must log in again, not keep going.
    winner = first if first.status_code == 200 else second
    assert (await call_tool(client, winner.json()["access_token"], "cursos")).status_code == 401


async def test_many_parallel_authorizations_stay_separate(client) -> None:
    async def authorize_for(subject: str) -> str:
        return (await tokens_for(client, subject=subject))["access_token"]

    tokens = await asyncio.gather(
        *(authorize_for(ALFA if index % 2 else BETA) for index in range(10))
    )
    responses = await asyncio.gather(*(call_tool(client, token, "whoami") for token in tokens))
    for index, response in enumerate(responses):
        expected = ALFA if index % 2 else BETA
        assert response.json()["result"]["principal"] == expected


async def test_parallel_cache_fills_do_not_mix_answers(client) -> None:
    alfa = await tokens_for(client, subject=ALFA)
    beta = await tokens_for(client, subject=BETA)
    calls = []
    for _ in range(6):
        calls.append(call_tool(client, alfa["access_token"], "novedades"))
        calls.append(call_tool(client, beta["access_token"], "novedades"))
    responses = await asyncio.gather(*calls)
    for index, response in enumerate(responses):
        body = response.json()
        expected = ALFA if index % 2 == 0 else BETA
        assert body["result"]["principal"] == expected
        assert {event["course_id"] for event in body["result"]["events"]} <= (
            _ALFA_COURSES if expected == ALFA else _BETA_COURSES
        )
