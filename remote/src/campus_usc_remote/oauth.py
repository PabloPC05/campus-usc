"""The authorization server: standard OAuth, PKCE, audience, expiration and revocation.

The endpoints themselves are the ones the maintained ``mcp`` library serves through
``create_auth_routes`` — RFC 8414 metadata, ``/authorize``, ``/token``, RFC 7591
registration and RFC 7009 revocation — so this module is the *provider* behind them, not a
second protocol implementation. What it adds is everything the specification leaves to the
server:

* only ``S256`` PKCE, enforced by the library's token handler against the challenge stored here;
* an audience: ``resource`` is required at ``/authorize`` and must be this server's, so a
  token cannot be replayed against another deployment (RFC 8707);
* scopes from a closed set, with reading as the base — there is no "everything" scope;
* short access tokens and rotating refresh tokens;
* revocation that is immediate and complete: a family dies together, and a rotated refresh
  token presented twice is treated as theft, not as a retry.

The consent step is a real two-step flow (``/authorize`` stores a pending request and redirects
to our own page; the page posts back). What it does *not* have is a real login: the identity
comes from :mod:`campus_usc_remote.identity`, and the prototype's assertion is a fictional
student picked from a list. That is the seam, and the README says so.
"""

from __future__ import annotations

import logging
import secrets
import time
from collections.abc import Callable
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit

from mcp.server.auth.provider import (
    AccessToken,
    AuthorizationCode,
    AuthorizationParams,
    AuthorizeError,
    RefreshToken,
    RegistrationError,
    TokenError,
)
from mcp.shared.auth import OAuthClientInformationFull, OAuthToken

from .config import READ_SCOPE, RemoteConfig
from .contract import Principal, PrincipalDirectory, PrincipalNotFound
from .store import AuthStore, CodeRecord, GrantStoreFull, PendingRequest, TokenPair

logger = logging.getLogger(__name__)

_MIN_REDIRECT_URIS = 1
_MAX_REDIRECT_URIS = 5
_LOOPBACK_HOSTS = frozenset({"127.0.0.1", "::1", "localhost"})


class ConsentError(ValueError):
    """The consent request is unknown, expired, already used or no longer answerable."""


def _with_query(url: str, **params: str) -> str:
    """Append query parameters to a URL that may already carry its own."""

    parts = urlsplit(url)
    query = parse_qsl(parts.query, keep_blank_values=True)
    query.extend((key, value) for key, value in params.items() if value is not None)
    return urlunsplit((parts.scheme, parts.netloc, parts.path, urlencode(query), parts.fragment))


def _redirect_uri_is_acceptable(uri: str) -> bool:
    """HTTPS, or plain HTTP only on loopback: a mobile client cannot use a custom scheme here."""

    parts = urlsplit(uri)
    if parts.scheme == "https":
        return bool(parts.hostname) and not parts.username and not parts.fragment
    if parts.scheme == "http":
        return parts.hostname in _LOOPBACK_HOSTS and not parts.username and not parts.fragment
    return False


class AuthorizationServer:
    """The provider behind the SDK's endpoints, plus the consent step the SDK leaves to us."""

    def __init__(
        self,
        config: RemoteConfig,
        store: AuthStore,
        directory: PrincipalDirectory,
        *,
        clock: Callable[[], float] = time.time,
    ) -> None:
        self._config = config
        self._store = store
        self._directory = directory
        self._clock = clock

    # -- clients (RFC 7591) -----------------------------------------------------------------

    async def get_client(self, client_id: str) -> OAuthClientInformationFull | None:
        return self._store.client(client_id)

    async def register_client(self, client_info: OAuthClientInformationFull) -> None:
        if not self._config.client_registration:
            raise RegistrationError(
                error="invalid_client_metadata",
                error_description="este servidor no admite registro dinámico de clientes",
            )
        redirect_uris = list(client_info.redirect_uris or [])
        if not _MIN_REDIRECT_URIS <= len(redirect_uris) <= _MAX_REDIRECT_URIS:
            raise RegistrationError(
                error="invalid_redirect_uri",
                error_description=(
                    f"hacen falta entre {_MIN_REDIRECT_URIS} y {_MAX_REDIRECT_URIS} "
                    "redirect_uris registradas"
                ),
            )
        if any(not _redirect_uri_is_acceptable(str(uri)) for uri in redirect_uris):
            raise RegistrationError(
                error="invalid_redirect_uri",
                error_description="las redirect_uris deben ser HTTPS (HTTP solo en loopback)",
            )
        scopes = tuple((client_info.scope or READ_SCOPE).split())
        unknown = [scope for scope in scopes if scope not in self._config.scopes]
        if unknown:
            raise RegistrationError(
                error="invalid_client_metadata",
                error_description="scopes no admitidos en este servidor",
            )
        if READ_SCOPE not in scopes:
            raise RegistrationError(
                error="invalid_client_metadata",
                error_description=f"todo cliente necesita el scope {READ_SCOPE}",
            )
        self._store.save_client(client_info)

    # -- authorization ----------------------------------------------------------------------

    async def authorize(
        self, client: OAuthClientInformationFull, params: AuthorizationParams
    ) -> str:
        if not self._config.accepts_audience(params.resource):
            # RFC 8707: the client says which resource the token is for. If it is not us, the
            # token would be a pass for somebody else's server, so there is nothing to issue.
            raise AuthorizeError(
                error="invalid_request",
                error_description=(
                    "falta resource o no es esta superficie: el token solo vale para "
                    f"{self._config.audience}"
                ),
            )
        scopes = tuple(params.scopes or (READ_SCOPE,))
        unknown = [scope for scope in scopes if scope not in self._config.scopes]
        if unknown:
            raise AuthorizeError(error="invalid_scope", error_description="scopes no admitidos")
        if READ_SCOPE not in scopes:
            raise AuthorizeError(
                error="invalid_scope", error_description=f"falta el scope base {READ_SCOPE}"
            )

        request_id = secrets.token_urlsafe(24)
        try:
            self._store.put_pending(
                PendingRequest(
                    request_id=request_id,
                    client_id=client.client_id or "",
                    client_name=client.client_name or client.client_id or "cliente sin nombre",
                    scopes=scopes,
                    resource=self._config.audience,
                    code_challenge=params.code_challenge,
                    redirect_uri=str(params.redirect_uri),
                    redirect_uri_provided_explicitly=params.redirect_uri_provided_explicitly,
                    state=params.state,
                    expires_at=self._clock() + self._config.pending_ttl,
                )
            )
        except GrantStoreFull as exc:
            # `/authorize` needs no credential: a cap is the only thing standing between one
            # anonymous client and the process's memory.
            raise AuthorizeError(
                error="temporarily_unavailable",
                error_description="demasiadas autorizaciones pendientes; inténtalo en un minuto",
            ) from exc
        return _with_query(f"{self._config.issuer_url}/consent", request_id=request_id)

    def pending(self, request_id: str) -> PendingRequest | None:
        """The consent request behind an id, without consuming it (used to render the page)."""

        # `take_pending` is single use, so peeking goes through the store's own expiry rules by
        # taking and putting back — a page reload must not be able to answer an old request
        # twice, but rendering the page must not consume it either.
        pending = self._store.take_pending(request_id)
        if pending is None:
            return None
        self._store.put_pending(pending)
        return pending

    async def complete_consent(self, request_id: str, principal: Principal | None) -> str:
        """Answer a consent request: issue a code for ``principal`` or refuse the grant."""

        pending = self._store.take_pending(request_id)
        if pending is None:
            raise ConsentError("la petición de consentimiento no existe o ha caducado")
        try:
            who = self._directory.resolve_subject(principal.subject) if principal else None
        except PrincipalNotFound:
            who = None
        if who is None:
            # The refusal still goes back to the client, with its state, and no code.
            return _with_query(
                pending.redirect_uri,
                error="access_denied",
                error_description="no se ha acreditado ninguna identidad",
                **({"state": pending.state} if pending.state else {}),
            )
        try:
            code = self._store.issue_code(
                client_id=pending.client_id,
                # The pair, not the bare id: a token is only meaningful inside its provider
                # namespace, and the registry refuses a subject it cannot split in two.
                subject=who.subject,
                scopes=pending.scopes,
                resource=pending.resource,
                code_challenge=pending.code_challenge,
                redirect_uri=pending.redirect_uri,
                redirect_uri_provided_explicitly=pending.redirect_uri_provided_explicitly,
                ttl=self._config.code_ttl,
            )
        except GrantStoreFull:
            return _with_query(
                pending.redirect_uri,
                error="temporarily_unavailable",
                error_description="demasiados códigos pendientes; inténtalo en un minuto",
                **({"state": pending.state} if pending.state else {}),
            )
        extra = {"state": pending.state} if pending.state else {}
        return _with_query(pending.redirect_uri, code=code, **extra)

    # -- authorization code exchange --------------------------------------------------------

    async def load_authorization_code(
        self, client: OAuthClientInformationFull, authorization_code: str
    ) -> AuthorizationCode | None:
        record = self._store.take_code(authorization_code)
        if record is None:
            return None
        if record.client_id != client.client_id:
            # A code is only ever exchangeable by the client it was issued to. The SDK turns a
            # missing code into `invalid_grant`, which is the answer a guessing client deserves.
            return None
        return self._sdk_code(record, authorization_code)

    async def exchange_authorization_code(
        self, client: OAuthClientInformationFull, authorization_code: AuthorizationCode
    ) -> OAuthToken:
        subject = authorization_code.subject
        if not subject or not self._config.accepts_audience(authorization_code.resource):
            raise TokenError(error="invalid_grant", error_description="código no utilizable")
        try:
            pair = self._store.issue_tokens(
                client_id=client.client_id or "",
                subject=subject,
                scopes=tuple(authorization_code.scopes),
                resource=self._config.audience,
                access_ttl=self._config.access_ttl,
                refresh_ttl=self._config.refresh_ttl,
            )
        except KeyError as exc:
            raise TokenError(error="invalid_grant", error_description="familia revocada") from exc
        logger.info("token emitido")
        return self._token_response(pair)

    # -- resource server --------------------------------------------------------------------

    async def load_access_token(self, token: str) -> AccessToken | None:
        record = self._store.access(token)
        if record is None:
            return None
        return AccessToken(
            token=token,
            client_id=record.client_id,
            scopes=list(record.scopes),
            expires_at=int(record.expires_at),
            resource=record.resource,
            subject=record.subject,
            claims={"iss": self._config.issuer_url, "aud": self._config.audience},
        )

    # -- refresh ----------------------------------------------------------------------------

    async def load_refresh_token(
        self, client: OAuthClientInformationFull, refresh_token: str
    ) -> RefreshToken | None:
        record = self._store.refresh(refresh_token)
        if record is None:
            if self._store.was_rotated(refresh_token):
                # Presented twice: the token was stolen, not mistyped. Kill the family.
                self._revoke_family_of(refresh_token, reason="refresh reutilizado")
            return None
        if record.client_id != client.client_id:
            return None
        return RefreshToken(
            token=refresh_token,
            client_id=record.client_id,
            scopes=list(record.scopes),
            expires_at=int(record.expires_at),
            resource=record.resource,
            subject=record.subject,
        )

    async def exchange_refresh_token(
        self,
        client: OAuthClientInformationFull,
        refresh_token: RefreshToken,
        scopes: list[str],
    ) -> OAuthToken:
        subject = refresh_token.subject
        if not subject:
            raise TokenError(error="invalid_grant", error_description="refresh sin principal")
        try:
            self._directory.resolve_subject(subject)
        except PrincipalNotFound as exc:
            self._revoke_family_of(refresh_token.token, reason="principal retirado")
            raise TokenError(error="invalid_grant", error_description="principal retirado") from exc
        requested = tuple(scopes or refresh_token.scopes)
        if not set(requested) <= set(refresh_token.scopes):
            raise TokenError(error="invalid_scope", error_description="scopes no concedidos")
        record = self._store.rotate_refresh(refresh_token.token)
        if record is None:
            self._revoke_family_of(refresh_token.token, reason="refresh reutilizado")
            raise TokenError(error="invalid_grant", error_description="refresh ya usado")
        try:
            pair = self._store.issue_tokens(
                client_id=record.client_id,
                subject=record.subject,
                scopes=requested,
                resource=record.resource,
                access_ttl=self._config.access_ttl,
                refresh_ttl=self._config.refresh_ttl,
                family_id=record.family_id,
            )
        except KeyError as exc:
            raise TokenError(error="invalid_grant", error_description="familia revocada") from exc
        return self._token_response(pair)

    # -- revocation (RFC 7009) --------------------------------------------------------------

    async def revoke_token(self, token: AccessToken | RefreshToken) -> None:
        if isinstance(token, RefreshToken):
            # Revoking the refresh token ends the whole family: leaving the access tokens alive
            # would mean "revoked" until they expire, which is not revocation.
            self._store.revoke_refresh(token.token)
        else:
            self._store.revoke_access(token.token)

    def revoke_principal(self, principal_key: str) -> int:
        """Sign out everywhere: every token of one principal stops working now."""

        return self._store.revoke_principal(principal_key)

    # -- helpers ----------------------------------------------------------------------------

    def _token_response(self, pair: TokenPair) -> OAuthToken:
        return OAuthToken(
            access_token=pair.access_token,
            expires_in=pair.expires_in,
            scope=" ".join(pair.scopes),
            refresh_token=pair.refresh_token,
        )

    def _sdk_code(self, record: CodeRecord, code: str) -> AuthorizationCode:
        return AuthorizationCode(
            code=code,
            scopes=list(record.scopes),
            expires_at=record.expires_at,
            client_id=record.client_id,
            code_challenge=record.code_challenge,
            redirect_uri=record.redirect_uri,
            redirect_uri_provided_explicitly=record.redirect_uri_provided_explicitly,
            resource=record.resource,
            subject=record.subject,
        )

    def _revoke_family_of(self, refresh_token: str, *, reason: str) -> None:
        record = self._store.refresh(refresh_token)
        family = record.family_id if record else None
        if family is None:
            # The record may already have been dropped by the rotation; the store keeps the
            # rotated row, so look it up through the digest-only path.
            family = self._store.family_of(refresh_token)
        if family:
            self._store.revoke_family(family)
            logger.warning("familia de tokens revocada: %s", reason)
