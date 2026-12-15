"""A self-check that refuses to be a server: ``python -m campus_usc_remote``.

The prototype must be inspectable without being deployable, so this entry point validates the
configuration, prints what it would expose, and exits. There is no ``--serve`` on purpose:
serving a multiuser Campus gateway needs the security review, the institutional answer and the
deployment decision that this work explicitly does not take.
"""

from __future__ import annotations

import sys

from . import fixtures
from .config import (
    KNOWN_SCOPES,
    READ_SCOPE,
    ConfigError,
    RemoteConfig,
    reject_engine_environment,
)
from .gateway import TOOLS
from .inventory import describe_inventory


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args and args[0] not in {"--check", "-c"}:
        print(
            "Este prototipo no se sirve: no hay --serve, ni despliegue, ni dominio.\n"
            "Uso: python -m campus_usc_remote [--check]",
            file=sys.stderr,
        )
        return 2

    try:
        # Before anything else, and before reading the configuration: a host that can act as a
        # real student is not a host this server runs on.
        reject_engine_environment()
        config = RemoteConfig.from_environment()
    except ConfigError as error:
        print(f"Configuración no válida: {error}", file=sys.stderr)
        print(
            "Define REMOTE_ISSUER_URL y REMOTE_RESOURCE_URL (mismo origen, HTTPS salvo loopback).",
            file=sys.stderr,
        )
        return 1

    print("Prototipo multiusuario de campus-usc: comprobación, sin servir nada.")
    print(f"  emisor (OAuth propio): {config.issuer_url}")
    print(f"  audiencia del token:   {config.audience}")
    print(f"  scopes:                {' '.join(config.scopes)} (base {READ_SCOPE})")
    print(f"  access token:          {config.access_ttl} s; refresh: {config.refresh_ttl} s")
    print(f"  código de autorización: {config.code_ttl} s; consentimiento: {config.pending_ttl} s")
    print(f"  registro dinámico:     {'sí' if config.client_registration else 'no'}")
    print(
        "  identidades sintéticas: "
        f"{'sí (solo prototipo)' if config.allow_simulated_identities else 'no'}"
    )
    print(f"  scopes conocidos:      {' '.join(KNOWN_SCOPES)}")
    print(f"  principales ficticios: {', '.join(fixtures.PRINCIPALS.values())}")
    print(f"  estado:                {config.state_url} (una sola instancia)")
    print(
        f"  escrituras:            {'sí, con aprobación humana' if config.writes_enabled else 'no'}"
    )
    print("  herramientas:")
    for spec in TOOLS.values():
        state = "escritura con aprobación" if spec.write else "solo lectura"
        print(f"    - {spec.name} [{spec.scope}, {state}]")
    print("  acciones de escritura declaradas:")
    for action in describe_inventory():
        mark = " (destructiva)" if action["destructive"] else ""
        print(f"    - {action['id']}{mark}")
    print()
    print("Lo que este prototipo no hace, y no es un olvido:")
    print("  - no tiene modo engine: no arranca en un host con credenciales del Campus;")
    print("  - no lee el Campus real, no guarda sesiones y no acepta cookies ni contraseñas;")
    print("  - el OAuth del conector no otorga permisos en Moodle, solo identifica al cliente;")
    print("  - no se despliega ni se contrata nada: el acceso real sigue bloqueado.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
