"""El paquete remoto de ejemplo: OAuth que Claude acepta, solo lectura y manifiestos honestos.

Lo que se comprueba aquí es lo que se puede comprobar sin cuenta, sin túnel y sin red: los
documentos de descubrimiento, el registro de clientes, PKCE, la rotación del refresh, que
`/mcp` no responde sin token ni con un token emitido para otro recurso, y que los manifiestos
no prometen una URL publicada ni llevan secretos. Que Claude conecte de verdad no se puede
probar sin una cuenta y un host: eso queda declarado en `REMOTO-CLAUDE.md`.
"""

from __future__ import annotations

import base64
import hashlib
import json
import re
import secrets
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, urlparse

import pytest
from starlette.testclient import TestClient

from mcp_usc.claude_connector import (
    CLAUDE_CALLBACK,
    MCP_PATH,
    SCOPE,
    create_connector_app,
    create_server,
)
from mcp_usc.http_app import build_http_server

BASE = "http://127.0.0.1:8765"
JSON_RPC_HEADERS = {
    "accept": "application/json, text/event-stream",
    "content-type": "application/json",
}
REPO_ROOT = Path(__file__).resolve().parents[2]
CONNECTOR_MANIFEST = REPO_ROOT / "remote" / "claude" / "connector.json"
DESKTOP_MANIFEST = REPO_ROOT / "remote" / "claude" / "desktop-mcpb.example.json"
GUIDE = REPO_ROOT / "REMOTO-CLAUDE.md"
_WRITE_TOOL_NAMES = {"send_message", "submit_assignment", "start_quiz", "download_course_files"}
_SECRET_KEYS = {"client_secret", "access_token", "refresh_token", "password", "cookie", "session"}
_SECRET_VALUES = re.compile(r"(ghp_|github_pat_|sk-[A-Za-z0-9]{16,}|Bearer\s+[A-Za-z0-9._-]{20,})")


def _client() -> TestClient:
    return TestClient(create_connector_app(mode="demo", base_url=BASE))


def _register(client: TestClient, **overrides: Any) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "redirect_uris": [CLAUDE_CALLBACK],
        "token_endpoint_auth_method": "none",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "client_name": "Claude",
        "scope": SCOPE,
    }
    payload.update(overrides)
    response = client.post("/register", json=payload)
    assert response.status_code == 201, response.text
    return response.json()


def _pkce() -> tuple[str, str]:
    verifier = secrets.token_urlsafe(48)
    digest = hashlib.sha256(verifier.encode("utf-8")).digest()
    challenge = base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")
    return verifier, challenge


def _authorize(
    client: TestClient,
    client_id: str,
    *,
    verifier: str,
    redirect_uri: str = CLAUDE_CALLBACK,
    resource: str | None = f"{BASE}{MCP_PATH}",
) -> Any:
    digest = hashlib.sha256(verifier.encode("utf-8")).digest()
    challenge = base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")
    params = {
        "response_type": "code",
        "client_id": client_id,
        "redirect_uri": redirect_uri,
        "code_challenge": challenge,
        "code_challenge_method": "S256",
        "state": "estado-de-prueba",
        "scope": SCOPE,
    }
    if resource is not None:
        params["resource"] = resource
    return client.get("/authorize", params=params, follow_redirects=False)


def _token(
    client: TestClient,
    client_id: str,
    verifier: str,
    *,
    redirect_uri: str = CLAUDE_CALLBACK,
) -> dict[str, Any]:
    authorized = _authorize(client, client_id, verifier=verifier, redirect_uri=redirect_uri)
    assert authorized.status_code == 302, authorized.text
    code = parse_qs(urlparse(authorized.headers["location"]).query)["code"][0]
    response = client.post(
        "/token",
        data={
            "grant_type": "authorization_code",
            "code": code,
            "client_id": client_id,
            "redirect_uri": redirect_uri,
            "code_verifier": verifier,
        },
    )
    assert response.status_code == 200, response.text
    return response.json()


def _rpc(client: TestClient, method: str, token: str, params: dict[str, Any] | None = None):
    return client.post(
        MCP_PATH,
        headers={**JSON_RPC_HEADERS, "authorization": f"Bearer {token}"},
        json={"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}},
    )


def test_protected_resource_metadata_names_the_mcp_url_and_the_issuer() -> None:
    with _client() as client:
        document = client.get(f"/.well-known/oauth-protected-resource{MCP_PATH}").json()

    assert document["resource"] == f"{BASE}{MCP_PATH}"
    assert document["authorization_servers"] == [f"{BASE}/"]
    assert document["scopes_supported"] == [SCOPE]
    assert document["bearer_methods_supported"] == ["header"]


def test_authorization_server_metadata_advertises_s256_and_registration() -> None:
    with _client() as client:
        document = client.get("/.well-known/oauth-authorization-server").json()

    assert document["code_challenge_methods_supported"] == ["S256"]
    assert document["registration_endpoint"] == f"{BASE}/register"
    assert document["token_endpoint"] == f"{BASE}/token"
    assert document["authorization_endpoint"] == f"{BASE}/authorize"
    assert document["revocation_endpoint"] == f"{BASE}/revoke"
    assert document["scopes_supported"] == [SCOPE]


def test_mcp_answers_401_with_the_resource_metadata_pointer() -> None:
    body = {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}
    with _client() as client:
        anonymous = client.post(MCP_PATH, headers=JSON_RPC_HEADERS, json=body)
        bogus = client.post(
            MCP_PATH,
            headers={**JSON_RPC_HEADERS, "authorization": f"Bearer {'x' * 40}"},
            json=body,
        )

    for response in (anonymous, bogus):
        assert response.status_code == 401
        challenge = response.headers["www-authenticate"]
        assert challenge.startswith("Bearer ")
        assert 'error="invalid_token"' in challenge
        assert (
            f'resource_metadata="{BASE}/.well-known/oauth-protected-resource{MCP_PATH}"'
            in challenge
        )
        # Un 401 no adelanta la superficie: ni nombres de herramientas ni datos.
        assert "demo_" not in response.text
        assert "usc.gal" not in response.text


def test_authorization_requires_the_pkce_challenge() -> None:
    """Sin PKCE S256 no hay código: el error vuelve al cliente por redirect_uri."""

    with _client() as client:
        client_id = _register(client)["client_id"]
        missing = client.get(
            "/authorize",
            params={
                "response_type": "code",
                "client_id": client_id,
                "redirect_uri": CLAUDE_CALLBACK,
            },
            follow_redirects=False,
        )
        plain = client.get(
            "/authorize",
            params={
                "response_type": "code",
                "client_id": client_id,
                "redirect_uri": CLAUDE_CALLBACK,
                "code_challenge": "x" * 43,
                "code_challenge_method": "plain",
            },
            follow_redirects=False,
        )

    for response in (missing, plain):
        assert response.status_code == 302
        query = parse_qs(urlparse(response.headers["location"]).query)
        assert query["error"] == ["invalid_request"]
        assert "code" not in query


@pytest.mark.parametrize(
    "redirect_uri",
    [
        "https://evil.example/callback",
        "http://192.168.1.20/callback",
        "https://claude.ai.evil.example/api/mcp/auth_callback",
        "com.app:/oauth",
    ],
)
def test_registration_refuses_redirect_uris_that_are_not_claude_or_loopback(
    redirect_uri: str,
) -> None:
    with _client() as client:
        response = client.post(
            "/register",
            json={
                "redirect_uris": [redirect_uri],
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
            },
        )

    assert response.status_code == 400
    assert response.json()["error"] == "invalid_redirect_uri"


@pytest.mark.parametrize("requested", ["none", "client_secret_post", "client_secret_basic"])
def test_registration_always_issues_a_public_client(requested: str) -> None:
    with _client() as client:
        registered = _register(client, token_endpoint_auth_method=requested)

    assert registered["token_endpoint_auth_method"] == "none"
    assert "client_secret" not in registered


def test_full_flow_lists_and_calls_only_synthetic_read_only_tools() -> None:
    with _client() as client:
        client_id = _register(client)["client_id"]
        verifier, _ = _pkce()
        token = _token(client, client_id, verifier)

        listed = _rpc(client, "tools/list", token["access_token"])
        called = _rpc(
            client,
            "tools/call",
            token["access_token"],
            {"name": "demo_degree_catalog", "arguments": {}},
        )

    assert token["token_type"] == "Bearer"
    assert token["refresh_token"]
    assert listed.status_code == 200
    names = {tool["name"] for tool in listed.json()["result"]["tools"]}
    assert names == {"demo_degree_catalog", "demo_exam_calendar", "demo_timetable"}

    content = json.loads(called.json()["result"]["content"][0]["text"])
    assert content["synthetic"] is True
    assert content["source_url"].startswith("https://example.invalid/")
    assert "USC" in content["note"]


def test_a_token_for_another_resource_is_refused() -> None:
    with _client() as client:
        client_id = _register(client)["client_id"]
        verifier, _ = _pkce()
        authorized = _authorize(
            client, client_id, verifier=verifier, resource="https://otro.example/mcp"
        )
        code = parse_qs(urlparse(authorized.headers["location"]).query)["code"][0]
        token = client.post(
            "/token",
            data={
                "grant_type": "authorization_code",
                "code": code,
                "client_id": client_id,
                "redirect_uri": CLAUDE_CALLBACK,
                "code_verifier": verifier,
                "resource": "https://otro.example/mcp",
            },
        ).json()

        response = _rpc(client, "tools/list", token["access_token"])

    assert response.status_code == 401


def test_authorization_code_cannot_be_used_twice() -> None:
    with _client() as client:
        client_id = _register(client)["client_id"]
        verifier, _ = _pkce()
        authorized = _authorize(client, client_id, verifier=verifier)
        code = parse_qs(urlparse(authorized.headers["location"]).query)["code"][0]
        body = {
            "grant_type": "authorization_code",
            "code": code,
            "client_id": client_id,
            "redirect_uri": CLAUDE_CALLBACK,
            "code_verifier": verifier,
        }
        first = client.post("/token", data=body)
        second = client.post("/token", data=body)

    assert first.status_code == 200
    assert second.status_code == 400
    assert second.json()["error"] == "invalid_grant"


def test_a_wrong_code_verifier_does_not_get_a_token() -> None:
    with _client() as client:
        client_id = _register(client)["client_id"]
        verifier, _ = _pkce()
        authorized = _authorize(client, client_id, verifier=verifier)
        code = parse_qs(urlparse(authorized.headers["location"]).query)["code"][0]
        response = client.post(
            "/token",
            data={
                "grant_type": "authorization_code",
                "code": code,
                "client_id": client_id,
                "redirect_uri": CLAUDE_CALLBACK,
                "code_verifier": secrets.token_urlsafe(48),
            },
        )

    assert response.status_code == 400
    assert response.json()["error"] == "invalid_grant"


def test_refresh_rotates_and_the_previous_token_stops_working() -> None:
    with _client() as client:
        client_id = _register(client)["client_id"]
        verifier, _ = _pkce()
        token = _token(client, client_id, verifier)
        first = client.post(
            "/token",
            data={
                "grant_type": "refresh_token",
                "refresh_token": token["refresh_token"],
                "client_id": client_id,
            },
        )
        reused = client.post(
            "/token",
            data={
                "grant_type": "refresh_token",
                "refresh_token": token["refresh_token"],
                "client_id": client_id,
            },
        )
        refreshed = first.json()

        listed = _rpc(client, "tools/list", refreshed["access_token"])

    assert first.status_code == 200
    assert refreshed["refresh_token"] != token["refresh_token"]
    assert reused.status_code == 400
    assert reused.json()["error"] == "invalid_grant"
    assert listed.status_code == 200


def test_revocation_stops_the_access_token() -> None:
    with _client() as client:
        client_id = _register(client)["client_id"]
        verifier, _ = _pkce()
        token = _token(client, client_id, verifier)
        revoked = client.post(
            "/revoke",
            data={"token": token["access_token"], "client_id": client_id, "client_secret": ""},
        )
        listed = _rpc(client, "tools/list", token["access_token"])

    assert revoked.status_code == 200
    assert listed.status_code == 401


def test_demo_tools_carry_a_title_and_the_read_only_hint() -> None:
    server = create_server(mode="demo", base_url=BASE)
    tools = server._tool_manager.list_tools()  # noqa: SLF001

    assert tools
    for tool in tools:
        assert tool.title, f"{tool.name} sin título para el directorio"
        assert len(tool.name) <= 64
        assert tool.annotations is not None
        assert tool.annotations.readOnlyHint is True
        assert tool.annotations.destructiveHint is False
        assert "ficticio" in (tool.description or "").casefold()


def test_demo_names_do_not_collide_with_the_engine() -> None:
    demo = {
        tool.name for tool in create_server(mode="demo", base_url=BASE)._tool_manager.list_tools()
    }  # noqa: SLF001
    engine = {
        tool.name for tool in build_http_server(allow_writes=False)._tool_manager.list_tools()
    }  # noqa: SLF001

    assert demo.isdisjoint(engine)
    assert not any(name.startswith("preview_") for name in engine)
    assert _WRITE_TOOL_NAMES.isdisjoint(engine)


def test_engine_mode_publishes_only_the_read_only_surface() -> None:
    with TestClient(create_connector_app(mode="engine", base_url=BASE)) as client:
        client_id = _register(client)["client_id"]
        verifier, _ = _pkce()
        token = _token(client, client_id, verifier)
        listed = _rpc(client, "tools/list", token["access_token"])

    assert listed.status_code == 200
    names = {tool["name"] for tool in listed.json()["result"]["tools"]}
    expected = {
        tool.name
        for tool in build_http_server(allow_writes=False)._tool_manager.list_tools()  # noqa: SLF001
    }
    assert names == expected
    assert _WRITE_TOOL_NAMES.isdisjoint(names)


def _load(path: Path) -> dict[str, Any]:
    assert path.is_file(), f"falta {path}"
    return json.loads(path.read_text(encoding="utf-8"))


def test_connector_manifest_matches_the_server_and_publishes_nothing() -> None:
    manifest = _load(CONNECTOR_MANIFEST)
    server_tools = {
        tool.name: tool
        for tool in create_server(mode="demo", base_url=BASE)._tool_manager.list_tools()  # noqa: SLF001
    }

    assert manifest["synthetic"] is True
    assert manifest["transport"] == "streamable-http"
    assert manifest["mcp_path"] == MCP_PATH
    assert manifest["public_url"] is None
    assert urlparse(manifest["mcp_url"]).hostname.endswith(".invalid")
    assert manifest["local_url"] == f"{BASE}{MCP_PATH}"

    auth = manifest["auth"]
    assert auth["type"] == "oauth_dcr"
    assert auth["pkce"] == "S256"
    assert auth["client_type"] == "public"
    assert auth["claude_callback"] == CLAUDE_CALLBACK
    assert auth["scopes"] == [SCOPE]
    assert auth["endpoint_budget_seconds"] == 10
    assert auth["refresh_budget_seconds"] == 30

    described = {tool["name"]: tool for tool in manifest["tools"]}
    assert set(described) == set(server_tools)
    for name, tool in described.items():
        assert tool["readOnlyHint"] is True
        assert tool["title"] == server_tools[name].title


def test_manifests_carry_no_credentials() -> None:
    def walk(node: Any, trail: str) -> list[str]:
        found: list[str] = []
        if isinstance(node, dict):
            for key, value in node.items():
                if key.casefold() in _SECRET_KEYS:
                    found.append(f"{trail}.{key}")
                found.extend(walk(value, f"{trail}.{key}"))
        elif isinstance(node, list):
            for index, value in enumerate(node):
                found.extend(walk(value, f"{trail}[{index}]"))
        elif isinstance(node, str) and _SECRET_VALUES.search(node):
            found.append(trail)
        return found

    for path in (CONNECTOR_MANIFEST, DESKTOP_MANIFEST):
        assert walk(_load(path), path.name) == []


def test_desktop_manifest_is_local_and_declared_secondary() -> None:
    manifest = _load(DESKTOP_MANIFEST)

    def keys(node: Any) -> set[str]:
        found: set[str] = set()
        if isinstance(node, dict):
            for key, value in node.items():
                found.add(key.casefold())
                found |= keys(value)
        elif isinstance(node, list):
            for value in node:
                found |= keys(value)
        return found

    assert manifest["manifest_version"] == "0.2"
    assert manifest["server"]["type"] == "python"
    assert manifest["server"]["mcp_config"]["command"] == "python"
    # Nada remoto: ni URL de MCP, ni metadatos, ni cliente OAuth.
    assert {"mcp_url", "server_url", "issuer", "protected_resource_metadata"} & keys(
        manifest
    ) == set()
    assert "example.invalid" not in json.dumps(manifest)
    assert "no empaquetado" in manifest["description"].casefold()
    assert "secundario" in manifest["description"].casefold()


def test_guide_cites_official_sources_and_declares_what_was_not_tested() -> None:
    assert GUIDE.is_file(), "el paquete remoto sin guía no es reproducible"
    text = GUIDE.read_text(encoding="utf-8")
    compact = " ".join(text.split())

    for url in (
        "https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp",
        "https://claude.com/docs/connectors/building/authentication.md",
        "https://claude.com/docs/connectors/custom/add-unlisted.md",
        "https://claude.com/docs/connectors/building/submission.md",
        "https://platform.claude.com/docs/en/api/ip-addresses",
        "https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt",
    ):
        assert url in compact, url

    assert "15-12-2026" in compact
    assert "un conector" in compact.casefold()
    assert "no se ha probado" in compact.casefold()
    assert "beta" in compact.casefold()
    assert "Business" in compact and "Enterprise" in compact
    assert "no está desplegado" in compact.casefold() or "no hay despliegue" in compact.casefold()
    assert (
        "no se ha publicado" in compact.casefold()
        or "no hay ningún conector publicado" in compact.casefold()
    )
