"""Microsoft's «keep me signed in» cookies, asked of Safari through the safari-use exporter.

The Campus signs in through Microsoft (Entra SSO). Safari keeps the persistent Microsoft
cookie (``ESTSAUTHPERSISTENT`` and friends), so a browser started with a copy of them gets a
Campus session with no window and no password.

Reading Safari's cookies is the job of a separate, optional program: the safari-use
exporter, a LaunchAgent that answers on a Unix socket and shows the person a native
«Permitir / Denegar» alert on every request. This module is only its client:

* one JSON line out: ``{"v":1,"domains":[...],"purpose":"..."}``;
* one JSON line back: ``{"ok":true,"storageState":{"cookies":[...],"origins":[]}}`` or
  ``{"ok":false,"error":"denied_by_user|cannot_read|domain_not_allowed|..."}``.

Cookie values are secrets: they are returned to the caller (to be put in a browser's memory)
and never written, logged or put in an error message from here.
"""

from __future__ import annotations

import asyncio
import contextlib
import json
import os
import stat
import time
from pathlib import Path
from typing import Any

from .campus import CampusError

SOCKET_ENV = "CAMPUS_SAFARI_SOCKET"  # a different socket (tests, another install)
DISABLE_ENV = "CAMPUS_SIN_SAFARI"  # 1: never ask Safari for anything
DOMAINS = ("microsoftonline.com",)
PURPOSE = "campus: renovar la sesión del Campus Virtual"
ASK_TIMEOUT = 75.0  # the exporter's own alert gives up (denies) after 60 s
CONNECT_TIMEOUT = 5.0
_SAMESITE = {"strict": "Strict", "lax": "Lax", "none": "None"}


class SafariCookiesError(CampusError):
    """Safari's cookies could not be had. ``code`` says why, for the caller's wording.

    Codes: ``unavailable`` (no exporter answering), ``denied_by_user``, ``cannot_read``,
    ``domain_not_allowed``, ``no_cookies`` (Safari has no Microsoft session), ``bad_response``,
    ``no_browser`` (Playwright's WebKit is missing) and ``sso_incomplete`` (the cookies were
    given but Microsoft still wanted a person).
    """

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code


_MESSAGES = {
    "denied_by_user": (
        "Dijiste que no (o no contestaste a tiempo) en el aviso de Safari: no se usó tu sesión "
        "de Microsoft."
    ),
    "cannot_read": (
        "El exportador no pudo leer las cookies de Safari (¿tiene acceso total al disco?)."
    ),
    "domain_not_allowed": "El exportador no tiene permitido microsoftonline.com.",
    "allowlist_invalid": "La lista de dominios permitidos del exportador no es válida.",
    "bad_request": "El exportador no entendió la petición.",
}


def socket_path() -> Path:
    override = os.environ.get(SOCKET_ENV, "").strip()
    if override:
        return Path(override).expanduser()
    return Path.home() / "Library" / "Application Support" / "safari-use" / "exporter.sock"


def disabled() -> bool:
    """CAMPUS_SIN_SAFARI=1 (or «si», «true»): never ask Safari."""

    return os.environ.get(DISABLE_ENV, "").strip().casefold() in {"1", "true", "yes", "si", "sí"}


def available() -> bool:
    """Whether Safari's cookies can be asked for: not disabled, and an exporter socket exists."""

    if disabled() or not hasattr(asyncio, "open_unix_connection"):
        return False
    try:
        return stat.S_ISSOCK(socket_path().stat().st_mode)
    except OSError:
        return False


def _playwright_cookie(cookie: Any, now: float) -> dict[str, Any] | None:
    """One cookie of the exporter's answer in Playwright's shape, or None if it is not a
    usable Microsoft cookie (wrong domain, malformed, already expired)."""

    if not isinstance(cookie, dict):
        return None
    name, value, domain = cookie.get("name"), cookie.get("value"), cookie.get("domain")
    if not (isinstance(name, str) and isinstance(value, str) and isinstance(domain, str)):
        return None
    host = domain.lstrip(".").casefold()
    if not any(host == base or host.endswith("." + base) for base in DOMAINS):
        return None  # only what was asked for ever reaches the browser
    expires = cookie.get("expires")
    if not isinstance(expires, (int, float)) or isinstance(expires, bool) or expires <= 0:
        expires = -1  # a session cookie
    elif expires < now:
        return None
    path = cookie.get("path")
    same_site = _SAMESITE.get(str(cookie.get("sameSite") or "").casefold(), "None")
    return {
        "name": name,
        "value": value,
        "domain": domain,
        "path": path if isinstance(path, str) and path else "/",
        "expires": expires,
        "httpOnly": bool(cookie.get("httpOnly")),
        "secure": bool(cookie.get("secure")),
        "sameSite": same_site,
    }


def parse_answer(line: bytes, now: float | None = None) -> dict[str, Any]:
    """The exporter's answer line → a Playwright ``storageState``, or SafariCookiesError."""

    try:
        answer = json.loads(line)
    except ValueError:
        raise SafariCookiesError(
            "bad_response", "El exportador de Safari contestó algo que no entiendo."
        ) from None
    if not isinstance(answer, dict):
        raise SafariCookiesError(
            "bad_response", "El exportador de Safari contestó algo que no entiendo."
        )
    if not answer.get("ok"):
        code = str(answer.get("error") or "bad_response")
        # Only the error code is used: free text from the exporter is never echoed.
        raise SafariCookiesError(
            code if code in _MESSAGES else "bad_response",
            _MESSAGES.get(code, "El exportador de Safari no pudo darme las cookies."),
        )
    state = answer.get("storageState")
    raw = state.get("cookies") if isinstance(state, dict) else None
    now = time.time() if now is None else now
    cookies = [c for c in (_playwright_cookie(c, now) for c in raw or []) if c]
    if not cookies:
        raise SafariCookiesError(
            "no_cookies", "Safari no tiene guardada una sesión de Microsoft (¿no la has abierto?)."
        )
    return {"cookies": cookies, "origins": []}


async def request_microsoft_state(
    path: Path | None = None, *, timeout: float = ASK_TIMEOUT
) -> dict[str, Any]:
    """Asks the exporter for Microsoft's cookies; the person answers its alert.

    Returns a Playwright ``storageState`` with only ``microsoftonline.com`` cookies. Raises
    :class:`SafariCookiesError` when there is no exporter, the person says no, and so on.
    """

    target = path or socket_path()
    request = json.dumps(
        {"v": 1, "domains": list(DOMAINS), "purpose": PURPOSE}, ensure_ascii=False
    ).encode()
    unavailable = SafariCookiesError(
        "unavailable", "El exportador de Safari no está en marcha (safari-use)."
    )
    try:
        # A cookie jar is bigger than asyncio's 64 KiB default line limit.
        reader, writer = await asyncio.wait_for(
            asyncio.open_unix_connection(str(target), limit=8 * 1024 * 1024), CONNECT_TIMEOUT
        )
    except (OSError, TimeoutError, AttributeError, NotImplementedError):
        raise unavailable from None
    try:
        writer.write(request + b"\n")
        await writer.drain()
        line = await asyncio.wait_for(reader.readline(), timeout)
    except TimeoutError:
        raise SafariCookiesError(
            "denied_by_user", "Safari no contestó a tiempo: no se usó tu sesión de Microsoft."
        ) from None
    except (OSError, ValueError):  # connection dropped, or an absurdly long line
        raise unavailable from None
    finally:
        writer.close()
        with contextlib.suppress(OSError):
            await writer.wait_closed()
    if not line.strip():
        raise unavailable
    return parse_answer(line)
