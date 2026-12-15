"""A synthetic, read-only multiuser gateway: the boundary a hosted MCP would need.

This is a **prototype**, and nothing in the project imports it: there is no CLI command, no
deployment file and no environment variable that reaches it. It exists to answer one
question with code instead of prose — can a single process serve several students over
HTTP without ever mixing them? — and to keep that answer under test while the legal and
institutional questions stay open.

What it does:

* one bearer token per synthetic account, kept only as a SHA-256 digest and shown once;
* every request is bound to its account *before* the engine sees it, through
  ``bind_request_credentials``, so the account's credential lives in a context variable
  for the duration of one request and nowhere else: no disk, no log, no other request;
* a per-account quota (requests and tool calls per window) that fails closed with 429;
* revocation is immediate: the token stops working at once, it is not merely evicted
  from a cache;
* ``/.well-known/oauth-protected-resource`` publishes the RFC 9728 metadata a standard
  client looks for, and a 401 points at it — the OAuth *of the connector*, which grants
  nothing in Moodle;
* the tool surface is the read-only set plus ``whoami``, which reports the bound account
  so a test can prove isolation without touching the network.

What it deliberately is not:

* no real OAuth: there is no authorization server, no client registration and no token
  issuance beyond the operator minting an account here. The metadata says so by omitting
  ``authorization_servers``;
* no Moodle session: credentials are synthetic strings, and the gateway never contacts
  ``cv.usc.es``;
* no shared state: quotas and accounts live in this process's memory, so a second replica
  would not know about them. A real host would need a Durable Object, Redis or a signed
  token; this prototype is not that, and says so instead of pretending.

See ``MCP_REMOTO.md`` for the design, the blocker and the cost model.
"""

from __future__ import annotations

import hashlib
import secrets
import time
from collections.abc import Callable
from dataclasses import dataclass

from campus_usc_core.request_credentials import (
    bind_request_credentials,
    current_moodle_session,
)
from mcp.server.fastmcp import FastMCP
from starlette.types import Receive, Scope, Send

# Same helper functions the production HTTP app uses: this prototype must not grow a second
# copy of the header and response logic, or its tests would stop proving anything about it.
from .http_app import (
    MCP_PATH,
    _header,
    _send_json,
    _without_sensitive_request_headers,
    build_http_server,
)
from .server import READ_ONLY

METADATA_PATH = "/.well-known/oauth-protected-resource"
HEALTH_PATH = "/healthz"
QUOTA_WINDOW_SECONDS = 60.0
_TOKEN_PREFIX = "rms_"  # recognisable on purpose: a leaked token is easy to grep for
_SCOPE = "campus.lectura"


def _digest(value: str) -> str:
    return hashlib.sha256(value.encode("utf-8")).hexdigest()


# The two headers the local HTTP transport accepts, for a server on the student's own machine.
_CREDENTIAL_HEADERS = frozenset({"x-usc-moodle-session", "x-usc-moodle-token"})


def credential_headers(scope: Scope) -> list[str]:
    """Which Campus-credential headers the request carries. Names only, never values."""

    seen: list[str] = []
    for key, _ in scope.get("headers", []):
        name = key.decode("latin-1").casefold()
        if name in _CREDENTIAL_HEADERS and name not in seen:
            seen.append(name)
    return seen


@dataclass(frozen=True, slots=True)
class Account:
    """One synthetic student: an identity, a credential, and the quota it may spend."""

    id: str
    token_digest: str
    credential: str
    requests_per_minute: int = 60
    calls_per_minute: int = 30

    @property
    def credential_fingerprint(self) -> str:
        """A short, non-reversible label for the credential: useful in logs, useless if leaked."""

        return self.credential and _digest(self.credential)[:8]


class AccountRegistry:
    """Synthetic accounts in memory, tokens shown once and stored as digests.

    There is no file and no database on purpose: an accidental restart loses every account
    rather than leaving a credential behind on a disk nobody is watching.
    """

    def __init__(self) -> None:
        self._by_digest: dict[str, Account] = {}
        self._by_id: dict[str, Account] = {}
        self._revoked: set[str] = set()

    def create(
        self,
        account_id: str,
        *,
        credential: str | None = None,
        requests_per_minute: int = 60,
        calls_per_minute: int = 30,
    ) -> str:
        """Register an account and return its token. The token is not recoverable later."""

        if account_id in self._by_id:
            raise ValueError("La cuenta ya existe")
        token = _TOKEN_PREFIX + secrets.token_urlsafe(32)
        account = Account(
            id=account_id,
            token_digest=_digest(token),
            credential=credential or "synthetic-session-" + secrets.token_urlsafe(16),
            requests_per_minute=requests_per_minute,
            calls_per_minute=calls_per_minute,
        )
        self._by_digest[account.token_digest] = account
        self._by_id[account.id] = account
        return token

    def account_for_token(self, token: str) -> Account | None:
        return self._by_digest.get(_digest(token))

    def account_for_credential(self, credential: str | None) -> Account | None:
        if not credential:
            return None
        for account in self._by_id.values():
            if account.credential == credential:
                return account
        return None

    def revoke(self, account_id: str) -> bool:
        if account_id not in self._by_id:
            return False
        self._revoked.add(account_id)
        return True

    def is_revoked(self, account_id: str) -> bool:
        return account_id in self._revoked

    def ids(self) -> tuple[str, ...]:
        return tuple(sorted(self._by_id))

    def __len__(self) -> int:
        return len(self._by_id)


class RateLimits:
    """A per-account sliding window, in this process only.

    A real host cannot keep this in memory: two replicas would each allow the full quota.
    The prototype keeps it here so the limits are testable without a database, and the
    design document names what a deployment would need instead.
    """

    def __init__(self, *, clock: Callable[[], float] = time.monotonic) -> None:
        self._clock = clock
        self._requests: dict[str, list[float]] = {}
        self._calls: dict[str, list[float]] = {}

    def _spend(self, marks: dict[str, list[float]], account: Account, quota: int) -> bool:
        now = self._clock()
        window = [
            stamp for stamp in marks.get(account.id, []) if now - stamp < QUOTA_WINDOW_SECONDS
        ]
        if len(window) >= quota:
            marks[account.id] = window
            return False
        window.append(now)
        marks[account.id] = window
        return True

    def spend_request(self, account: Account) -> bool:
        return self._spend(self._requests, account, account.requests_per_minute)

    def spend_call(self, account: Account) -> bool:
        return self._spend(self._calls, account, account.calls_per_minute)

    def forget(self, account_id: str) -> None:
        self._requests.pop(account_id, None)
        self._calls.pop(account_id, None)


def _whoami_tool(registry: AccountRegistry, limits: RateLimits):
    """The only synthetic tool: reports the account bound to *this* request."""

    def whoami() -> dict[str, object]:
        credential = current_moodle_session()
        account = registry.account_for_credential(credential)
        if account is None:
            return {"authenticated": False}
        if not limits.spend_call(account):
            return {"authenticated": True, "error": "call_quota_exhausted"}
        return {
            "authenticated": True,
            "account": account.id,
            "credential_fingerprint": account.credential_fingerprint,
            "read_only": True,
        }

    return whoami


def build_prototype_server(registry: AccountRegistry, limits: RateLimits) -> FastMCP:
    """Read-only tools plus ``whoami``; registered on a dedicated instance, not on the local one."""

    server = build_http_server(allow_writes=False)
    server.tool(name="whoami", annotations=READ_ONLY)(_whoami_tool(registry, limits))
    return server


class RemoteGateway:
    """ASGI boundary: bearer auth per account, quota, revocation and request-bound credential."""

    def __init__(
        self,
        registry: AccountRegistry,
        limits: RateLimits,
        *,
        public_resource: str,
        mcp_app: Callable[[Scope, Receive, Send], object] | None = None,
    ) -> None:
        if not public_resource.startswith("https://"):
            raise ValueError("public_resource debe ser una URL https")
        self._registry = registry
        self._limits = limits
        self._public_resource = public_resource.rstrip("/")
        self._mcp_app = mcp_app or build_prototype_server(registry, limits).streamable_http_app()

    @property
    def metadata(self) -> dict[str, object]:
        return {
            "resource": f"{self._public_resource}{MCP_PATH}",
            "bearer_methods_supported": ["header"],
            "scopes_supported": [_SCOPE],
            "resource_documentation": f"{self._public_resource}",
        }

    def _health(self) -> dict[str, object]:
        return {
            "name": "mcp-usc remote prototype",
            "status": "ok",
            "mode": "read-only",
            "accounts": len(self._registry),
            "transport": "streamable-http",
            "endpoint": MCP_PATH,
        }

    def _unauthorized(self, error: str) -> dict[str, str]:
        return {
            "WWW-Authenticate": (
                f'Bearer error="{error}", '
                f'resource_metadata="{self._public_resource}{METADATA_PATH}"'
            )
        }

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] == "lifespan":
            await self._mcp_app(scope, receive, send)  # type: ignore[misc]
            return
        if scope["type"] != "http":
            if scope["type"] == "websocket":
                await send({"type": "websocket.close", "code": 1008})
            return

        path = str(scope.get("path") or "")
        if path in {HEALTH_PATH, "/"}:
            await _send_json(scope, receive, send, self._health(), status_code=200)
            return
        if path in {METADATA_PATH, f"{METADATA_PATH}{MCP_PATH}"}:
            await _send_json(scope, receive, send, dict(self.metadata), status_code=200)
            return
        if path not in {MCP_PATH, f"{MCP_PATH}/"}:
            await _send_json(scope, receive, send, {"error": "not_found"}, status_code=404)
            return

        scheme, separator, token = _header(scope, "authorization").partition(" ")
        token = token.strip()
        if not separator or scheme.casefold() != "bearer" or not token:
            await _send_json(
                scope,
                receive,
                send,
                {"error": "unauthorized"},
                status_code=401,
                headers=self._unauthorized("invalid_request"),
            )
            return

        account = self._registry.account_for_token(token)
        if account is None or self._registry.is_revoked(account.id):
            await _send_json(
                scope,
                receive,
                send,
                {"error": "invalid_token"},
                status_code=401,
                headers=self._unauthorized("invalid_token"),
            )
            return

        if not self._limits.spend_request(account):
            await _send_json(
                scope,
                receive,
                send,
                {
                    "error": "rate_limited",
                    "message": "Cuota de peticiones agotada; espera un minuto.",
                },
                status_code=429,
                headers={"Retry-After": str(int(QUOTA_WINDOW_SECONDS))},
            )
            return

        # Closed by design, not only written down. On a computer of the student's own, the
        # engine's advice for a missing login is «open your browser and paste the session»;
        # on somebody else's server that sentence is an invitation to hand us the cookie,
        # which is the option this project discards. A request carrying one is refused with
        # a reason instead of being silently stripped, so a tired user cannot believe it
        # worked and the credential never reaches the engine.
        if credential_headers(scope):
            await _send_json(
                scope,
                receive,
                send,
                {
                    "error": "credential_header_not_accepted",
                    "message": (
                        "Este servicio no acepta la sesión del Campus en una cabecera: la "
                        "credencial solo se pega en un servidor que corra en tu propio equipo. "
                        "Aquí cada cuenta recibe la suya al darse de alta."
                    ),
                },
                status_code=400,
            )
            return

        forwarded_scope = _without_sensitive_request_headers(scope)
        if path.endswith("/"):
            forwarded_scope["path"] = MCP_PATH
            forwarded_scope["raw_path"] = MCP_PATH.encode("ascii")

        with bind_request_credentials(moodle_token=None, moodle_session=account.credential):
            await self._mcp_app(forwarded_scope, receive, send)  # type: ignore[misc]


__all__ = [
    "METADATA_PATH",
    "Account",
    "AccountRegistry",
    "RateLimits",
    "RemoteGateway",
    "build_prototype_server",
    "credential_headers",
]
