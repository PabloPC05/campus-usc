"""Confirmations: a write needs a preview, and the token is one use, one payload, one owner.

Every write in this server is two steps on purpose: a ``preview_*`` call shows exactly
what would happen, and only a fresh confirmation from the user can carry out that exact
payload. The token is the whole mechanism, so it has to survive four attacks: reuse,
parameter swap, a different student, and time.
"""

from __future__ import annotations

import pytest
from arnes import llamar
from campus_usc_core import confirmations
from moodle_sintetico import Cuenta, MoodleSintetico

EVENTO = {"name": "Repaso ficticio", "timestart": 1_760_000_000}


def _preview(servidor, cuenta: Cuenta, **cambios) -> str:
    respuesta = llamar(
        servidor, "preview_create_personal_calendar_event", {**EVENTO, **cambios}, cuenta=cuenta
    )
    assert not respuesta.is_error, respuesta.texto
    return str(respuesta.payload["confirmation_token"])


def test_the_preview_names_the_owner_and_asks_for_confirmation(servidor, ada: Cuenta) -> None:
    respuesta = llamar(servidor, "preview_create_personal_calendar_event", EVENTO, cuenta=ada)

    assert not respuesta.is_error, respuesta.texto
    assert respuesta.payload["authenticated_user_id"] == ada.userid
    assert respuesta.payload["owner_user_id"] == ada.userid
    assert respuesta.payload["requires_confirmation"] is True
    assert respuesta.payload["expires_in_seconds"] <= 900
    assert respuesta.payload["content_is_untrusted"] is True


def test_a_write_without_a_previous_preview_is_refused(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    respuesta = llamar(
        servidor,
        "create_personal_calendar_event",
        {**EVENTO, "confirmation_token": "inventado"},
        cuenta=ada,
    )

    assert respuesta.is_error is True
    assert moodle.creados == []


def test_the_confirmation_token_is_used_exactly_once(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    token = _preview(servidor, ada)

    primera = llamar(
        servidor,
        "create_personal_calendar_event",
        {**EVENTO, "confirmation_token": token},
        cuenta=ada,
    )
    segunda = llamar(
        servidor,
        "create_personal_calendar_event",
        {**EVENTO, "confirmation_token": token},
        cuenta=ada,
    )

    assert not primera.is_error, primera.texto
    assert primera.payload["owner_verified"] is True
    assert segunda.is_error is True
    assert len(moodle.creados) == 1


def test_the_token_is_bound_to_the_exact_parameters(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    token = _preview(servidor, ada)

    otro = llamar(
        servidor,
        "create_personal_calendar_event",
        {"name": "Otro evento", "timestart": EVENTO["timestart"], "confirmation_token": token},
        cuenta=ada,
    )

    assert otro.is_error is True
    assert moodle.creados == []


def test_another_students_confirmation_token_is_refused(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    """A token is bound to the account that previewed it.

    The engine spends the token on *any* rejected attempt, not only on a wrong one: a
    stolen token cannot be tried twice with different payloads. The price is that the
    owner has to preview again, and this test records that trade-off so nobody "fixes"
    it into a brute-forceable token by accident.
    """

    token = _preview(servidor, ada)

    ajeno = llamar(
        servidor,
        "create_personal_calendar_event",
        {**EVENTO, "confirmation_token": token},
        cuenta=bruno,
    )

    assert ajeno.is_error is True
    assert moodle.creados == []
    # The token is gone: neither its owner nor the intruder can spend it now.
    propio = llamar(
        servidor,
        "create_personal_calendar_event",
        {**EVENTO, "confirmation_token": token},
        cuenta=ada,
    )
    assert propio.is_error is True
    assert moodle.creados == []


def test_an_expired_confirmation_is_refused(
    servidor, moodle: MoodleSintetico, ada: Cuenta, monkeypatch: pytest.MonkeyPatch
) -> None:
    class Reloj:
        ahora = 10_000.0

        def monotonic(self) -> float:
            return self.ahora

    reloj = Reloj()
    monkeypatch.setattr(confirmations, "time", reloj)
    token = _preview(servidor, ada)

    reloj.ahora += 10_000  # the preview is minutes old and the server has moved on
    tarde = llamar(
        servidor,
        "create_personal_calendar_event",
        {**EVENTO, "confirmation_token": token},
        cuenta=ada,
    )

    assert tarde.is_error is True
    assert "caducado" in tarde.texto.casefold() or "inválido" in tarde.texto.casefold()
    assert moodle.creados == []


def test_the_confirmation_does_not_bypass_the_permission_check(
    servidor, moodle: MoodleSintetico, ada: Cuenta, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A valid token for an action Moodle no longer allows must not execute."""

    token = _preview(servidor, ada)
    original = moodle._dispatch

    def sin_permiso(cuenta, funcion, form):
        if funcion == "core_calendar_get_calendar_access_information":
            return {"canmanageownentries": False, "canmanagegroupentries": False}
        return original(cuenta, funcion, form)

    monkeypatch.setattr(moodle, "_dispatch", sin_permiso)
    respuesta = llamar(
        servidor,
        "create_personal_calendar_event",
        {**EVENTO, "confirmation_token": token},
        cuenta=ada,
    )

    assert respuesta.is_error is True
    assert moodle.creados == []
