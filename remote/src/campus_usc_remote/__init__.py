"""Multiuser remote prototype for campus-usc: OAuth of our own, isolation, no credentials.

This package exists to answer one question with code instead of prose: what does a hosted,
multiuser deployment need so that two students never see each other, without ever holding a
university credential? It is a **prototype**: no deployment file, no CLI entry point and no
environment variable makes it reachable from the installed product, and no code path here
touches ``cv.usc.es``.

The layers, from the bottom:

* :mod:`campus_usc_remote.contract` — what a provider may ask for, and what it may never
  receive. Reads and writes are separate protocols and neither mentions a cookie, a token or
  a password.
* :mod:`campus_usc_remote.simulated` — a provider over fictional fixtures, so everything
  above can be tested without the Campus.
* :mod:`campus_usc_remote.isolation` — the principal registry and a cache whose keys are
  namespaced per principal: a lookup that does not name its principal fails closed.
* :mod:`campus_usc_remote.store` — grants and tokens kept only as SHA-256 digests.
* :mod:`campus_usc_remote.oauth` — the authorization server: registration, PKCE, audience,
  expiration, rotation and revocation.
* :mod:`campus_usc_remote.app` — the ASGI app that ties it together and refuses.

See ``README.md`` for the boundary with the other remote pieces and what is still blocked.
"""

from .config import ConfigError, RemoteConfig
from .contract import (
    Principal,
    ProviderError,
    ReadProvider,
    ResourceNotFound,
    WriteIntent,
    WriteProvider,
    WriteRefused,
)
from .isolation import PrincipalCache, PrincipalRegistry
from .oauth import AuthorizationServer
from .simulated import SimulatedReadProvider

__all__ = [
    "AuthorizationServer",
    "ConfigError",
    "Principal",
    "PrincipalCache",
    "PrincipalRegistry",
    "ProviderError",
    "ReadProvider",
    "RemoteConfig",
    "ResourceNotFound",
    "SimulatedReadProvider",
    "WriteIntent",
    "WriteProvider",
    "WriteRefused",
]
