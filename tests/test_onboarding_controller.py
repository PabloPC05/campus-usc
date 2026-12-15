"""What a button does, driven with fakes: no window, no browser, no keyring, no Campus.

The controller is the only place where a login attempt, a logout and the explicit download of
a dependency meet the screen, so these tests follow the contract literally: the options the
ladder receives, the code each failure leaves, that nothing is stored on cancel, and that the
academic-writes switch is read, never flipped.
"""

from __future__ import annotations

import os

import pytest
from campus_usc_core import auth_flow
from campus_usc_core.credentials import CredentialStoreError
from campus_usc_core.onboarding.controller import KEYRING_ENV, Onboarding, keyring_required


def _capabilities(**overrides: object) -> dict[str, object]:
    base: dict[str, object] = {
        "window": True,
        "screen": True,
        "safari_exporter": False,
        "safari_allowed": False,
        "profile_remembers": False,
        "silent_retry_pending": False,
        "window_unavailable": "",
        "methods": ["browser_window", "silent_renewal"],
        "session": {"present": False, "credential": "none", "generation": {}},
    }
    base.update(overrides)
    return base


class FakeLogin:
    """An awaitable stand-in for ``auth_flow.log_in`` that records the options it got."""

    def __init__(self, *, result: object = None, error: BaseException | None = None) -> None:
        self.result = result
        self.error = error
        self.seen: auth_flow.LoginOptions | None = None
        self.before: object = None

    async def __call__(self, settings: object, options: auth_flow.LoginOptions) -> object:
        self.seen = options
        if callable(self.before):
            self.before(options)
        if self.error is not None:
            raise self.error
        return self.result


class FakeLogout:
    def __init__(self, *, error: BaseException | None = None) -> None:
        self.error = error
        self.calls: list[dict[str, object]] = []

    async def __call__(self, settings: object, **kwargs: object) -> dict[str, object]:
        self.calls.append(dict(kwargs))
        if self.error is not None:
            raise self.error
        return {"session_ended": True}


def _onboarding(**kwargs: object) -> Onboarding:
    defaults: dict[str, object] = {
        "capabilities": _capabilities,
        "require_keyring": False,
        "minutes": 15,
    }
    defaults.update(kwargs)
    return Onboarding(**defaults)  # type: ignore[arg-type]


def _result(**overrides: object) -> auth_flow.LoginResult:
    values: dict[str, object] = {
        "method": "browser_window",
        "user_name": "Ada",
        "identity_known": True,
        "credential": "keyring",
        "generation": {"epoch": 4, "local": 1},
    }
    values.update(overrides)
    return auth_flow.LoginResult(**values)  # type: ignore[arg-type]


def test_a_successful_login_says_who_entered_and_clears_the_busy_state():
    onboarding = _onboarding(log_in=FakeLogin(result=_result()))
    state = onboarding.log_in()
    assert state["busy"] is False
    assert state["failure"] is None
    assert state["result"]["title"] == "Sesión iniciada: Ada"
    assert state["result"]["credential"] == "keyring"
    assert state["status"] == ""


def test_the_ladder_gets_the_contract_options_and_never_headless():
    fake = FakeLogin(result=_result())
    onboarding = _onboarding(log_in=fake, minutes=20)
    onboarding.log_in()
    assert fake.seen is not None
    assert fake.seen.headless is False
    assert fake.seen.interactive is True
    assert fake.seen.minutes == 20
    assert fake.seen.safari is False
    assert callable(fake.seen.cancel)


def test_the_safari_option_only_travels_when_the_person_ticked_it():
    fake = FakeLogin(result=_result(method="safari_session"))
    onboarding = _onboarding(
        log_in=fake, capabilities=lambda: _capabilities(safari_exporter=True, safari_allowed=True)
    )
    onboarding.log_in(safari=True)
    assert fake.seen is not None and fake.seen.safari is True


def test_each_event_before_the_end_is_shown_while_waiting():
    seen: list[str] = []
    holder: dict[str, Onboarding] = {}

    def before(options: auth_flow.LoginOptions) -> None:
        options.on_event("renewing")  # type: ignore[misc]
        seen.append(holder["onboarding"]._status)
        options.on_event("window", "detalle")  # type: ignore[misc]
        seen.append(holder["onboarding"]._status)

    fake = FakeLogin(result=_result())
    fake.before = before
    onboarding = _onboarding(log_in=fake)
    holder["onboarding"] = onboarding
    state = onboarding.log_in()
    assert state["result"] is not None
    assert seen[0].startswith("Probando la cuenta")
    assert seen[1].startswith("Abriendo la web oficial") and "detalle" in seen[1]
    assert state["status"] == ""  # the waiting line goes away once the ladder ends


@pytest.mark.parametrize(
    ("error", "code"),
    [
        (auth_flow.LoginUnavailable("no_browser", "sin navegador"), "no_browser"),
        (auth_flow.LoginUnavailable("timed_out", "tarde"), "timed_out"),
        (auth_flow.LoginCancelled("cancelado"), "cancelled"),
    ],
)
def test_a_failure_becomes_a_code_and_a_sentence(error: BaseException, code: str):
    onboarding = _onboarding(log_in=FakeLogin(error=error))
    state = onboarding.log_in()
    assert state["failure"]["code"] == code
    assert state["failure"]["title"]
    assert state["result"] is None


def test_a_keyring_failure_is_not_shown_as_a_traceback():
    error = CredentialStoreError("no keyring")
    error.code = "keyring_unavailable"  # type: ignore[attr-defined]
    onboarding = _onboarding(log_in=FakeLogin(error=error), require_keyring=True)
    state = onboarding.log_in()
    assert state["failure"]["code"] == "keyring_unavailable"
    assert "llavero" in state["failure"]["title"].casefold()


def test_an_unexpected_error_is_an_unknown_code_and_not_an_exception():
    onboarding = _onboarding(log_in=FakeLogin(error=RuntimeError("boom")))
    state = onboarding.log_in()
    assert state["failure"]["code"] == ""
    assert state["failure"]["title"]


def test_cancelling_reaches_the_flag_the_ladder_checks():
    holder: dict[str, Onboarding] = {}

    def before(options: auth_flow.LoginOptions) -> None:
        assert options.cancel() is False  # type: ignore[misc]
        holder["onboarding"].cancel()
        assert options.cancel() is True  # type: ignore[misc]
        raise auth_flow.LoginCancelled("cancelado")

    onboarding = _onboarding(log_in=FakeLogin(result=_result()))
    holder["onboarding"] = onboarding
    fake = onboarding._log_in
    fake.before = before  # type: ignore[union-attr]
    state = onboarding.log_in()
    assert state["failure"]["code"] == "cancelled"
    assert state["result"] is None


def test_a_second_click_while_busy_does_not_start_a_second_ladder():
    started: list[int] = []
    holder: dict[str, Onboarding] = {}

    def before(options: auth_flow.LoginOptions) -> None:
        started.append(1)
        inner = holder["onboarding"].log_in()
        assert inner["busy"] is True and inner["result"] is None

    onboarding = _onboarding(log_in=FakeLogin(result=_result()))
    holder["onboarding"] = onboarding
    onboarding._log_in.before = before  # type: ignore[union-attr]
    state = onboarding.log_in()
    assert len(started) == 1
    assert state["result"] is not None


def test_logging_out_says_what_happened_here_and_elsewhere():
    fake = FakeLogout()
    onboarding = _onboarding(log_out=fake)
    state = onboarding.log_out()
    assert fake.calls == [{"remote": True, "forget_browser_profile": True}]
    assert "cerrada" in state["status"].casefold()
    state = onboarding.log_out(remote=False)
    assert fake.calls[-1]["remote"] is False
    assert "sigue abierta" in state["status"]


def test_a_logout_that_cannot_reach_the_keyring_is_a_failure_not_a_crash():
    error = CredentialStoreError("no keyring")
    error.code = "keyring_unavailable"  # type: ignore[attr-defined]
    onboarding = _onboarding(log_out=FakeLogout(error=error))
    state = onboarding.log_out()
    assert state["failure"]["code"] == "keyring_unavailable"


def test_the_login_browser_is_downloaded_only_when_asked_and_says_which_engine():
    onboarding = _onboarding(install_browser=lambda: "webkit")
    state = onboarding.install_browser()
    assert state["busy"] is False
    assert "webkit" in state["status"]
    assert state["failure"] is None


def test_a_failed_download_is_a_sentence_with_its_own_code():
    def broken() -> str:
        raise OSError("sin red")

    onboarding = _onboarding(install_browser=broken)
    state = onboarding.install_browser()
    assert state["failure"]["code"] == "browser_install_failed"


def test_the_screen_refreshes_after_a_login():
    logged_in = {"value": False}

    def capabilities() -> dict[str, object]:
        credential = "keyring" if logged_in["value"] else "none"
        return _capabilities(session={"present": logged_in["value"], "credential": credential})

    class Login(FakeLogin):
        async def __call__(self, settings: object, options: auth_flow.LoginOptions) -> object:
            logged_in["value"] = True
            return await super().__call__(settings, options)

    onboarding = _onboarding(capabilities=capabilities, log_in=Login(result=_result()))
    assert onboarding.state()["session"]["present"] is False
    state = onboarding.log_in()
    assert state["session"]["present"] is True
    assert "log_out" in [button["action"] for button in state["screen"]["secondary"]]


def test_academic_writes_are_off_and_this_class_never_turns_them_on():
    state = _onboarding().state()
    assert state["writes"]["enabled"] is False
    assert state["screen"]["writes"]["enabled"] is False
    assert "writes_enabled" in Onboarding.__init__.__code__.co_varnames


def test_a_plaintext_session_is_flagged_when_the_keyring_is_required():
    capabilities = _capabilities(
        session={"present": True, "credential": "private_file", "generation": {}}
    )
    source = lambda: capabilities  # noqa: E731 - a flat dict is all this screen needs
    strict = _onboarding(capabilities=source, require_keyring=True).state()
    assert "archivo privado" in " ".join(strict["screen"]["notices"])
    relaxed = _onboarding(capabilities=source, require_keyring=False).state()
    assert "archivo privado" not in " ".join(relaxed["screen"]["notices"])


@pytest.mark.parametrize(
    ("value", "expected"),
    [("required", True), ("REQUIRED", True), ("obligatorio", True), ("auto", False), ("", False)],
)
def test_the_keyring_policy_reads_its_environment(monkeypatch, value: str, expected: bool):
    if value:
        monkeypatch.setenv(KEYRING_ENV, value)
    else:
        monkeypatch.delenv(KEYRING_ENV, raising=False)
    assert keyring_required() is expected


def test_the_policy_defaults_to_the_environment_when_not_given(monkeypatch):
    monkeypatch.setenv(KEYRING_ENV, "required")
    assert _onboarding(require_keyring=None).require_keyring is True
    monkeypatch.delenv(KEYRING_ENV, raising=False)
    assert _onboarding(require_keyring=None).require_keyring is False


def test_nothing_reads_the_environment_of_a_developer_when_a_value_is_given(monkeypatch):
    monkeypatch.setenv(KEYRING_ENV, "auto")
    assert _onboarding(require_keyring=True).require_keyring is True


def test_a_login_is_not_started_by_reading_the_state():
    calls: list[int] = []

    class NeverCalled(FakeLogin):
        async def __call__(self, settings: object, options: auth_flow.LoginOptions) -> object:
            calls.append(1)
            return await super().__call__(settings, options)

    onboarding = _onboarding(log_in=NeverCalled(result=_result()))
    onboarding.state()
    onboarding.screen()
    assert calls == []
    assert os.environ.get("CAMPUS_NO_LOGIN") == "1"


# --- the five states a person can find, and the mail that is somebody else's ---------------


class FakeProbe:
    """One injected answer to «does the stored session still work?»."""

    def __init__(self, *, answer: object = None, error: BaseException | None = None) -> None:
        self.answer = answer
        self.error = error
        self.calls = 0

    async def __call__(self, settings: object) -> object:
        self.calls += 1
        if self.error is not None:
            raise self.error
        return self.answer


class FakeRenew:
    def __init__(self, *, result: object = None, error: BaseException | None = None) -> None:
        self.result = result
        self.error = error
        self.calls = 0

    async def __call__(self, settings: object) -> object:
        self.calls += 1
        if self.error is not None:
            raise self.error
        return self.result


def _with_session(**overrides: object) -> dict[str, object]:
    base = _capabilities(session={"present": True, "credential": "keyring"})
    base.update(overrides)
    return base


def test_checking_the_session_once_names_the_account_and_asks_nothing_else():
    probe = FakeProbe(answer={"state": "connected", "identity": "Ada"})
    onboarding = _onboarding(capabilities=lambda: _with_session(), probe=probe)
    state = onboarding.check_session()
    assert probe.calls == 1
    assert state["campus_state"] == "connected"
    assert "Ada" in state["connections"][0]["value"]
    onboarding.state()  # reading the state again must not ask again
    assert probe.calls == 1


def test_an_expired_session_is_a_state_and_not_a_failure():
    class Expired(auth_flow.LoginUnavailable):
        pass

    error = Expired("authentication_required", "la sesión caducó")
    onboarding = _onboarding(capabilities=lambda: _with_session(), probe=FakeProbe(error=error))
    state = onboarding.check_session()
    assert state["campus_state"] == "expired"
    assert state["failure"] is None
    assert "vuelve a entrar" in state["status"].casefold()


def test_an_offline_laptop_keeps_the_session_and_says_it_could_not_check():
    onboarding = _onboarding(capabilities=lambda: _with_session(), probe=FakeProbe(error=OSError()))
    state = onboarding.check_session()
    assert state["campus_state"] == "connected"
    assert "no se pudo comprobar" in state["status"].casefold()


def test_without_a_stored_session_the_campus_is_not_asked_at_all():
    probe = FakeProbe(error=AssertionError("no hay sesión que comprobar"))
    onboarding = _onboarding(capabilities=_capabilities, probe=probe)
    state = onboarding.check_session()
    assert probe.calls == 0
    assert state["campus_state"] == "disconnected"


def test_reconnect_uses_only_the_remembered_account_and_says_who_is_back():
    renew = FakeRenew(result=_result(method="silent_renewal"))
    onboarding = _onboarding(capabilities=lambda: _with_session(), renew=renew)
    state = onboarding.reconnect()
    assert renew.calls == 1
    assert state["campus_state"] == "connected"
    assert state["result"]["renewed"] is False  # the fake result says what the contract says


def test_a_reconnect_that_needs_a_person_expires_without_opening_anything():
    onboarding = _onboarding(capabilities=lambda: _with_session(), renew=FakeRenew(result=None))
    state = onboarding.reconnect()
    assert state["campus_state"] == "expired"
    assert state["failure"]["code"] == "needs_person"
    assert state["failure"]["fix"] == "abrir_ventana"


def test_a_login_in_progress_is_reported_as_connecting():
    seen: list[str] = []
    holder: dict[str, Onboarding] = {}

    def before(options: auth_flow.LoginOptions) -> None:
        seen.append(holder["onboarding"]._campus_state or "")

    fake = FakeLogin(result=_result())
    fake.before = before
    onboarding = _onboarding(log_in=fake)
    holder["onboarding"] = onboarding
    state = onboarding.log_in()
    assert seen == ["connecting"]
    assert state["campus_state"] == "connected"


def test_a_failure_leaves_the_campus_in_error_not_silently_connected():
    onboarding = _onboarding(
        log_in=FakeLogin(error=auth_flow.LoginUnavailable("window_failed", "se cerró"))
    )
    state = onboarding.log_in()
    assert state["campus_state"] == "error"


def test_logging_out_returns_to_disconnected_and_forgets_the_name():
    onboarding = _onboarding(capabilities=lambda: _with_session())
    onboarding.check_session.__self__._identity = "Ada"  # what a previous check left
    state = onboarding.log_out()
    assert state["campus_state"] == "disconnected"
    assert "Ada" not in state["connections"][0]["value"]


def test_the_mail_state_is_shown_and_never_touches_the_campus():
    onboarding = _onboarding()
    state = onboarding.set_email_state("expired")
    assert state["connections"][1]["state"] == "expired"
    assert state["connections"][0]["state"] == "disconnected"
    assert state["failure"] is None
    assert onboarding.set_email_state("inventado")["connections"][1]["state"] == "unavailable"
