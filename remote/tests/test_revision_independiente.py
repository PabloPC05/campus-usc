"""Independent sixth review of the remote surface at 73e459e: negative tests, no real data.

This file is not a continuation of the package's own suite and does not assume its conclusions.
Every test below was written against the *claims* the code makes in prose (module docstrings,
`REMOTO.md`, the README) and against the audit brief, from the outside: synthetic principals
only, no network, no Campus account, real writes disabled.

What it covers, as a matrix of refusals rather than of happy paths:

* the transport — unauthenticated shapes, oversized body, scope-gated catalogue;
* identity — a token answers for its own principal and no other, and a synthetic identity never
  reaches a real engine (asserted at run time, not by reading source);
* OAuth — unregistered redirect URI, S256-only PKCE, required audience, single-use codes,
  refresh replay killing the family;
* revocation — immediate for tokens, and complete for the codes that would mint new ones;
* writes — approval by a separate authenticated person, CSRF, ticket and idempotency replay with
  another attachment set, and the difference between a *certain* refusal and an *uncertain*
  outcome;
* limits, redaction and durable state — nothing credential-shaped in the logs, nothing payload-
  shaped in the trail, and a revocation that survives a restart and a second process.

The three tests marked `DEFECTO` fail on 73e459e and pass on the corrected branch; they are the
reproduced findings of this review. Everything else passes on both and is the evidence that the
claims which do hold, hold.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from typing import Any

import httpx
import pytest

from campus_usc_remote.app import create_app
from campus_usc_remote.approvals import ApprovalRegistry, PreviewRegistry
from campus_usc_remote.audit import AuditTrail
from campus_usc_remote.config import READ_SCOPE, WRITE_SCOPE
from campus_usc_remote.contract import Principal
from campus_usc_remote.inventory import Conflict
from campus_usc_remote.isolation import PrincipalRegistry
from campus_usc_remote.logs import install as install_log_filter
from campus_usc_remote.provider import SimulatedWrites
from campus_usc_remote.simulated import SimulatedReadProvider
from campus_usc_remote.state import InMemoryStateStore, SqliteStateStore
from campus_usc_remote.store import AuthStore
from campus_usc_remote.tickets import TicketAuthority
from campus_usc_remote.writes import IDEMPOTENCY, WriteService, grants_from_config

from .conftest import (
    ALFA,
    BETA,
    ISSUER,
    RESOURCE,
    SESSION_COOKIE_NAME,
    TICKET_SECRET,
    approve,
    call_tool,
    default_principal_map,
    execute,
    human_login,
    list_tools,
    passphrase_for,
    preview,
    subject_of,
    tokens_for,
    try_login,
)

THREAD = "course:9101/forum:5001"
POST = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta de prueba, sin datos reales."}
BETA_THREAD = "course:9201/forum:5002"
BETA_POST = {"course_id": 9201, "forum_id": 5002, "text": "Otra respuesta ficticia."}
_ENGINE_MODULES = (
    "campus_usc_core.session_auth",
    "campus_usc_core.service",
    "campus_usc_core.campus",
    "campus_usc_core.campus_pages",
    "campus_usc_core.credentials",
)


class _Clock:
    """A clock this file owns, so no assertion depends on wall time."""

    def __init__(self, start: float = 1_800_000_000.0) -> None:
        self.now = start

    def __call__(self) -> float:
        return self.now

    def advance(self, seconds: float) -> None:
        self.now += seconds


# ---------------------------------------------------------------------------------------------
# The transport: what it refuses before any protocol message
# ---------------------------------------------------------------------------------------------


async def test_every_unauthenticated_shape_is_refused_at_the_transport(client) -> None:
    """No token, a fabricated one, a browser cookie, a Campus credential: four different noes."""

    body = {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
    accept = {"accept": "application/json, text/event-stream"}

    for token in ("", "ars_inventado_que_no_existe", "Bearer", "x" * 200):
        response = await client.post(
            "/mcp",
            json=body,
            headers={**accept, **(token and {"authorization": f"Bearer {token}"} or {})},
        )
        assert response.status_code == 401, (token, response.status_code)
        assert "ars_inventado" not in response.text

    # A cookie is not a token. The MCP surface says so instead of silently not authorising.
    cookie_only = await client.post(
        "/mcp", json=body, headers={**accept, "cookie": f"{SESSION_COOKIE_NAME}=loquesea"}
    )
    assert cookie_only.status_code == 401
    assert "invalid_token" in cookie_only.text

    # And a Campus credential does not even get a protocol answer: it is refused by name.
    for header in ("x-usc-moodle-session", "x-usc-moodle-token"):
        leaked = await client.post("/mcp", json=body, headers={**accept, header: "abc"})
        assert leaked.status_code == 400
        assert "credential_header_not_accepted" in leaked.text
        assert "abc" not in leaked.text


async def test_an_oversized_body_is_refused_by_the_transport_before_the_protocol(client) -> None:
    """The MCP transport declares a ceiling; a JSON body past it is a refusal, not a parse."""

    token = (await tokens_for(client))["access_token"]
    huge = json.dumps(
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "whoami", "arguments": {"padding": "x" * (2 * 1024 * 1024)}},
        }
    )
    async with _lifespan(client.app):
        response = await client.post(
            "/mcp",
            content=huge.encode(),
            headers={
                "authorization": f"Bearer {token}",
                "content-type": "application/json",
                "accept": "application/json, text/event-stream",
            },
        )
    assert response.status_code == 413, response.text


async def test_a_read_only_token_neither_sees_nor_calls_the_write_tools(client) -> None:
    """Scope is checked twice: in the catalogue the token is shown, and in the dispatch."""

    token = (await tokens_for(client))["access_token"]
    shown = await list_tools(client, token)
    assert "preview_escritura" not in shown
    assert "escribir" not in shown
    assert "whoami" in shown

    reply = await call_tool(client, token, "escribir", {"action": "foro.responder"})
    assert reply.status_code == 403
    assert reply.error == "insufficient_scope"


# ---------------------------------------------------------------------------------------------
# Identity: one token, one principal, no crossing and no engine
# ---------------------------------------------------------------------------------------------


async def test_identical_arguments_answer_for_the_right_principal_each_time(client) -> None:
    """The cache key is namespaced by principal + audience: same tool, same args, two students."""

    alfa = (await tokens_for(client, subject=ALFA))["access_token"]
    beta = (await tokens_for(client, subject=BETA))["access_token"]

    # Twice each, so the second call is served from the cache of the first.
    for _ in range(2):
        alpha_courses = await call_tool(client, alfa, "cursos")
        beta_courses = await call_tool(client, beta, "cursos")
        assert alpha_courses.status_code == 200 and beta_courses.status_code == 200
        assert alpha_courses.body["principal"] == ALFA
        assert beta_courses.body["principal"] == BETA
        assert alpha_courses.body["courses"] != beta_courses.body["courses"]

    # And a course id that belongs to Beta does not resolve for Alfa, cache or no cache.
    crossed = await call_tool(client, alfa, "contenido", {"course_id": 9201})
    assert crossed.status_code == 404
    assert crossed.body.get("code") == "no_encontrado"


async def test_a_subject_from_another_namespace_is_not_a_principal_here() -> None:
    """`provider/principal` is the identity: the same id in another namespace is another person."""

    directory = PrincipalRegistry({"simulado": SimulatedReadProvider()}, default_principal_map())
    assert directory.resolve_subject(subject_of(ALFA)).key == subject_of(ALFA)

    for wrong in ("otro/" + ALFA, "simulado/", "/" + ALFA, ALFA, f"simulado/{ALFA}/x", ""):
        with pytest.raises(Exception):  # noqa: B017 - every shape must be refused, not resolved
            directory.resolve_subject(wrong)

    # A Principal built elsewhere is not accepted just because its id is known.
    foreign = Principal(principal_id=ALFA, display_name="Alfa", provider="simulado")
    assert directory.provider_for(foreign).name == "simulado"
    impostor = Principal(principal_id=ALFA, display_name="Alfa", provider="otro")
    with pytest.raises(Exception):  # noqa: B017
        directory.provider_for(impostor)


async def test_a_synthetic_identity_reaches_fixtures_and_never_the_engine(client) -> None:
    """Run time, not a source scan: serving a token must not pull the Moodle engine in."""

    token = (await tokens_for(client, subject=ALFA))["access_token"]
    reply = await call_tool(client, token, "whoami")
    assert reply.status_code == 200
    assert reply.body["provider"] == "simulado"
    assert reply.body["audience"] == RESOURCE
    for module in _ENGINE_MODULES:
        assert module not in sys.modules, f"{module} se cargó al servir una identidad sintética"

    # The provider that answers declares itself fictional, and the registry would refuse a
    # provider that did not: that is the door a real engine would have to come through.
    provider = SimulatedReadProvider()
    assert provider.fictitious is True
    assert SimulatedWrites(InMemoryStateStore(clock=_Clock())).provider_id == "simulado"


# ---------------------------------------------------------------------------------------------
# OAuth: redirect URI, PKCE, audience, single use, replay
# ---------------------------------------------------------------------------------------------


async def test_oauth_refuses_every_downgrade_before_a_code_exists(client) -> None:
    registered = await _register(client)
    verifier_challenge = _challenge()
    client_id = registered["client_id"]

    def params(**over: str) -> dict[str, str]:
        base = {
            "client_id": client_id,
            "response_type": "code",
            "redirect_uri": f"{ISSUER}/callback",
            "code_challenge": verifier_challenge,
            "code_challenge_method": "S256",
            "resource": RESOURCE,
            "scope": READ_SCOPE,
            "state": "s",
        }
        base.update(over)
        return base

    # A redirect URI the client never registered cannot be answered with a code.
    stray = await client.get("/authorize", params=params(redirect_uri=f"{ISSUER}/otra"))
    assert stray.status_code == 400
    assert "location" not in stray.headers

    # PKCE is S256 or nothing: `plain` is refused, not silently accepted.
    plain = await client.get(
        "/authorize", params=params(code_challenge_method="plain", code_challenge="cualquiera")
    )
    assert plain.status_code in {302, 400}
    assert "code=" not in plain.headers.get("location", "")

    # The audience is required, and it has to be this surface.
    for resource in ("https://otro.invalid/mcp", ""):
        denied = await client.get("/authorize", params=params(resource=resource))
        location = denied.headers.get("location", "")
        assert "code=" not in location
        assert "error=" in location or denied.status_code == 400

    # A scope the client was not registered for is refused too.
    extra = await client.get("/authorize", params=params(scope="campus.administracion"))
    assert "code=" not in extra.headers.get("location", "")


async def test_a_code_is_single_use_and_a_replayed_refresh_kills_the_family(client) -> None:
    bundle = await tokens_for(client)
    verifier = bundle["verifier"]
    registered = bundle["client"]

    # Replay the authorization code that was already exchanged.
    reused = await client.post(
        "/token",
        data={
            "grant_type": "authorization_code",
            "code": bundle.get("_code", ""),
            "code_verifier": verifier,
            "redirect_uri": f"{ISSUER}/callback",
            "client_id": registered["client_id"],
            "resource": RESOURCE,
        },
    )
    assert reused.status_code == 400

    # A refresh token presented twice is theft, not a retry: the whole family dies, including
    # the access token the first rotation produced.
    rotated = await client.post(
        "/token",
        data={
            "grant_type": "refresh_token",
            "refresh_token": bundle["refresh_token"],
            "client_id": registered["client_id"],
            "resource": RESOURCE,
        },
    )
    assert rotated.status_code == 200, rotated.text
    second = rotated.json()

    replay = await client.post(
        "/token",
        data={
            "grant_type": "refresh_token",
            "refresh_token": bundle["refresh_token"],
            "client_id": registered["client_id"],
            "resource": RESOURCE,
        },
    )
    assert replay.status_code == 400

    for token in (bundle["access_token"], second["access_token"]):
        dead = await call_tool(client, token, "whoami")
        assert dead.status_code == 401, "un refresh reutilizado tiene que matar también su acceso"


# ---------------------------------------------------------------------------------------------
# Revocation
# ---------------------------------------------------------------------------------------------


async def test_revoking_an_access_token_stops_the_very_next_call(client) -> None:
    bundle = await tokens_for(client)
    alive = await call_tool(client, bundle["access_token"], "whoami")
    assert alive.status_code == 200

    revoked = await client.post(
        "/revoke",
        data={"token": bundle["access_token"], "client_id": bundle["client"]["client_id"]},
    )
    assert revoked.status_code == 200

    dead = await call_tool(client, bundle["access_token"], "whoami")
    assert dead.status_code == 401


async def test_signing_out_everywhere_also_cancels_an_unexchanged_code() -> None:
    """DEFECTO D2 (reproducido en 73e459e): «salir de todas partes» deja códigos que acuñan.

    `AuthStore.revoke_principal` borra las filas de tokens y marca sus familias. Un código de
    autorización emitido antes y todavía sin canjear no es una fila de token: sobrevive, y al
    canjearlo acuña una familia *nueva* para el mismo principal. Comprobado en 73e459e: el token
    vivo pasa a 401 y el canje del código responde 200. La revocación total tiene que incluir lo
    que todavía puede acuñar.
    """

    clock = _Clock()
    state = InMemoryStateStore(clock=clock)
    store = AuthStore(clock=clock, state=state)
    app = create_app(
        config=_read_config(), store=store, state=state, clock=clock, check_environment=False
    )
    transport = httpx.ASGITransport(app=app)

    async with httpx.AsyncClient(transport=transport, base_url=ISSUER, follow_redirects=False) as c:
        registered = await _register(c)
        verifier, challenge = _verifier_and_challenge()

        first_code = await _code_for(c, registered["client_id"], challenge)
        first = await _exchange(c, registered["client_id"], first_code, verifier)
        assert first.status_code == 200, first.text
        live = first.json()

        # A second code, issued to the same principal and never exchanged.
        outstanding = await _code_for(c, registered["client_id"], challenge)

        removed = store.revoke_principal(subject_of(ALFA))
        assert removed >= 1

        after = await call_tool_like(c, live["access_token"])
        assert after.status_code == 401, "el token vivo tiene que morir con la revocación"

        late = await _exchange(c, registered["client_id"], outstanding, verifier)
        assert late.status_code == 400, (
            "tras «salir de todas partes» un código sin canjear no puede acuñar una familia nueva"
        )


# ---------------------------------------------------------------------------------------------
# Writes: consent by a separate person, CSRF, replay
# ---------------------------------------------------------------------------------------------


async def test_a_tool_cannot_approve_its_own_write(writes_client) -> None:
    """Without a person on the human surface, `escribir` is a refusal — not a write."""

    token = await _write_token(writes_client, ALFA)
    shown = await list_tools(writes_client, token)
    assert "escribir" in shown
    # No tool of the surface names approval: it is an HTML form with its own session.
    assert not [name for name in shown if "aprob" in name]

    viewed = await preview(writes_client, token, "foro.responder", POST)
    attempted = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="sin-aprobacion-0001",
    )
    assert attempted.status_code == 409
    assert attempted.error == "approval_required"


async def test_the_two_credential_types_never_meet(writes_client) -> None:
    token = await _write_token(writes_client, ALFA)
    with_bearer = await writes_client.get(
        "/humano/aprobar", headers={"authorization": f"Bearer {token}"}
    )
    assert with_bearer.status_code == 400
    assert "bearer_not_accepted_here" in with_bearer.text

    await human_login(writes_client, ALFA)
    with_cookie = await writes_client.post(
        "/mcp",
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
        headers={"accept": "application/json, text/event-stream"},
    )
    assert with_cookie.status_code == 401


async def test_another_person_cannot_approve_my_write(writes_client) -> None:
    """Beta logs in with her own phrase and tries to confirm Alfa's preview."""

    alfa_token = await _write_token(writes_client, ALFA)
    viewed = await preview(writes_client, alfa_token, "foro.responder", POST)

    csrf = await human_login(writes_client, BETA)
    refused = await approve(
        writes_client,
        ticket_id=viewed["preview_id"],
        summary_digest=viewed["summary_digest"],
        csrf=csrf,
    )
    # The refusal does not name whose ticket it is; it just does not approve.
    assert refused.status_code == 200
    assert "no es tuya" in refused.text or "ya no existe" in refused.text

    still_waiting = await preview_pending(writes_client, alfa_token)
    assert viewed["preview_id"] in still_waiting


async def test_a_form_without_the_mark_or_from_another_origin_is_refused(writes_client) -> None:
    token = await _write_token(writes_client, ALFA)
    viewed = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)

    without_mark = await writes_client.post(
        "/humano/aprobar",
        data={
            "ticket_id": viewed["preview_id"],
            "summary_digest": viewed["summary_digest"],
            "decision": "aprobar",
        },
    )
    assert without_mark.status_code == 200
    assert "Falta la marca" in without_mark.text

    wrong_mark = await writes_client.post(
        "/humano/aprobar",
        data={
            "csrf": "marca-inventada",
            "ticket_id": viewed["preview_id"],
            "summary_digest": viewed["summary_digest"],
            "decision": "aprobar",
        },
    )
    assert "Falta la marca" in wrong_mark.text

    cross_site = await writes_client.post(
        "/humano/aprobar",
        data={
            "csrf": csrf,
            "ticket_id": viewed["preview_id"],
            "summary_digest": viewed["summary_digest"],
            "decision": "aprobar",
        },
        headers={"origin": "https://atacante.invalid", "sec-fetch-site": "cross-site"},
    )
    assert cross_site.status_code == 403

    # Nothing got approved along the way.
    assert viewed["preview_id"] in await preview_pending(writes_client, token)


async def test_replaying_a_key_with_other_attachments_is_a_conflict(writes_client) -> None:
    """The digest covers the attachment set, so a replay cannot lie about which files it sends."""

    token = await _write_token(writes_client, ALFA)
    payload = {"assignment_id": 7001, "text": "Entrega ficticia de prueba."}
    files = [{"filename": "acta.txt", "size": 12, "sha256": "a" * 64}]
    viewed = await preview(writes_client, token, "entrega.subir", payload, attachments=files)
    csrf = await human_login(writes_client, ALFA)
    approved = await approve(
        writes_client,
        ticket_id=viewed["preview_id"],
        summary_digest=viewed["summary_digest"],
        csrf=csrf,
    )
    assert approved.status_code == 303, approved.text

    applied = await execute(
        writes_client,
        token,
        action="entrega.subir",
        payload=payload,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="clave-adjuntos-0001",
        attachments=files,
    )
    assert applied.status_code == 200, applied.text
    assert applied.body["applied"] is True

    # The same key with a different file is not a replay: it is a different request.
    swapped = await execute(
        writes_client,
        token,
        action="entrega.subir",
        payload=payload,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="clave-adjuntos-0001",
        attachments=[{"filename": "acta.txt", "size": 12, "sha256": "b" * 64}],
    )
    assert swapped.status_code == 409
    assert swapped.error in {"confirmation_invalid", "idempotency_key_reused"}

    # And the honest replay, same key and same files, answers from the record instead of writing.
    replayed = await execute(
        writes_client,
        token,
        action="entrega.subir",
        payload=payload,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="clave-adjuntos-0001",
        attachments=files,
    )
    assert replayed.status_code == 200, replayed.text
    assert replayed.body["replayed"] is True


async def test_a_spent_confirmation_cannot_write_again(writes_client) -> None:
    token = await _write_token(writes_client, ALFA)
    viewed = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=viewed["preview_id"],
        summary_digest=viewed["summary_digest"],
        csrf=csrf,
    )
    first = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="clave-gastada-0001",
    )
    assert first.body["applied"] is True

    second = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="clave-gastada-0002",
    )
    assert second.status_code in {403, 409}
    assert second.body.get("applied") is not True


# ---------------------------------------------------------------------------------------------
# Logs, trail and stored state
# ---------------------------------------------------------------------------------------------


async def test_a_full_write_flow_leaves_nothing_credential_shaped_in_the_logs(
    writes_client, caplog
) -> None:
    install_log_filter()
    token = await _write_token(writes_client, ALFA)
    with caplog.at_level("DEBUG"):
        viewed = await preview(writes_client, token, "foro.responder", POST)
        csrf = await human_login(writes_client, ALFA)
        await approve(
            writes_client,
            ticket_id=viewed["preview_id"],
            summary_digest=viewed["summary_digest"],
            csrf=csrf,
        )
        await execute(
            writes_client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=viewed["confirmation_token"],
            idempotency_key="clave-logs-0001",
        )

    text = "\n".join(record.getMessage() for record in caplog.records)
    for secret in (
        token,
        viewed["confirmation_token"],
        csrf,
        passphrase_for(ALFA),
        SESSION_COOKIE_NAME + "=",
    ):
        assert secret not in text, f"un secreto llegó al registro: {secret[:12]}…"


def test_the_trail_holds_codes_and_digests_not_the_payload(state) -> None:
    """An audit row that quotes the content becomes a second copy of the content to protect."""

    clock = _Clock()
    service = _service(state, clock, SimulatedWrites(state, clock=clock), transactional=True)
    who = _alfa()
    secret_text = "Texto que no debe aparecer en el registro de auditoría ni una vez."
    payload = {"course_id": 9101, "forum_id": 5001, "text": secret_text}
    viewed = service.preview(who, "foro.responder", payload)
    service.approvals.approve(
        principal_key=who.key,
        ticket_id=viewed["preview_id"],
        shown_digest=viewed["summary_digest"],
        previews=service.previews,
    )
    service.execute(
        who,
        "foro.responder",
        payload,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="clave-auditoria-01",
    )

    blob = json.dumps([dict(row) for row in service.audit.for_principal(who.key, limit=50)])
    assert secret_text not in blob
    assert "foro.responder" in blob  # the decision and the action *are* recorded


async def test_the_phrase_is_kept_as_a_keyed_digest(writes_client, state) -> None:
    """A dump of the state must not be a phrase oracle: a keyed digest, not the phrase."""

    import hashlib

    await human_login(writes_client, ALFA)
    phrase = passphrase_for(ALFA)
    shredded = hashlib.sha256(phrase.encode()).hexdigest()

    with state.transaction() as transaction:
        rows = [dict(row) for _, row in transaction.items("human.sessions")]
    assert rows, "la sesión abierta tiene que estar en el almacén"
    for row in rows:
        stored = str(row.get("credential", ""))
        assert stored and stored != phrase
        assert stored != shredded, "un sha256 sin clave se adivina offline desde la copia"
        assert phrase not in json.dumps(row)


# ---------------------------------------------------------------------------------------------
# Human authentication: no lockout of the only person who can approve
# ---------------------------------------------------------------------------------------------


async def test_persistent_wrong_phrases_do_not_shut_the_owner_out(writes_client) -> None:
    """A limit that anyone can trip is a way to deny the approval to whoever can give it."""

    for _ in range(200):
        refused = await try_login(writes_client, ALFA, passphrase="no-es-la-frase-000")
        assert refused.status_code == 403

    owner = await try_login(writes_client, ALFA, passphrase=passphrase_for(ALFA))
    assert owner.status_code == 303, "el titular tiene que poder entrar después del sondeo"


def test_the_failure_counter_is_bounded(state) -> None:
    """A counter an anonymous caller can grow without limit is a memory lever."""

    from campus_usc_remote.human import FAILURES, OTHERS, HumanSessions

    clock = _Clock()
    sessions = HumanSessions(
        state, passwords={subject_of(ALFA): "x" * 20}, pepper=b"k" * 32, clock=clock
    )
    for index in range(400):
        with pytest.raises(Exception):  # noqa: B017 - every invented name is refused
            sessions.authenticate(
                principal_key=f"simulado/inventado-{index}", passphrase="y" * 20, same_origin=True
            )
    with state.transaction() as transaction:
        rows = transaction.items(FAILURES)
    assert len(rows) <= 2, "los nombres inventados comparten un único contador"
    assert any(key == OTHERS for key, _ in rows)


# ---------------------------------------------------------------------------------------------
# Concurrency, durable state, and the two write modes
# ---------------------------------------------------------------------------------------------


def test_two_processes_on_one_file_cannot_interleave_a_check_with_its_action(tmp_path) -> None:
    """The single-node claim, measured: `BEGIN IMMEDIATE` serialises a check-then-act.

    Two operating-system processes, one SQLite file, both read the same version before either
    writes. If the store did not take the write lock when the transaction opens, both would
    see `applied`. The claim in `state.py` is that a second *machine* is not supported — not
    that a second process is unsafe — and this is the evidence for the positive half.
    """

    child = tmp_path / "child.py"
    child.write_text(_CHILD, encoding="utf-8")
    database = tmp_path / "state.db"
    seed = SqliteStateStore(database)
    with seed.transaction() as transaction:
        transaction.put("probe", "counter", {"n": 0})
    seed.close()

    barrier = tmp_path / "go"
    readies = [tmp_path / f"ready{index}" for index in range(2)]
    processes = [
        subprocess.Popen(  # noqa: S603 - a test spawning the interpreter it runs on
            [sys.executable, str(child), str(database), str(barrier), str(ready)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            cwd=os.getcwd(),
        )
        for ready in readies
    ]
    deadline = time.time() + 30
    while not all(path.exists() for path in readies) and time.time() < deadline:
        time.sleep(0.01)
    barrier.write_text("go", encoding="utf-8")

    answers = []
    for process in processes:
        out, err = process.communicate(timeout=60)
        assert process.returncode == 0, err[:400]
        answers.append(json.loads(out.strip().splitlines()[-1]))

    assert sorted(answer["result"] for answer in answers) == ["applied", "conflict"]

    check = SqliteStateStore(database)
    with check.transaction() as transaction:
        final = transaction.get("probe", "counter")
    check.close()
    assert final == {"n": 1}, "dos escrituras no pueden haber pasado por la misma versión"


def test_a_revocation_survives_a_restart(tmp_path) -> None:
    """Durable state is only durable if what it keeps includes the revocations."""

    database = tmp_path / "state.db"
    clock = _Clock()
    first = AuthStore(clock=clock, state=SqliteStateStore(database, clock=clock))
    pair = first.issue_tokens(
        client_id="cliente-de-prueba",
        subject=subject_of(ALFA),
        scopes=(READ_SCOPE,),
        resource=RESOURCE,
        access_ttl=900,
        refresh_ttl=900,
    )
    assert first.access(pair.access_token) is not None
    first.revoke_family(pair.family_id)
    first.state.close()

    second = AuthStore(clock=clock, state=SqliteStateStore(database, clock=clock))
    assert second.access(pair.access_token) is None, (
        "una revocación no puede olvidarse al reiniciar"
    )
    assert second.refresh(pair.refresh_token) is None
    second.state.close()


def test_a_declared_refusal_in_the_remote_mode_is_not_dressed_as_unknown(state) -> None:
    """DEFECTO D1 (reproducido en 73e459e): el modo remoto confunde un «no» con un «no sé».

    En el modo atómico un `Conflict` del proveedor (la versión se movió, no se escribió nada)
    sube tal cual y la transacción se deshace. En el modo remoto el mismo `Conflict` —que es una
    negativa *declarada*, o sea un no-write cierto— se convierte en `outcome: unknown` con
    `do_not_retry: true`, y la reserva de idempotencia se queda en `unknown` para siempre: la
    clave queda envenenada 24 h por una escritura que el servidor sabe que no ocurrió. Medido en
    73e459e; los dos modos tienen que responder lo mismo ante la misma negativa.
    """

    clock = _Clock()
    provider = _DeclaresConflict(state, clock)
    service = _service(state, clock, provider, transactional=False)
    who = _alfa()

    viewed = service.preview(who, "foro.responder", POST)
    service.approvals.approve(
        principal_key=who.key,
        ticket_id=viewed["preview_id"],
        shown_digest=viewed["summary_digest"],
        previews=service.previews,
    )

    with pytest.raises((Conflict, Exception)) as raised:  # noqa: PT011 - the code is asserted next
        service.execute(
            who,
            "foro.responder",
            POST,
            confirmation_token=viewed["confirmation_token"],
            idempotency_key="clave-conflicto-01",
        )
    assert getattr(raised.value, "code", "") == "resource_conflict"

    with state.transaction() as transaction:
        poisoned = transaction.get(IDEMPOTENCY, f"{who.key}|foro.responder|clave-conflicto-01")
    assert poisoned is None, "una negativa cierta no puede dejar la clave marcada como incierta"
    assert service.approvals.pending(who.key) == (), (
        "una aprobación cuyo nonce ya se gastó no puede quedarse esperando a nadie"
    )


def test_an_unknown_outcome_leaves_nothing_that_can_never_be_used(state) -> None:
    """DEFECTO D3 (reproducido en 73e459e): una aprobación colgada que ya no vale.

    El modo remoto gasta el nonce del ticket *antes* de llamar al proveedor, y es correcto. Pero
    cuando el resultado queda en `unknown`, la aprobación sigue listada en la superficie humana:
    el titular ve «Aprobadas, esperando al conector» sobre algo que ya no se puede usar, porque
    su nonce está gastado. Una petición que nadie puede responder es peor que ninguna.
    """

    clock = _Clock()
    provider = _BreaksEveryTime(state, clock)
    service = _service(state, clock, provider, transactional=False)
    who = _alfa()

    viewed = service.preview(who, "foro.responder", POST)
    service.approvals.approve(
        principal_key=who.key,
        ticket_id=viewed["preview_id"],
        shown_digest=viewed["summary_digest"],
        previews=service.previews,
    )
    answer = service.execute(
        who,
        "foro.responder",
        POST,
        confirmation_token=viewed["confirmation_token"],
        idempotency_key="clave-unknown-01",
    )
    assert answer["outcome"] == "unknown" and answer["do_not_retry"] is True

    assert service.approvals.pending(who.key) == (), (
        "una aprobación gastada no puede seguir anunciándose como pendiente"
    )
    assert service.previews.pending(who.key) == ()


# ---------------------------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------------------------


@asynccontextmanager
async def _lifespan(application: Any) -> AsyncIterator[None]:
    """Run the app's lifespan, which is what starts the MCP session manager."""

    async with application.router.lifespan_context(application):
        yield


def _read_config():
    from campus_usc_remote.config import RemoteConfig

    return RemoteConfig(
        issuer_url=ISSUER,
        resource_url=RESOURCE,
        scopes=(READ_SCOPE,),
        allow_simulated_identities=True,
    ).validated()


def _challenge() -> str:
    return _verifier_and_challenge()[1]


def _verifier_and_challenge() -> tuple[str, str]:
    import base64
    import hashlib
    import secrets

    verifier = base64.urlsafe_b64encode(secrets.token_bytes(48)).decode().rstrip("=")
    digest = hashlib.sha256(verifier.encode()).digest()
    return verifier, base64.urlsafe_b64encode(digest).decode().rstrip("=")


async def _register(client: httpx.AsyncClient, scope: str = READ_SCOPE) -> dict[str, Any]:
    response = await client.post(
        "/register",
        json={
            "client_name": "revision-independiente",
            "redirect_uris": [f"{ISSUER}/callback"],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "scope": scope,
        },
    )
    assert response.status_code == 201, response.text
    return response.json()


async def _code_for(client: httpx.AsyncClient, client_id: str, challenge: str) -> str:
    response = await client.get(
        "/authorize",
        params={
            "client_id": client_id,
            "response_type": "code",
            "redirect_uri": f"{ISSUER}/callback",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "resource": RESOURCE,
            "scope": READ_SCOPE,
            "state": "rev",
        },
    )
    location = response.headers["location"]
    request_id = httpx.URL(location).params["request_id"]
    done = await client.post(
        "/consent",
        data={"request_id": request_id, "subject": subject_of(ALFA)},
        headers={"origin": ISSUER},
    )
    return httpx.URL(done.headers["location"]).params["code"]


async def _exchange(
    client: httpx.AsyncClient, client_id: str, code: str, verifier: str
) -> httpx.Response:
    return await client.post(
        "/token",
        data={
            "grant_type": "authorization_code",
            "code": code,
            "code_verifier": verifier,
            "redirect_uri": f"{ISSUER}/callback",
            "client_id": client_id,
            "resource": RESOURCE,
        },
    )


async def call_tool_like(client: httpx.AsyncClient, token: str) -> httpx.Response:
    """One raw protocol request: enough to see the transport's 401 without the SDK."""

    return await client.post(
        "/mcp",
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
        headers={
            "authorization": f"Bearer {token}",
            "content-type": "application/json",
            "accept": "application/json, text/event-stream",
        },
    )


async def _write_token(client: httpx.AsyncClient, subject: str) -> str:
    bundle = await tokens_for(client, subject=subject, scope=f"{READ_SCOPE} {WRITE_SCOPE}")
    return bundle["access_token"]


async def preview_pending(client: httpx.AsyncClient, token: str) -> list[str]:
    """The preview ids the human surface is showing for this token's principal."""

    await human_login(client, ALFA)
    page = await client.get("/humano/aprobar")
    import re

    return re.findall(r'name="ticket_id" value="([^"]+)"', page.text)


def _alfa() -> Principal:
    return Principal(principal_id=ALFA, display_name="Estudiante Ficticio Alfa")


def _service(state: Any, clock: _Clock, provider: Any, *, transactional: bool) -> WriteService:
    directory = PrincipalRegistry(SimulatedReadProvider(), default_principal_map())
    return WriteService(
        state=state,
        directory=directory,
        provider=provider,
        tickets=TicketAuthority(
            state, secret=TICKET_SECRET.encode("utf-8"), clock=clock, ttl_seconds=120
        ),
        previews=PreviewRegistry(state, clock=clock),
        approvals=ApprovalRegistry(state, clock=clock, ttl_seconds=120),
        audit=AuditTrail(state, clock=clock),
        grants=grants_from_config(directory.known()),
        transactional_provider=transactional,
        allow_unverified_writes=True,
        clock=clock,
    )


class _DeclaresConflict(SimulatedWrites):
    """A provider that lives elsewhere and refuses with a declared code: the version moved."""

    def __init__(self, state: Any, clock: Any) -> None:
        super().__init__(state, clock=clock)
        self.state_store = None  # type: ignore[assignment]

    def apply(self, *_: Any, **__: Any) -> Any:
        raise Conflict("el recurso cambió desde la vista previa")


class _BreaksEveryTime(SimulatedWrites):
    """A provider that lives elsewhere and loses the connection without answering."""

    def __init__(self, state: Any, clock: Any) -> None:
        super().__init__(state, clock=clock)
        self.state_store = None  # type: ignore[assignment]

    def apply(self, *_: Any, **__: Any) -> Any:
        raise RuntimeError("se perdió la conexión con el proveedor")


_CHILD = """
import json, os, sys, time

from campus_usc_remote.state import SqliteStateStore

database, barrier, ready = sys.argv[1], sys.argv[2], sys.argv[3]
store = SqliteStateStore(database)
with store.transaction() as transaction:
    row = transaction.get("probe", "counter") or {"n": 0}
    seen = int(row["n"])
open(ready, "w").close()
deadline = time.time() + 20
while not os.path.exists(barrier) and time.time() < deadline:
    time.sleep(0.005)
try:
    with store.transaction() as transaction:
        row = transaction.get("probe", "counter") or {"n": 0}
        if int(row["n"]) != seen:
            print(json.dumps({"result": "conflict", "saw": seen, "now": int(row["n"])}))
        else:
            transaction.put("probe", "counter", {"n": seen + 1})
            print(json.dumps({"result": "applied", "version": seen + 1}))
finally:
    store.close()
"""
