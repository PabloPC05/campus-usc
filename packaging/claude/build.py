#!/usr/bin/env python3
"""Empaqueta el motor como ``.mcpb`` para Claude Desktop. Solo eso: el cliente, no el motor.

    python3 packaging/claude/build.py list
    python3 packaging/claude/build.py build --target darwin-arm64 --out dist
    python3 packaging/claude/build.py build --target darwin-arm64 --runtime native \\
        --executable build/campus-usc-mcp --out dist
    python3 packaging/claude/build.py verify --bundle dist/campus-usc-mcp-darwin-arm64.mcpb

El motor se monta con `packaging/motor/`, y aquí solo se elige **qué ejecuta el cliente**
(`--runtime`), se escribe el manifiesto, se valida contra el esquema real y se comprime.

Que el runtime sea un parámetro no es adorno: el día que exista un binario nativo, se pasa por
`--runtime native --executable …` y el manifiesto sale con ``server.type: "binary"``, sin
``PYTHONPATH``, sin intérprete y sin que ninguna prueba del contrato cambie. Nada de este
fichero da por hecho que haya Python dentro.

Lo que **no** hace: no firma, no publica y no instala. Un ``.mcpb`` sin firmar es válido y
Claude Desktop lo acepta por defecto; firmar sin certificado de verdad daría una falsa
sensación de garantía.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
MOTOR = HERE.parent / "motor"
for entry in (str(HERE), str(MOTOR)):
    if entry not in sys.path:
        sys.path.insert(0, entry)

import icon  # noqa: E402
import manifest as mf  # noqa: E402
import measure  # noqa: E402
import payload  # noqa: E402
import targets as t  # noqa: E402

EPOCH = 1700000000

# Dónde Anthropic **documenta** que Claude Desktop carga extensiones de escritorio (.mcpb).
# La lista es del *cliente*, no del motor: el motor soporta Linux igual que macOS.
#
# Aparte están los destinos donde hay aplicación oficial pero la carga de .mcpb no está
# documentada. Se construyen porque el motor es el mismo y el formato declara `linux` como
# plataforma válida, pero se entregan marcados como no verificados. Ver el README: hay una
# cita para cada uno y la lista de lo que no se pudo confirmar.
CLAUDE_DOCUMENTED = ("darwin-arm64", "darwin-x64", "win32-x64")
CLAUDE_UNVERIFIED = ("linux-x64", "linux-arm64", "win32-arm64")


def _version() -> str:
    if str(t.ROOT) not in sys.path:
        sys.path.insert(0, str(t.ROOT))
    from ci import distribucion

    return distribucion.version_unica(t.ROOT)


def native_payload(one: t.Target, executable: Path, workdir: Path, version: str) -> payload.Payload:
    """Prepara un paquete con un ejecutable nativo, sin intérprete y sin `site/`.

    El binario se copia tal cual y se le deja el bit de ejecución. No se toca, no se firma y no
    se envuelve en un lanzador de shell: el manifiesto lo ejecuta directamente, que es lo que
    la especificación espera de ``server.type: "binary"``.
    """

    if not executable.is_file():
        raise payload.PayloadError(f"no existe el ejecutable {executable}")
    server = workdir / "server"
    if server.exists():
        shutil.rmtree(server)
    binary = server / "bin" / executable.name
    binary.parent.mkdir(parents=True)
    shutil.copy2(executable, binary)
    binary.chmod(0o755)

    return payload.Payload(
        target=one,
        root=workdir,
        python="",
        packages={},
        wheels={executable.name: payload.sha256_file(binary)},
        runtime_sha256=payload.sha256_file(binary),
        removed=[],
        seconds=0.0,
    )


def _epoch_date(epoch: int) -> tuple[int, int, int, int, int, int]:
    import time

    stamp = time.gmtime(max(epoch, 315532800))
    return (stamp.tm_year, stamp.tm_mon, stamp.tm_mday, stamp.tm_hour, stamp.tm_min, stamp.tm_sec)


def write_bundle(
    one: t.Target, root: Path, out: Path, *, version: str, runtime, keep: dict
) -> Path:
    """Escribe el ``.mcpb``: ZIP con ``manifest.json`` en la raíz, determinista."""

    (root / t.BUNDLE_ICON).write_bytes(icon.render())
    document = mf.build_manifest(target=one, version=version, runtime=runtime)
    (root / t.BUNDLE_MANIFEST).write_bytes(mf.manifest_json(document))

    files = {path.relative_to(root).as_posix() for path in root.rglob("*") if path.is_file()}
    problems = mf.validate(document, files=files)
    if problems:
        raise payload.PayloadError(
            "el manifiesto no pasa las comprobaciones:\n  - " + "\n  - ".join(problems)
        )

    payload.normalize_mtimes(root, EPOCH)
    destination = out / f"{mf.extension_name(one)}-{version}.mcpb"
    date_time = _epoch_date(EPOCH)
    with zipfile.ZipFile(destination, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as bundle:
        for relative in sorted(files):
            path = root / relative
            info = zipfile.ZipInfo(relative, date_time=date_time)
            # `mcpb pack` deja el entry_point con +x, y el cargador oficial lo aplica al
            # extraer. Se replica para no depender de una regla que el anfitrión podría no
            # aplicar: un .py ejecutable no molesta a nadie y quita una causa de fallo.
            executable = os.access(path, os.X_OK) or relative == document["server"]["entry_point"]
            info.external_attr = (0o755 if executable else 0o644) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            bundle.writestr(info, path.read_bytes())

    keep["manifest"] = document
    keep["files"] = files
    return destination


def _report(one: t.Target, root: Path, bundle: Path, version: str, keep: dict) -> dict:
    stats = measure.tree_stats(root)
    document = keep["manifest"]
    return {
        "schema": 1,
        "kind": "claude-mcpb",
        "version": version,
        "target": {"id": one.id, "platform": one.platform, "machine": one.machine},
        "manifest": {
            "name": document["name"],
            "server_type": document["server"]["type"],
            "entry_point": document["server"]["entry_point"],
            "platforms": document["compatibility"]["platforms"],
        },
        "bundle": {
            "file": bundle.name,
            "bytes": bundle.stat().st_size,
            "mib": round(bundle.stat().st_size / (1024 * 1024), 2),
            "sha256": payload.sha256_file(bundle),
        },
        "tree": stats.as_dict(),
        "client_support": {
            "tier": support_tier(one),
            "note": (
                "documented: Anthropic documenta .mcpb en macOS y Windows. "
                "unverified: hay aplicación oficial (Linux beta, Windows ARM64) pero la carga "
                "de .mcpb no está documentada para ese destino."
            ),
        },
    }


def support_tier(one: t.Target) -> str:
    """``documented`` si Anthropic documenta .mcpb ahí; ``unverified`` si hay app pero no consta."""

    if one.id in CLAUDE_DOCUMENTED:
        return "documented"
    if one.id in CLAUDE_UNVERIFIED:
        return "unverified"
    return "unsupported"


def cmd_list(_: argparse.Namespace) -> int:
    print(f"paquetes Claude Desktop · versión {_version()}")
    for one in t.TARGETS:
        tier = support_tier(one)
        print(f"  {one.id:<14} {one.label:<38} {tier}")
    return 0


def cmd_build(args: argparse.Namespace) -> int:
    version = _version()
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    cache = Path(args.cache).expanduser()
    epoch = str(args.epoch or EPOCH)
    chosen = list(t.distributed()) if args.all else [t.target(name) for name in args.target]

    for one in chosen:
        if one.blocked:
            print(f"  {one.id} está bloqueado: {one.note}", file=sys.stderr)
            return 2

    if args.documented_only:
        dropped = [one.id for one in chosen if support_tier(one) != "documented"]
        if dropped:
            print(f"  se omiten (no documentados): {', '.join(dropped)}", file=sys.stderr)
        chosen = [one for one in chosen if support_tier(one) == "documented"]
        if not chosen:
            return 2

    for one in chosen:
        print(f"· {one.id}: preparando el paquete", flush=True)
        with tempfile.TemporaryDirectory(prefix=f"campus-mcpb-{one.id}-") as work:
            root = Path(work)
            keep: dict = {}
            if args.runtime == "native":
                if not args.executable:
                    print("--runtime native necesita --executable", file=sys.stderr)
                    return 2
                native_payload(one, Path(args.executable).resolve(), root, version)
                runtime = mf.native_runtime(
                    one, f"server/bin/{Path(args.executable).name}", version
                )
            else:
                payload.assemble(one, root, cache=cache, epoch=epoch)
                lock = t.read_runtime_lock()
                runtime = mf.python_runtime(one, t.python_version(lock))

            bundle = write_bundle(one, root, out, version=version, runtime=runtime, keep=keep)
            report = _report(one, root, bundle, version, keep)
            # El validador oficial necesita el manifiesto y el icono en disco: se llama aquí
            # dentro, mientras el directorio temporal existe.
            official_ok = True
            if args.mcpb_cli:
                official_ok = _official_validate(root, args.mcpb_cli)
                report["official_validate"] = official_ok

        report["verified"] = support_tier(one) == "documented"
        (out / f"{bundle.stem}.json").write_text(
            json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        print(
            f"  {bundle.name}  {report['bundle']['mib']} MiB  "
            f"tipo {report['manifest']['server_type']}  "
            f"árbol {report['tree']['mib']} MiB",
            flush=True,
        )
        if not official_ok:
            return 1
    return 0


def _official_validate(root: Path, cli: str) -> bool:
    """Pasa el validador oficial de MCPB, si está disponible. No sustituye a `mf.validate`."""

    import subprocess

    result = subprocess.run(
        ["npx", "--yes", cli, "validate", str(root / t.BUNDLE_MANIFEST)],
        capture_output=True,
        text=True,
        check=False,
    )
    output = (result.stdout + result.stderr).strip()
    print(f"  mcpb validate: {output.splitlines()[0] if output else '(sin salida)'}")
    return result.returncode == 0


def cmd_verify(args: argparse.Namespace) -> int:
    import verify

    return verify.main(
        ["--bundle", args.bundle, *(["--idle", str(args.idle)] if args.idle else [])]
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Empaqueta el motor como .mcpb para Claude Desktop"
    )
    sub = parser.add_subparsers(dest="command")
    sub.add_parser("list", help="Destinos y si hay Claude Desktop oficial")

    build = sub.add_parser("build", help="Construye el .mcpb")
    build.add_argument("--target", action="append", default=[])
    build.add_argument("--all", action="store_true")
    build.add_argument("--runtime", choices=("python", "native"), default="python")
    build.add_argument("--executable", default="", help="Con --runtime native, la ruta del binario")
    build.add_argument("--out", default="dist")
    build.add_argument("--cache", default=str(Path.home() / ".cache" / "campus-usc-motor"))
    build.add_argument("--epoch", default="")
    build.add_argument("--mcpb-cli", default="", help="p.ej. @anthropic-ai/mcpb@2.1.2")
    build.add_argument("--documented-only", action="store_true")

    verify_cmd = sub.add_parser("verify", help="Comprueba un .mcpb ya construido")
    verify_cmd.add_argument("--bundle", required=True)
    verify_cmd.add_argument("--idle", type=float, default=0.0)

    args = parser.parse_args(argv)
    handlers = {"list": cmd_list, "build": cmd_build, "verify": cmd_verify}
    if args.command not in handlers:
        parser.print_help()
        return 2
    return handlers[args.command](args)


if __name__ == "__main__":
    raise SystemExit(main())
