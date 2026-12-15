"""Configuration of the prototype, read from the environment and validated closed.

The point of this module is not to be convenient: it is that a half-configured deployment
refuses to start instead of serving with a default issuer, a default audience or a wildcard
scope. Every check has the same shape — if the value is missing, ambiguous or weaker than the
prototype claims, :class:`ConfigError` is raised before any request is served.

What this module does **not** do: deploy, choose a host, or read a secret. The prototype
issues opaque tokens, so there is no signing key to configure and no key to leak.
"""

from __future__ import annotations

import json
import os
from collections.abc import Mapping
from dataclasses import dataclass, field, replace
from urllib.parse import urlparse

READ_SCOPE = "campus.lectura"
WRITE_SCOPE = "campus.escritura"
KNOWN_SCOPES = (READ_SCOPE, WRITE_SCOPE)
LOOPBACK_HOSTS = frozenset({"127.0.0.1", "::1", "localhost"})

# Bounds, not defaults: an access token that lives a month is not an access token, and an
# authorization code that lives an hour is a password.
MIN_ACCESS_TTL = 60
MAX_ACCESS_TTL = 3_600
MAX_REFRESH_TTL = 90 * 24 * 3_600
MIN_CODE_TTL = 10
MAX_CODE_TTL = 600
MIN_PENDING_TTL = 60
MAX_PENDING_TTL = 900
DEFAULT_CLIENT_SECRET_TTL = 30 * 24 * 3_600
MIN_TICKET_SECRET_CHARS = 32
MIN_PASSPHRASE_CHARS = 12

# Variables that turn a machine into something that can act as a real student. A remote
# surface must not start on such a host: not because it would read them, but because the whole
# point of this package is that there is no credential to reach. The rejected "engine" mode
# (PR #26) is exactly the failure this check prevents — a bearer token answered with the
# host's Moodle session.
FORBIDDEN_ENVIRONMENT = (
    "USC_MOODLE_SESSION",
    "USC_MOODLE_TOKEN",
    "USC_MOODLE_TOKEN_FILE",
    "USC_CREDENTIALS_FILE",
    "USC_BROWSER_PROFILE",
    "MCP_USC_STATE_SECRET",
)
ENGINE_FLAGS = (
    "REMOTE_ALLOW_ENGINE",
    "REMOTE_ENGINE_MODE",
    "MCP_USC_CONNECTOR_MODE",
    "MCP_USC_CONNECTOR_PUBLIC",
)
ENGINE_VALUES = frozenset({"engine", "motor", "real", "produccion", "1", "true", "yes", "on"})


class ConfigError(ValueError):
    """The prototype is misconfigured; it refuses to build instead of guessing."""


def _base_url(value: str, name: str) -> str:
    """An absolute base URL: HTTPS, or HTTP only on loopback, and no hidden parameters."""

    parsed = urlparse(value)
    if parsed.scheme not in {"http", "https"} or not parsed.netloc:
        raise ConfigError(f"{name} debe ser una URL absoluta")
    if parsed.username or parsed.password:
        raise ConfigError(f"{name} no puede llevar usuario ni contraseña")
    if parsed.query or parsed.fragment:
        raise ConfigError(f"{name} no puede llevar consulta ni fragmento")
    if parsed.scheme != "https" and parsed.hostname not in LOOPBACK_HOSTS:
        raise ConfigError(f"{name} debe usar HTTPS salvo en 127.0.0.1, ::1 o localhost")
    return value.rstrip("/")


def _bounded(value: str, name: str, low: int, high: int) -> int:
    try:
        number = int(value)
    except (TypeError, ValueError) as exc:
        raise ConfigError(f"{name} debe ser un número entero de segundos") from exc
    if not low <= number <= high:
        raise ConfigError(f"{name} debe estar entre {low} y {high} segundos")
    return number


def _bool(value: str, name: str) -> bool:
    normalized = value.strip().casefold()
    if normalized in {"1", "true", "yes", "on"}:
        return True
    if normalized in {"", "0", "false", "no", "off"}:
        return False
    raise ConfigError(f"{name} debe ser true o false")


@dataclass(frozen=True, slots=True)
class RemoteConfig:
    """Everything the prototype needs to state who it is and what it is willing to issue.

    ``issuer_url`` is the authorization server (ours); ``resource_url`` is the audience, the
    URL of the surface the token is good for. They must share an origin: a token minted here
    is not a pass for anywhere else, which is exactly what the MCP specification requires.
    """

    issuer_url: str
    resource_url: str
    scopes: tuple[str, ...] = (READ_SCOPE,)
    access_ttl: int = 900
    refresh_ttl: int = 30 * 24 * 3_600
    code_ttl: int = 60
    pending_ttl: int = 600
    client_registration: bool = True
    client_secret_ttl: int = DEFAULT_CLIENT_SECRET_TTL
    # Fail closed by default: nobody logs in with a synthetic identity unless the caller
    # says so explicitly, and the README says that this is a prototype seam, not a login.
    allow_simulated_identities: bool = False
    documentation_url: str | None = None
    # `memory://` or `sqlite:///ruta`. Both are one node; see state.py and REMOTO.md.
    state_url: str = "memory://"
    # Writes are off unless a deployment says so *and* provides a ticket key. With writes off
    # the catalogue still lists `preview_escritura` but it refuses: an assistant that is not
    # allowed to write must be told, not silently disobeyed.
    writes_enabled: bool = False
    ticket_secret: str | None = None
    approval_ttl: int = 120
    # Passphrases for the human approval surface, keyed by `provider/principal`. This is the
    # prototype's stand-in for a real login: without it the approval page authenticates nobody,
    # and a bearer token holder could hand itself an approval session. With `writes_enabled`
    # there must be at least one, or the server refuses to build.
    human_passwords: Mapping[str, str] = field(default_factory=dict)

    def validated(self) -> RemoteConfig:
        """Return the configuration if it is safe to run with, raise otherwise."""

        issuer = _base_url(self.issuer_url, "issuer_url")
        resource = _base_url(self.resource_url, "resource_url")
        issuer_parts = urlparse(issuer)
        resource_parts = urlparse(resource)
        if (issuer_parts.scheme, issuer_parts.netloc) != (
            resource_parts.scheme,
            resource_parts.netloc,
        ):
            raise ConfigError(
                "resource_url debe compartir origen con issuer_url: un token nuestro no vale "
                "para otro servicio"
            )

        scopes = tuple(dict.fromkeys(self.scopes))
        if not scopes:
            raise ConfigError("scopes no puede estar vacío")
        unknown = [scope for scope in scopes if scope not in KNOWN_SCOPES]
        if unknown:
            raise ConfigError(f"scopes desconoce: {', '.join(unknown)}")
        if READ_SCOPE not in scopes:
            raise ConfigError(f"scopes debe incluir {READ_SCOPE}: sin lectura no hay superficie")

        _bounded(str(self.access_ttl), "access_ttl", MIN_ACCESS_TTL, MAX_ACCESS_TTL)
        _bounded(str(self.refresh_ttl), "refresh_ttl", MIN_ACCESS_TTL, MAX_REFRESH_TTL)
        _bounded(str(self.code_ttl), "code_ttl", MIN_CODE_TTL, MAX_CODE_TTL)
        _bounded(str(self.pending_ttl), "pending_ttl", MIN_PENDING_TTL, MAX_PENDING_TTL)
        _bounded(str(self.client_secret_ttl), "client_secret_ttl", 0, MAX_REFRESH_TTL)

        documentation = self.documentation_url
        if documentation is not None:
            documentation = _base_url(documentation, "documentation_url")

        if self.writes_enabled:
            secret = (self.ticket_secret or "").strip()
            if len(secret) < MIN_TICKET_SECRET_CHARS:
                raise ConfigError(
                    "writes_enabled exige ticket_secret de al menos "
                    f"{MIN_TICKET_SECRET_CHARS} caracteres: sin clave no hay confirmaciones"
                )
            if not self.human_passwords:
                # Without an authenticated human surface, "approved by a person" would mean
                # "approved by whoever asked", which is exactly the audit finding. Fail closed.
                raise ConfigError(
                    "writes_enabled exige human_passwords: sin superficie humana autenticada "
                    "las escrituras quedan deshabilitadas"
                )
        if self.human_passwords and len((self.ticket_secret or "").strip()) < (
            MIN_TICKET_SECRET_CHARS
        ):
            # The passphrases are stored as HMACs keyed with this secret, so a copy of the state
            # is not a phrase oracle. Configuring phrases without it used to validate and then
            # fail at construction with a ValueError, which is a diagnostic that lies.
            raise ConfigError(
                "human_passwords exige un ticket_secret de al menos "
                f"{MIN_TICKET_SECRET_CHARS} caracteres: es la clave con la que se guardan las "
                "frases, y una clave corta no protege nada"
            )
        for principal_key, passphrase in self.human_passwords.items():
            if not isinstance(principal_key, str) or principal_key.count("/") != 1:
                raise ConfigError(
                    f"human_passwords usa claves provider/principal (recibido {principal_key!r})"
                )
            if not isinstance(passphrase, str) or len(passphrase.strip()) < MIN_PASSPHRASE_CHARS:
                raise ConfigError(
                    f"cada human_passwords debe tener al menos {MIN_PASSPHRASE_CHARS} caracteres"
                )
        _bounded(str(self.approval_ttl), "approval_ttl", 30, 300)
        if not self.state_url.strip():
            raise ConfigError("state_url no puede estar vacío")

        return replace(
            self,
            issuer_url=issuer,
            resource_url=resource,
            scopes=scopes,
            documentation_url=documentation,
        )

    @property
    def audience(self) -> str:
        """The token audience: the resource URL without a trailing slash."""

        return self.resource_url.rstrip("/")

    def accepts_audience(self, resource: str | None) -> bool:
        """True only for the resource this server is: no wildcard, no prefix match."""

        if not resource:
            return False
        return resource.rstrip("/") == self.audience

    @classmethod
    def from_environment(cls, environ: Mapping[str, str] | None = None) -> RemoteConfig:
        """Build a configuration from ``REMOTE_*`` variables, then validate it.

        Nothing in the installed product reads these variables: only the prototype's own
        entry point and its tests do, so an accidental deployment is an explicit decision
        instead of an inherited default.
        """

        env = os.environ if environ is None else environ
        scopes = env.get("REMOTE_SCOPES", READ_SCOPE)
        return cls(
            issuer_url=env.get("REMOTE_ISSUER_URL", "").strip(),
            resource_url=env.get("REMOTE_RESOURCE_URL", "").strip(),
            scopes=tuple(scopes.replace(",", " ").split()),
            access_ttl=_bounded(
                env.get("REMOTE_ACCESS_TTL", "900"),
                "REMOTE_ACCESS_TTL",
                MIN_ACCESS_TTL,
                MAX_ACCESS_TTL,
            ),
            refresh_ttl=_bounded(
                env.get("REMOTE_REFRESH_TTL", str(30 * 24 * 3_600)),
                "REMOTE_REFRESH_TTL",
                MIN_ACCESS_TTL,
                MAX_REFRESH_TTL,
            ),
            code_ttl=_bounded(
                env.get("REMOTE_CODE_TTL", "60"), "REMOTE_CODE_TTL", MIN_CODE_TTL, MAX_CODE_TTL
            ),
            pending_ttl=_bounded(
                env.get("REMOTE_PENDING_TTL", "600"),
                "REMOTE_PENDING_TTL",
                MIN_PENDING_TTL,
                MAX_PENDING_TTL,
            ),
            client_secret_ttl=_bounded(
                env.get("REMOTE_CLIENT_SECRET_TTL", str(DEFAULT_CLIENT_SECRET_TTL)),
                "REMOTE_CLIENT_SECRET_TTL",
                0,
                MAX_REFRESH_TTL,
            ),
            client_registration=_bool(
                env.get("REMOTE_CLIENT_REGISTRATION", "true"), "REMOTE_CLIENT_REGISTRATION"
            ),
            allow_simulated_identities=_bool(
                env.get("REMOTE_ALLOW_SIMULATED_IDENTITIES", "false"),
                "REMOTE_ALLOW_SIMULATED_IDENTITIES",
            ),
            documentation_url=env.get("REMOTE_DOCUMENTATION_URL") or None,
            state_url=env.get("REMOTE_STATE_URL", "memory://").strip(),
            writes_enabled=_bool(
                env.get("REMOTE_WRITES_ENABLED", "false"), "REMOTE_WRITES_ENABLED"
            ),
            ticket_secret=env.get("REMOTE_TICKET_SECRET") or None,
            approval_ttl=_bounded(
                env.get("REMOTE_APPROVAL_TTL", "120"), "REMOTE_APPROVAL_TTL", 30, 300
            ),
            human_passwords=_passwords(env.get("REMOTE_HUMAN_PASSWORDS", "")),
        ).validated()


def _passwords(raw: str) -> dict[str, str]:
    """`{"provider/principal": "frase"}` from the environment, refused if it is not that."""

    text = raw.strip()
    if not text:
        return {}
    try:
        decoded = json.loads(text)
    except ValueError as exc:
        raise ConfigError(
            'REMOTE_HUMAN_PASSWORDS debe ser JSON como {"provider/principal": "frase"}'
        ) from exc
    if not isinstance(decoded, dict):
        raise ConfigError("REMOTE_HUMAN_PASSWORDS debe ser un objeto JSON")
    return {str(key): str(value) for key, value in decoded.items()}


def reject_engine_environment(
    environ: Mapping[str, str] | None = None,
) -> None:
    """Refuse to build a remote surface on a host that can act as a real student.

    Two shapes of the same problem: a switch that would wire the real engine, and a credential
    that already exists in the environment. Both are errors at configuration time, so the
    failure is a refusal to start instead of a request answered with somebody's session.
    """

    env = os.environ if environ is None else environ
    present = [name for name in FORBIDDEN_ENVIRONMENT if env.get(name)]
    if present:
        raise ConfigError(
            "este servidor no arranca en un host con credenciales del Campus ("
            + ", ".join(present)
            + "): el remoto no custodia sesiones reales"
        )
    enabled = [
        name for name in ENGINE_FLAGS if (env.get(name) or "").strip().casefold() in ENGINE_VALUES
    ]
    if enabled:
        raise ConfigError(
            "este servidor no tiene modo engine: "
            + ", ".join(enabled)
            + " quedaría rechazado por diseño (acceso al motor real con identidad sintética)"
        )
