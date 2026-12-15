"""What the onboarding screen says, with no window, no keyring and no Campus.

Every input here is an invented ``capabilities()`` dictionary or an invented ``LoginResult``;
the point is that the wording and the offered buttons follow the #17 decisions: no password
field, no paste-a-session button by default, only ``no_browser`` proposes a download, and
academic writes are shown as off.
"""

from __future__ import annotations

import pytest
from campus_usc_core import onboarding
from campus_usc_core.onboarding import presenter


def _capabilities(**overrides: object) -> dict[str, object]:
    base: dict[str, object] = {
        "window": True,
        "system_browser": "chrome",
        "bundled_browser": False,
        "screen": True,
        "headless": True,
        "safari_exporter": False,
        "safari_allowed": False,
        "profile_remembers": False,
        "silent_retry_pending": False,
        "window_unavailable": "",
        "methods": ["browser_window", "silent_renewal", "moodle_http_session"],
        "session": {"present": False, "credential": "none", "generation": {}},
    }
    base.update(overrides)
    return base


def test_a_ready_computer_offers_the_login_button_and_no_other_way():
    view = presenter.screen(_capabilities())
    assert view["state"] == "ready"
    assert view["primary"] == {"action": "log_in", "text": "Entrar en el Campus"}
    assert [button["action"] for button in view["secondary"]] == []
    assert "nunca aquí" in view["explanation"]
    assert "primera vez" in " ".join(view["notices"])


def test_a_computer_that_remembers_the_account_says_it_will_try_without_a_window():
    view = presenter.screen(_capabilities(profile_remembers=True, silent_retry_pending=True))
    notices = " ".join(view["notices"])
    assert "ya entró antes" in notices
    assert "falló hace poco" in notices


def test_without_a_screen_nothing_proposes_a_download():
    capabilities = _capabilities(window=False, screen=False, window_unavailable="no_screen")
    view = presenter.screen(capabilities)
    assert view["state"] == "no_screen"
    assert view["primary"] is None
    assert all("descargar" not in button["text"].casefold() for button in view["secondary"])
    assert "no tiene pantalla" in " ".join(view["notices"])


def test_without_a_browser_the_only_button_downloads_the_login_browser():
    view = presenter.screen(
        _capabilities(window=False, bundled_browser=False, window_unavailable="no_browser")
    )
    assert view["state"] == "no_browser"
    assert view["primary"]["action"] == "install_browser"
    assert "160 MB" in " ".join(view["notices"])


def test_safari_appears_only_when_the_env_and_the_exporter_allow_it():
    without = presenter.screen(_capabilities())
    assert "use_safari" not in [button["action"] for button in without["secondary"]]
    blocked = presenter.screen(_capabilities(safari_exporter=True, safari_allowed=False))
    assert "use_safari" not in [button["action"] for button in blocked["secondary"]]
    allowed = presenter.screen(_capabilities(safari_exporter=True, safari_allowed=True))
    assert "use_safari" in [button["action"] for button in allowed["secondary"]]


def test_a_stored_session_is_connected_with_its_own_row_and_its_own_logout():
    view = presenter.screen(
        _capabilities(session={"present": True, "credential": "keyring", "generation": {}})
    )
    assert view["campus_state"] == "connected"
    assert view["primary"] == {"action": "done", "text": "Hecho"}
    assert "log_out" in [button["action"] for button in view["secondary"]]
    campus = view["connections"][0]
    assert campus["id"] == "campus" and campus["state"] == "connected"
    assert "Conectado" in campus["value"]


@pytest.mark.parametrize(
    ("state", "expected"),
    [
        ("disconnected", "Sin conexión"),
        ("connecting", "Conectando"),
        ("connected", "Conectado"),
        ("expired", "caducada"),
        ("reconnecting", "Reconectando"),
        ("error", "No se pudo conectar"),
    ],
)
def test_every_campus_state_has_its_row(state: str, expected: str):
    row = presenter.connection_rows(campus_state=state)[0]
    assert row["state"] == state
    assert expected in row["value"]


def test_a_busy_state_says_wait_and_offers_no_primary_button():
    for state in ("connecting", "reconnecting"):
        view = presenter.screen(_capabilities(), campus_state=state)
        assert view["state"] == "busy"
        assert view["primary"] is None
        assert "intento en marcha" in " ".join(view["notices"])


def test_an_expired_session_offers_entering_again_and_the_remembered_account():
    view = presenter.screen(_capabilities(profile_remembers=True), campus_state="expired")
    assert view["primary"] == {"action": "log_in", "text": "Entrar en el Campus"}
    actions = [button["action"] for button in view["secondary"]]
    assert "reconnect" in actions


def test_an_error_state_does_not_offer_the_safari_shortcut():
    view = presenter.screen(
        _capabilities(safari_exporter=True, safari_allowed=True), campus_state="error"
    )
    assert view["primary"]["action"] == "log_in"
    assert "use_safari" in [button["action"] for button in view["secondary"]]


def test_the_two_connections_are_two_independent_rows_and_the_mail_has_no_button():
    view = presenter.screen(_capabilities(), campus_state="connected", email_state="unavailable")
    rows = {row["id"]: row for row in view["connections"]}
    assert set(rows) == {"campus", "email"}
    assert rows["email"]["external"] is True
    assert "opcional" in rows["email"]["value"].casefold()
    assert "asistente de correo" in rows["email"]["detail"]
    assert all("mail" not in button["action"] for button in view["secondary"])
    assert all("correo" not in button["text"].casefold() for button in view["secondary"])


def test_the_mail_state_never_changes_the_campus_row():
    for email_state in ("unavailable", "connected", "expired", "error"):
        view = presenter.screen(_capabilities(), campus_state="connected", email_state=email_state)
        assert view["connections"][0]["state"] == "connected"
        assert view["connections"][1]["state"] == email_state


def test_the_identity_is_only_shown_when_the_campus_is_connected():
    connected = presenter.connection_rows(campus_state="connected", identity="Ada")[0]
    disconnected = presenter.connection_rows(campus_state="disconnected", identity="Ada")[0]
    assert "Ada" in connected["value"]
    assert "Ada" not in disconnected["value"]


def test_pasting_a_session_is_not_offered_by_default_but_the_cli_can_ask_for_it():
    default = presenter.screen(_capabilities())
    assert "paste_session" not in [button["action"] for button in default["secondary"]]
    explicit = presenter.screen(_capabilities(), allow_paste=True)
    assert "paste_session" in [button["action"] for button in explicit["secondary"]]


@pytest.mark.parametrize("enabled", [False, True])
def test_academic_writes_are_described_and_off_by_default(enabled: bool):
    view = presenter.screen(_capabilities(), writes_enabled=enabled)
    assert view["writes"]["enabled"] is enabled
    assert view["writes"]["title"]
    assert view["writes"]["detail"]
    if not enabled:
        assert "desactivadas" in view["writes"]["title"].casefold()
        assert "no se toca" in view["writes"]["detail"].casefold()


def test_the_default_writes_state_is_off_without_arguments():
    assert presenter.writes_state()["enabled"] is False
    assert presenter.writes_state(enabled=True)["enabled"] is True


@pytest.mark.parametrize(
    ("event", "expected"),
    [
        ("renewing", "Probando la cuenta"),
        ("safari", "navegador que usas a diario"),
        ("safari_failed", "se abre la ventana oficial"),
        ("window", "web oficial de la USC"),
        ("brand_new_event", "Paso: brand_new_event"),
    ],
)
def test_every_event_has_words_and_a_new_one_is_not_swallowed(event: str, expected: str):
    assert expected in presenter.event_text(event)


def test_the_event_detail_is_one_line_and_bounded():
    text = presenter.event_text("window", "  dos\n\npalabras  " + "x" * 500)
    assert "dos palabras" in text
    assert "\n" not in text
    assert len(text) < 300


def test_the_summary_copies_only_the_contract_and_never_a_secret():
    summary = presenter.result_summary(
        {
            "method": "browser_window",
            "user_name": "Ada",
            "identity_known": True,
            "credential": "keyring",
            "generation": {"epoch": 3, "local": 1},
            "renewed": False,
            "moodle-session": "MoodleSession=no-debe-salir",
            "cookie": "MoodleSession=no-debe-salir",
        }
    )
    assert summary["title"] == "Sesión iniciada: Ada"
    assert "no-debe-salir" not in repr(summary)
    assert set(summary) == {
        "title",
        "detail",
        "method",
        "credential",
        "identity_known",
        "renewed",
        "generation",
    }


def test_a_summary_without_identity_says_so_instead_of_inventing_a_name():
    summary = presenter.result_summary({"method": "silent_renewal", "identity_known": False})
    assert summary["title"] == "Sesión iniciada"
    assert "no se sabe de quién" in summary["detail"]


def test_an_unknown_credential_store_is_reported_as_none():
    summary = presenter.result_summary({"method": "browser_window", "credential": "cookie-copy"})
    assert summary["credential"] == "none"


@pytest.mark.parametrize(
    ("code", "fix"),
    [
        ("no_browser", "descargar_navegador"),
        ("no_screen", None),
        ("needs_person", "abrir_ventana"),
        ("timed_out", "reintentar"),
        ("window_failed", "reintentar"),
        ("cancelled", "reintentar"),
        ("keyring_unavailable", None),
        ("browser_install_failed", "reintentar"),
        ("safari_missing_export", "open_window"),
        ("safari_denied", "open_window"),
        ("algo_nuevo", "reintentar"),
    ],
)
def test_each_failure_says_what_to_do(code: str, fix: str | None):
    failure = presenter.failure(code)
    assert failure["code"] == code
    assert failure["title"] and failure["explanation"]
    assert failure["fix"] == fix
    # Only `no_browser` *proposes* a download; a failed download can only say it failed.
    assert (failure["fix"] == "descargar_navegador") is (code == "no_browser")


def test_the_keyring_failure_does_not_suggest_saving_a_file_instead():
    failure = presenter.failure("keyring_unavailable")
    assert "archivo de texto" in failure["explanation"]
    assert "descargar" not in failure["explanation"].casefold()


@pytest.mark.parametrize("minutes", [0, 121, -5, 15.5, True])
def test_login_options_reject_minutes_outside_the_contract(minutes: object):
    with pytest.raises(ValueError):
        presenter.login_options(minutes=minutes)  # type: ignore[arg-type]


def test_login_options_never_turn_on_headless_and_only_pass_an_explicit_safari():
    options = presenter.login_options(minutes=20, has_person=True, safari=False)
    assert options == {"interactive": True, "minutes": 20, "headless": False, "safari": False}
    assert presenter.login_options(safari=True)["safari"] is True


def test_a_plaintext_session_is_flagged_only_when_the_keyring_is_required():
    session = {"present": True, "credential": "private_file", "generation": {}}
    assert presenter.plaintext_alert(session, require_keyring=True)
    assert presenter.plaintext_alert(session, require_keyring=False) == []
    keyring = {"present": True, "credential": "keyring", "generation": {}}
    assert presenter.plaintext_alert(keyring, require_keyring=True) == []


def test_the_package_exposes_the_same_four_pieces():
    assert onboarding.screen is presenter.screen
    assert onboarding.failure is presenter.failure
    assert onboarding.writes_state is presenter.writes_state


def test_a_machine_with_no_window_or_no_screen_is_an_error_state_not_connected():
    """What headless Linux reports: the launcher refuses to open, and the state says why."""

    for capabilities in (
        _capabilities(window=False, window_unavailable="no_browser"),
        _capabilities(screen=False, window_unavailable="no_screen"),
    ):
        view = presenter.screen(capabilities)
        assert view["campus_state"] == "error"
        assert view["connections"][0]["state"] == "error"
        assert view["connections"][1]["state"] == "unavailable"
