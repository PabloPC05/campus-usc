"""A new Campus session from the Microsoft cookies of your Safari, with no window.

Opt-in by presence: it needs the safari-use exporter (see :mod:`.safari_cookies`) and the
bundled Playwright (extra ``browser-auth``). Where either is missing, or the person turned
it off (``CAMPUS_SIN_SAFARI=1``), :func:`available` says so and the usual login follows.

What happens, in this order:

1. the exporter asks the person «Permitir / Denegar» and answers with Microsoft's cookies;
2. they go into a **fresh, throwaway** headless WebKit context: in memory only, never into
   ``USC_BROWSER_PROFILE`` and never to disk or a log;
3. that context opens the Campus's Microsoft sign-in; Microsoft recognises the persistent
   cookie and sends it back to Moodle, which issues a ``MoodleSession``;
4. the ``MoodleSession`` is harvested and stored exactly like every other login's (system
   keyring), and the context, cookies included, is closed.

If Microsoft still wants a person (the cookies expired, a new MFA is due), nothing is stored
and :class:`SafariCookiesError` (``sso_incomplete``) says so: the visible window comes next.
"""

from __future__ import annotations

import time
from pathlib import Path
from typing import Any

from . import safari_cookies
from .campus import CampusError, _harvest_moodle_session
from .credentials import CredentialStore
from .safari_cookies import SafariCookiesError
from .session_auth import SESSION_CREDENTIAL_NAME
from .settings import Settings

SIGN_IN_TIMEOUT = 45  # seconds for Microsoft + Moodle to hand the session over

available = safari_cookies.available
disabled = safari_cookies.disabled


async def _sign_in_with(state: dict[str, Any], settings: Settings, timeout: int) -> str:
    """The MoodleSession a throwaway headless WebKit gets when it starts with ``state``."""

    try:
        from playwright.async_api import async_playwright
    except ImportError as exc:
        raise SafariCookiesError(
            "no_browser",
            "Para usar tu sesión de Safari hace falta el navegador incluido: "
            "uv tool install --reinstall 'campus-usc[navegador]'.",
        ) from exc
    deadline = time.monotonic() + timeout
    try:
        async with async_playwright() as playwright:
            try:
                browser = await playwright.webkit.launch(headless=True)
            except Exception as exc:  # WebKit was never downloaded on this machine
                raise SafariCookiesError(
                    "no_browser",
                    "Falta el WebKit de Playwright para usar tu sesión de Safari "
                    "(python -m playwright install webkit).",
                ) from exc
            try:
                # No user_data_dir: a non-persistent context lives in memory alone.
                context = await browser.new_context(storage_state=state)
                try:
                    return await _harvest_moodle_session(
                        context,
                        settings,
                        deadline=deadline,
                        timeout=timeout,
                        give_up_when_asked=True,
                    )
                finally:
                    await context.close()
            finally:
                await browser.close()
    except (CampusError, TimeoutError):
        raise
    except Exception as exc:
        raise CampusError("No se pudo abrir el Campus con tu sesión de Safari.") from exc


async def renew_session_from_safari(
    settings: Settings, timeout: int = SIGN_IN_TIMEOUT, *, path: Path | None = None
) -> bool:
    """True once a new Campus session (from Safari's Microsoft cookies) is stored.

    Raises :class:`SafariCookiesError` saying why not (no exporter, the person denied it,
    Safari has no session, Microsoft still wanted a person…): the caller falls back to the
    usual login. Nothing is stored unless Moodle accepts the session as logged in.
    """

    state = await safari_cookies.request_microsoft_state(path)
    session_cookie = await _sign_in_with(state, settings, timeout)
    del state  # the Microsoft cookies are not needed any more
    if not session_cookie:
        raise SafariCookiesError(
            "sso_incomplete",
            "Con tu sesión de Safari, Microsoft aún pide algo (¿caducó o hace falta el móvil?).",
        )
    CredentialStore().set(SESSION_CREDENTIAL_NAME, session_cookie)
    return True
