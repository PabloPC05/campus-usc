"""Verification of a bearer token before any provider code runs.

One asymmetry is deliberate: every failure answers ``None``. A verifier that distinguishes
"expired" from "made up" from "wrong audience" in its response is a small oracle, and the
caller (the SDK's bearer middleware) already answers 401 with the same message either way. The
reason stays in this process's log, without the token.
"""

from __future__ import annotations

import logging

from mcp.server.auth.provider import AccessToken, TokenVerifier

from .config import RemoteConfig
from .contract import PrincipalDirectory, PrincipalNotFound
from .oauth import AuthorizationServer

logger = logging.getLogger(__name__)


class PrincipalTokenVerifier(TokenVerifier):
    """Accepts a token only if it is live, ours, and belongs to a principal we still know."""

    def __init__(
        self, server: AuthorizationServer, config: RemoteConfig, directory: PrincipalDirectory
    ) -> None:
        self._server = server
        self._config = config
        self._directory = directory

    async def verify_token(self, token: str) -> AccessToken | None:
        try:
            access = await self._server.load_access_token(token)
        except Exception:  # a verifier must never turn a bad token into a 500 with a traceback
            logger.warning("token no verificable")
            return None
        if access is None:
            return None
        if not self._config.accepts_audience(access.resource):
            logger.warning("token con audiencia ajena rechazado")
            return None
        if not access.scopes:
            logger.warning("token sin scopes rechazado")
            return None
        if not access.subject:
            logger.warning("token sin principal rechazado")
            return None
        try:
            self._directory.resolve_subject(access.subject)
        except PrincipalNotFound:
            # Revoked principal: the token may still be live in the store, but there is nobody
            # to answer for. Fail closed here instead of at the first read.
            logger.warning("token de un principal desconocido rechazado")
            return None
        return access
