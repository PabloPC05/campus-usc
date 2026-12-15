from __future__ import annotations

import argparse
import asyncio
import getpass
import json
import os
import sys

from campus_usc_core.campus import (
    CampusError,
    install_login_browser,
    login_browser_download_engine,
)
from campus_usc_core.service import UscService
from campus_usc_core.session_auth import (
    SessionImportError,
    forget_session_cookie,
    import_session_cookie,
)
from campus_usc_core.settings import Settings

from .diagnostics import build_diagnostic

# The HTTP transport already gates writes with MCP_USC_ALLOW_WRITES; honouring both in the same
# process would leave nobody able to say which of the two decided.
READ_ONLY_HTTP_ERROR = (
    "El modo de solo lectura solo vale con --transport stdio: en HTTP las escrituras ya las "
    "limita MCP_USC_ALLOW_WRITES. Quita --solo-lectura (o MCP_USC_READ_ONLY) para servir HTTP."
)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="MCP local para el Campus Virtual de la USC")
    subparsers = parser.add_subparsers(dest="command")
    serve = subparsers.add_parser(
        "serve", help="Inicia el servidor MCP (STDIO por defecto, o HTTP con --transport http)"
    )
    serve.add_argument(
        "--transport",
        choices=("stdio", "http"),
        default=os.getenv("MCP_USC_TRANSPORT", "stdio"),
        help="stdio para un cliente local; http para servirlo en red (requiere MCP_AUTH_TOKEN)",
    )
    serve.add_argument(
        "--host",
        default=os.getenv("MCP_USC_HOST", "127.0.0.1"),
        help="Interfaz HTTP (por defecto 127.0.0.1; 0.0.0.0 dentro de un contenedor)",
    )
    serve.add_argument(
        "--port",
        type=int,
        default=int(os.getenv("MCP_USC_PORT", "8000")),
        help="Puerto HTTP (por defecto 8000)",
    )
    serve.add_argument(
        "--solo-lectura",
        action="store_true",
        help="Retira las herramientas que escriben y no solo leen (solo con stdio; "
        "MCP_USC_READ_ONLY=1 pide lo mismo)",
    )
    subparsers.add_parser(
        "setup",
        help="Asistente: inicia sesión, guarda tu grado y conecta Claude/Codex",
    )
    subparsers.add_parser(
        "client-config",
        help="Muestra cómo añadir este servidor a Claude Desktop, Claude Code o Codex",
    )
    login = subparsers.add_parser(
        "login", help="Entra en el Campus con la misma secuencia que `campus entrar`"
    )
    login.add_argument("--timeout", type=int, default=900, help="Tiempo máximo en segundos")
    login.add_argument(
        "--headless",
        action="store_true",
        help="Sin ventana (avanzado: así no hay forma de escribir la contraseña ni el MFA)",
    )
    login.add_argument(
        "--safari",
        action="store_true",
        help="Permite usar la sesión de Microsoft de tu Safari, si el exportador está en "
        "marcha (nunca se hace por defecto)",
    )
    login.add_argument(
        "--install-browser",
        action="store_true",
        help="Si no hay Chrome ni Edge, descarga un navegador solo para el login",
    )
    logout = subparsers.add_parser(
        "logout", help="Cierra la sesión en el Campus y olvida la guardada en este ordenador"
    )
    logout.add_argument(
        "--local-only",
        action="store_true",
        help="Olvídala solo aquí, sin cerrarla en el Campus (sigue valiendo en otro sitio)",
    )
    subparsers.add_parser(
        "import-session",
        help="Importa MoodleSession mediante una entrada oculta, sin Playwright",
    )
    subparsers.add_parser(
        "forget-session",
        help="Elimina la cookie local sin cerrar la sesión remota",
    )
    subparsers.add_parser("status", help="Comprueba la sesión sin mostrar secretos")
    doctor = subparsers.add_parser(
        "doctor",
        help="Diagnostica la configuración local sin contactar con el Campus ni mostrar secretos",
    )
    doctor.add_argument("--compact", action="store_true", help="Emite JSON en una sola línea")
    manifest = subparsers.add_parser(
        "manifest",
        help="Exporta el contrato MCP local, sus esquemas y un SHA-256 sin usar la red",
    )
    manifest.add_argument("--compact", action="store_true", help="Emite JSON en una sola línea")
    from .cli_commands import add_parsers

    add_parsers(subparsers)
    return parser


async def _status() -> int:
    # Where the credential is kept and which generation is in force costs no request and
    # says what `logout` would remove; the identity itself does need one.
    from campus_usc_core.auth_flow import capabilities

    session = capabilities()["session"]
    try:
        status = await UscService().auth_status()
    except CampusError as exc:
        result: dict[str, object] = {
            "authenticated": False,
            "session": session,
            "error": str(exc),
        }
        diagnostic = getattr(exc, "as_dict", None)
        if callable(diagnostic):
            result["diagnostic"] = diagnostic()
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 1
    print(json.dumps({**status, "session": session}, ensure_ascii=False, indent=2))
    return 0


def _confirm_browser_download() -> bool:
    if not sys.stdin.isatty():
        return False
    engine = login_browser_download_engine()
    answer = input(
        f"No hay Chrome ni Edge. ¿Descargo un navegador ({engine}) solo para el login? [S/n] "
    )
    return answer.strip().casefold() in {"", "s", "si", "sí", "y", "yes"}


def _event_to_stderr(event: object, detail: str) -> None:
    """The three moments a person waiting on the terminal should see (no secrets)."""

    from campus_usc_core.auth_flow import LoginEvent

    if event is LoginEvent.RENEWING:
        print("Renovando la sesión del Campus…", file=sys.stderr)
    elif event is LoginEvent.SAFARI:
        print("Pidiendo tu sesión de Microsoft a Safari…", file=sys.stderr)
    elif event is LoginEvent.SAFARI_FAILED:
        print(f"{detail} (CAMPUS_SIN_SAFARI=1 lo apaga)", file=sys.stderr)
    elif event is LoginEvent.WINDOW:
        print("Se abre la ventana de entrar (cuenta, contraseña y MFA)…", file=sys.stderr)


def _minutes_for(timeout: int) -> int:
    """The window's life in minutes: the seconds asked for, rounded up and kept sane."""

    from campus_usc_core.auth_flow import MAX_MINUTES, MIN_MINUTES

    return max(MIN_MINUTES, min(MAX_MINUTES, -(-timeout // 60)))


def _run_login(settings: Settings, options: object, *, install: bool) -> int:
    """The shared ladder, plus this command's offer to download a login browser."""

    from campus_usc_core import auth_flow

    try:
        try:
            result = asyncio.run(auth_flow.log_in(settings, options))
        except auth_flow.LoginUnavailable as exc:
            # Only the missing browser is worth fixing here; anything else needs a person.
            if exc.code != "no_browser" or not (install or _confirm_browser_download()):
                raise
            install_login_browser()
            result = asyncio.run(auth_flow.log_in(settings, options))
    except auth_flow.LoginUnavailable as exc:
        print(str(exc), file=sys.stderr)
        return 1
    except auth_flow.LoginCancelled as exc:
        print(str(exc), file=sys.stderr)
        return 130
    _print_json(result.as_dict())
    return 0


def _login(args: argparse.Namespace) -> int:
    from campus_usc_core.auth_flow import LoginOptions, safari_requested

    options = LoginOptions(
        interactive=True,
        minutes=_minutes_for(args.timeout),
        headless=args.headless,
        safari=safari_requested(True if args.safari else None),
        on_event=_event_to_stderr,
    )
    return _run_login(Settings.from_env(), options, install=args.install_browser)


def _logout(args: argparse.Namespace) -> int:
    from campus_usc_core.auth_flow import log_out
    from campus_usc_core.credentials import CredentialStoreError

    try:
        result = asyncio.run(log_out(Settings.from_env(), remote=not args.local_only))
    except (SessionImportError, CredentialStoreError, ValueError, OSError) as exc:
        print(str(exc), file=sys.stderr)
        return 1
    _print_json(result)
    return 0


def _print_json(value: object, *, compact: bool = False) -> None:
    if compact:
        print(json.dumps(value, ensure_ascii=False, separators=(",", ":")))
        return
    print(json.dumps(value, ensure_ascii=False, indent=2))


def _env_flag(name: str) -> bool:
    """Only a missing or negative value means "no": a typo keeps the safer mode."""

    return os.getenv(name, "").strip().casefold() not in {"", "0", "false", "no", "off"}


def _serve_stdio(*, read_only: bool) -> None:
    """Serve over stdio; read-only takes the writing tools out before the first request."""

    if not read_only:
        from .server import run

        run()
        return
    from .read_only import apply_read_only
    from .server import mcp, run

    removed = asyncio.run(apply_read_only(mcp))
    # stdout carries the protocol: the notice goes to stderr, once, without the tool names.
    print(f"Servidor en solo lectura: {len(removed)} herramientas retiradas.", file=sys.stderr)
    run()


def main() -> None:
    args = _parser().parse_args()
    read_only = bool(getattr(args, "solo_lectura", False)) or _env_flag("MCP_USC_READ_ONLY")
    if args.command is None or (args.command == "serve" and args.transport == "stdio"):
        _serve_stdio(read_only=read_only)
        return
    if args.command == "serve":
        if read_only:
            print(READ_ONLY_HTTP_ERROR, file=sys.stderr)
            raise SystemExit(2)
        from .http_app import HttpConfigError, run_http

        try:
            run_http(args.host, args.port)
        except HttpConfigError as exc:
            print(str(exc), file=sys.stderr)
            raise SystemExit(2) from exc
        return
    if args.command == "setup":
        from .setup_wizard import run_setup

        try:
            raise SystemExit(asyncio.run(run_setup()))
        except (KeyboardInterrupt, EOFError):
            print("\nConfiguración cancelada.", file=sys.stderr)
            raise SystemExit(130) from None
    from .cli_commands import COMMANDS, CliError

    if args.command in COMMANDS:
        from campus_usc_core.academic_profile import AcademicProfileError

        try:
            asyncio.run(COMMANDS[args.command](UscService(), args))
        except (CliError, CampusError, AcademicProfileError, ValueError) as exc:
            print(str(exc), file=sys.stderr)
            diagnostic = getattr(exc, "as_dict", None)
            if callable(diagnostic) and diagnostic().get("action") == "renew_session":
                print("Renueva la sesión con `mcp-usc login`.", file=sys.stderr)
            raise SystemExit(1) from exc
        except KeyboardInterrupt:
            raise SystemExit(130) from None
        return
    if args.command == "client-config":
        from .setup_wizard import client_config_text, server_command

        print(client_config_text(server_command()))
        return
    if args.command == "login":
        raise SystemExit(_login(args))
    if args.command == "logout":
        raise SystemExit(_logout(args))
    if args.command == "status":
        raise SystemExit(asyncio.run(_status()))
    if args.command == "doctor":
        result = build_diagnostic()
        _print_json(result, compact=args.compact)
        failed = result["status"] in {"configuration_error", "unsupported_python"}
        raise SystemExit(1 if failed else 0)
    if args.command == "manifest":
        from .manifest import build_manifest

        _print_json(asyncio.run(build_manifest()), compact=args.compact)
        return
    if args.command == "import-session":
        cookie = getpass.getpass("Valor de MoodleSession (entrada oculta): ")
        try:
            result = asyncio.run(import_session_cookie(Settings.from_env(), cookie))
        except SessionImportError as exc:
            print(str(exc), file=sys.stderr)
            raise SystemExit(1) from exc
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return
    if args.command == "forget-session":
        try:
            result = forget_session_cookie()
        except SessionImportError as exc:
            print(str(exc), file=sys.stderr)
            raise SystemExit(1) from exc
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return
    raise SystemExit(2)


def login_main() -> None:
    """`mcp-usc-login`: the same login, with the defaults (kept for old configurations)."""

    from campus_usc_core.auth_flow import LoginOptions

    options = LoginOptions(interactive=True, on_event=_event_to_stderr)
    raise SystemExit(_run_login(Settings.from_env(), options, install=False))
