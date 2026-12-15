"""The single remote surface for campus-usc: one MCP gateway, no credentials, fictional data.

This package answers one question with code instead of prose: what does a hosted, multiuser MCP
server need so that two students never see each other, without ever holding a university
credential? It is a **prototype**: no deployment file, no CLI entry point and no environment
variable makes it reachable from the installed product, and no code path here touches
``cv.usc.es`` or ``campus_usc_core``'s service layer.

The layers, from the bottom:

* :mod:`campus_usc_remote.state` — one persistent state with transactions and expiry (memory,
  or SQLite on one node). Everything below stores its data here, so a revocation is visible to
  whatever would otherwise act on it;
* :mod:`campus_usc_remote.contract` — what a provider may ask for, and what it may never
  receive. Identity is a ``(provider, principal)`` pair; no method takes a credential;
* :mod:`campus_usc_remote.simulated` and :mod:`campus_usc_remote.provider` — reads and writes
  over fictional fixtures, with ownership and versions, and no network at all;
* :mod:`campus_usc_remote.oauth`, ``store``, ``tokens`` — the authorization server: registration,
  PKCE, audience, rotation, revocation, per-principal subjects;
* :mod:`campus_usc_remote.isolation` — the registry and a cache namespaced per principal **and**
  provider: a lookup that does not name its principal fails closed;
* :mod:`campus_usc_remote.inventory`, ``attachments``, ``tickets``, ``approvals``, ``writes`` —
  the write path: a closed action table, a signed ticket bound to one exact payload and
  attachment set, consent recorded by a human surface, and a compare-and-set application;
* :mod:`campus_usc_remote.gateway` and :mod:`campus_usc_remote.mcp_server` — one catalogue and
  one MCP surface (Streamable HTTP, official SDK);
* :mod:`campus_usc_remote.human` and ``app`` — the cookie surface that approves, and the ASGI
  assembly that keeps the two credential types apart.

See ``README.md`` for the boundary with the other remote pieces and what is still blocked.
"""

__version__ = "0.11.0"

from .approvals import Approval, ApprovalRegistry, Preview, PreviewRegistry
from .config import ConfigError, RemoteConfig, reject_engine_environment
from .contract import (
    Principal,
    ProviderError,
    ReadProvider,
    ResourceNotFound,
    parse_subject,
)
from .gateway import Gateway, GatewayError
from .human import HumanSession, HumanSessions
from .inventory import PayloadInvalid, WriteError
from .isolation import PrincipalCache, PrincipalRegistry
from .oauth import AuthorizationServer
from .provider import SimulatedWrites
from .simulated import SimulatedReadProvider
from .state import (
    InMemoryStateStore,
    SqliteStateStore,
    StateError,
    StateStore,
    open_state,
)
from .store import AuthStore
from .writes import Grant, WriteService

__all__ = [
    "Approval",
    "ApprovalRegistry",
    "AuthStore",
    "AuthorizationServer",
    "ConfigError",
    "Gateway",
    "GatewayError",
    "Grant",
    "HumanSession",
    "HumanSessions",
    "InMemoryStateStore",
    "PayloadInvalid",
    "Principal",
    "PrincipalCache",
    "PrincipalRegistry",
    "Preview",
    "PreviewRegistry",
    "ProviderError",
    "ReadProvider",
    "RemoteConfig",
    "ResourceNotFound",
    "SimulatedReadProvider",
    "SimulatedWrites",
    "SqliteStateStore",
    "StateError",
    "StateStore",
    "WriteError",
    "WriteService",
    "__version__",
    "open_state",
    "parse_subject",
    "reject_engine_environment",
]
