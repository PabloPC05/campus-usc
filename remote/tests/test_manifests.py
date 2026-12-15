"""The example manifests: one server, one OAuth, and the catalogue they promise.

A manifest is documentation that a program reads, so it gets a test. Three properties matter,
and each one is a way a unified gateway stops being unified:

* **one server** — two `mcpServers` entries is two surfaces to authenticate, and the weaker one
  becomes the way in;
* **OAuth, never `none`** on a protected resource — a package that says `none` over `/mcp` will
  fail at the first call, or invite somebody to remove the authentication;
* **the promise matches the catalogue** — every tool the manifest lists exists, and no manifest
  mentions an approval tool, because approving is not a tool.
"""

from __future__ import annotations

import json
from pathlib import Path

from campus_usc_remote.gateway import TOOLS

MANIFESTS = Path(__file__).resolve().parents[1] / "manifiestos"


def _load(name: str) -> dict:
    return json.loads((MANIFESTS / name).read_text(encoding="utf-8"))


def test_the_connector_describes_one_resource_and_one_issuer() -> None:
    manifest = _load("connector.json")
    assert manifest["transport"] == "streamable-http"
    assert manifest["mcp_path"] == "/mcp"
    assert manifest["mcp_url"].endswith("/mcp")
    auth = manifest["auth"]
    assert auth["type"] == "oauth_dcr"
    assert auth["pkce"] == "S256"
    assert auth["client_type"] == "public"
    assert auth["resource_parameter_required"] is True
    # One issuer, and it is the same origin as the resource: a token ours is not a pass anywhere.
    assert auth["issuer"].split("://")[1] == manifest["mcp_url"].split("://")[1].split("/")[0]
    assert auth["protected_resource_metadata"].endswith("/.well-known/oauth-protected-resource/mcp")
    assert auth["authorization_server_metadata"].endswith("/.well-known/oauth-authorization-server")


def test_no_manifest_carries_a_client_secret_or_a_real_host() -> None:
    for name in ("connector.json", "mcp.json"):
        text = (MANIFESTS / name).read_text(encoding="utf-8")
        assert "client_secret" not in text
        assert "cv.usc.es" not in text
        assert "usc.gal" not in text
        # Reserved for examples, so a copy of these files can never resolve to anything.
        assert "example.invalid" in text


def test_the_connector_lists_exactly_the_catalogue() -> None:
    manifest = _load("connector.json")
    listed = {tool["name"] for tool in manifest["tools"]}
    assert listed == set(TOOLS)


def test_the_connector_says_approving_is_not_a_tool() -> None:
    manifest = _load("connector.json")
    assert manifest["writes"]["requires_human_approval"] is True
    assert "aprobar" in manifest["not_tools"]
    assert not [name for name in manifest["not_tools"] if name in TOOLS]


def test_the_openai_package_points_at_the_same_single_gateway() -> None:
    manifest = _load("mcp.json")
    servers = manifest["mcpServers"]
    assert len(servers) == 1, "un paquete con dos servidores es dos superficies de identidad"
    ((name, server),) = servers.items()
    assert name == "campus-remoto"
    assert server["type"] == "streamable-http"
    assert server["url"].endswith("/mcp")
    auth = server["extensions"]["com.openai"]["auth"]
    assert auth["type"] == "oauth", "auth 'none' sobre un recurso protegido es una incoherencia"
    assert auth["pkce"] == "S256"
    assert auth["registrationUrl"].endswith("/register")
    assert auth["resourceMetadataUrl"].endswith("/.well-known/oauth-protected-resource/mcp")
    assert set(auth["scopes"]) <= {"campus.lectura", "campus.escritura"}


def test_both_manifests_name_the_same_host_and_scope_set() -> None:
    connector = _load("connector.json")
    package = _load("mcp.json")
    package_url = package["mcpServers"]["campus-remoto"]["url"]
    assert package_url == connector["mcp_url"]
    assert set(connector["auth"]["scopes"]) == {
        "campus.lectura",
        "campus.escritura",
    }


def test_the_connector_declares_the_limits_instead_of_promising_more() -> None:
    manifest = _load("connector.json")
    limits = manifest["limits"]
    assert "un nodo" in limits["state"]
    assert limits["real_access"].startswith("no")
    assert limits["engine_mode"].startswith("no existe")
    assert manifest["synthetic"] is True
