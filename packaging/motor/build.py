#!/usr/bin/env python3
"""Construye el motor MCP local como artefacto portable, sin cliente propietario ninguno.

    python3 packaging/motor/build.py list
    python3 packaging/motor/build.py build --target linux-x64 --out dist
    python3 packaging/motor/build.py build --all --out dist
    python3 packaging/motor/build.py check-runtime
    python3 packaging/motor/build.py verify --artifact dist/campus-usc-mcp-0.11.0-linux-x64.tar.gz

Lo que sale es un paquete que **cualquier** cliente que sepa arrancar un proceso por stdio
puede usar: VS Code, Cursor, Zed, Claude Code, o el propio `campus` de este repositorio. No
lleva manifiesto de ninguna marca, no instala nada y no deja nada corriendo: el cliente arranca
`server/run.sh` (o `server\\run.cmd`), habla MCP y el proceso muere al cerrar stdin.

El `.mcpb` de Claude Desktop se monta encima de este mismo motor, en `packaging/claude/`.
Separar las dos cosas es lo que permite decir la verdad: el motor soporta macOS, Windows y
Linux; un cliente concreto soporta lo que su fabricante soporte.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

import measure  # noqa: E402 - después de dejar el directorio en sys.path
import payload  # noqa: E402
import targets as t  # noqa: E402

# Una fecha fija para todo lo que empaquetamos. Sin esto, dos builds del mismo commit dan
# ficheros distintos y el sha256 publicado no serviría para comprobar nada.
EPOCH = 1700000000
LEEME = "LEEME.txt"


def _git_commit_date() -> str:
    try:
        out = payload._run(["git", "log", "-1", "--format=%ct"], cwd=t.ROOT)
    except payload.PayloadError:
        return str(EPOCH)
    return out.strip() or str(EPOCH)


def _version() -> str:
    if str(t.ROOT) not in sys.path:
        sys.path.insert(0, str(t.ROOT))
    from ci import distribucion

    return distribucion.version_unica(t.ROOT)


def _leeme(one: t.Target, version: str, python: str) -> str:
    """Instrucciones que viajan dentro del paquete. Sin terminal, hasta donde se puede."""

    runner = "server\\run.cmd" if one.is_windows else "server/run.sh"
    example = json.dumps(
        {
            "mcpServers": {
                "campus-usc": {
                    "command": "<carpeta donde descomprimiste este paquete>/" + runner,
                    "args": [],
                }
            }
        },
        indent=2,
        ensure_ascii=False,
    )
    return (
        f"Campus USC — servidor MCP local (motor {version}, {one.label})\n"
        f"Intérprete incluido: Python {python}. No hace falta instalar Python.\n"
        "\n"
        "QUÉ ES\n"
        "  Un servidor MCP que habla por stdio (JSON-RPC por líneas). Sirve para cualquier\n"
        "  cliente que sepa arrancar un comando local. No abre puertos, no se queda en segundo\n"
        "  plano y no envía nada a ningún servidor del proyecto.\n"
        "\n"
        "CÓMO SE USA\n"
        "  1. Descomprime este paquete donde quieras conservarlo.\n"
        f"  2. En tu cliente MCP, añade un servidor local que ejecute:\n"
        f"       {runner}\n"
        "     Sin argumentos. La ruta tiene que ser absoluta.\n"
        "  3. Si tu cliente pide el JSON clásico, pega esto cambiando la carpeta:\n"
        "\n"
        f"{example}\n"
        "\n"
        "CÓMO SE ENTRA AL CAMPUS\n"
        "  El acceso se hace con el flujo oficial del Campus (cuenta, contraseña y MFA) en una\n"
        "  ventana del navegador que ya tengas. Este paquete no pide la contraseña, no guarda\n"
        "  cookies en texto plano y no las exporta del navegador.\n"
        "\n"
        "CÓMO SE QUITA\n"
        "  Borra esta carpeta y la entrada del servidor en tu cliente. No hay nada más: ni\n"
        "  servicio, ni tarea programada, ni ficheros fuera de aquí.\n"
        "\n"
        "SI ALGO FALLA\n"
        f"  Ejecuta `{runner}` a mano: los errores van a stderr y el protocolo a stdout.\n"
        "  Si tu sistema es Linux, mira packaging/motor/README.md: hay una base mínima de glibc.\n"
    )


def _epoch_for_zip(epoch: int) -> tuple[int, int, int, int, int, int]:
    import time

    stamp = time.gmtime(max(epoch, 315532800))  # el ZIP no admite fechas anteriores a 1980
    return (stamp.tm_year, stamp.tm_mon, stamp.tm_mday, stamp.tm_hour, stamp.tm_min, stamp.tm_sec)


def archive(one: t.Target, root: Path, out: Path, *, version: str) -> Path:
    """Empaqueta el árbol ``root`` de forma determinista. Devuelve la ruta del artefacto."""

    name = f"campus-usc-mcp-{version}-{one.id}.{one.archive_suffix}"
    destination = out / name
    payload.normalize_mtimes(root, EPOCH)

    if one.is_windows:
        date_time = _epoch_for_zip(EPOCH)
        with zipfile.ZipFile(destination, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as bundle:
            for path in sorted(root.rglob("*")):
                if not path.is_file():
                    continue
                relative = path.relative_to(root).as_posix()
                info = zipfile.ZipInfo(relative, date_time=date_time)
                info.external_attr = (0o755 if os.access(path, os.X_OK) else 0o644) << 16
                info.compress_type = zipfile.ZIP_DEFLATED
                bundle.writestr(info, path.read_bytes())
    else:
        with tarfile.open(destination, "w:gz", format=tarfile.PAX_FORMAT) as bundle:
            for path in sorted(root.rglob("*")):
                relative = path.relative_to(root).as_posix()
                info = bundle.gettarinfo(str(path), arcname=relative)
                info.mtime = EPOCH
                info.uid = info.gid = 0
                info.uname = info.gname = ""
                if info.isfile():
                    with path.open("rb") as handle:
                        bundle.addfile(info, handle)
                else:
                    bundle.addfile(info)
    return destination


def _report(one: t.Target, built: payload.Payload, artifact: Path, version: str) -> dict:
    stats = measure.tree_stats(built.root)
    return {
        "schema": 1,
        "kind": "motor",
        "target": {
            "id": one.id,
            "platform": one.platform,
            "machine": one.machine,
            "triple": one.triple,
            "distributed": one.distributed,
            "study": one.study,
            "note": one.note,
        },
        "version": version,
        "python": built.python,
        "runtime_sha256": built.runtime_sha256,
        "artifact": {
            "file": artifact.name,
            "bytes": artifact.stat().st_size,
            "mib": round(artifact.stat().st_size / (1024 * 1024), 2),
            "sha256": payload.sha256_file(artifact),
        },
        "tree": stats.as_dict(),
        "packages": dict(sorted(built.packages.items())),
        "wheels": dict(sorted(built.wheels.items())),
        "removed": built.removed,
        "build_seconds": built.seconds,
    }


def cmd_list(_: argparse.Namespace) -> int:
    lock = t.read_runtime_lock()
    print(f"motor {_version()} · Python {t.python_version(lock)} · release {lock['release']}")
    for one in t.TARGETS:
        flags = []
        if one.distributed:
            flags.append("se publica")
        if one.blocked:
            flags.append("BLOQUEADO, no se construye")
        if one.study:
            flags.append("EN ESTUDIO, no se promete")
        print(f"  {one.id:<14} {one.label:<38} {', '.join(flags) or 'no se construye'}")
        if one.note:
            print(f"                 {one.note}")
    return 0


def cmd_check_runtime(args: argparse.Namespace) -> int:
    """Comprueba, uno a uno, que cada pin descarga y coincide con su sha256."""

    lock = t.read_runtime_lock()
    cache = Path(args.cache).expanduser()
    failures = 0
    for one in t.TARGETS:
        try:
            _, digest = payload.fetch_runtime(t.runtime_pin(lock, one), cache)
        except Exception as exc:  # noqa: BLE001 - el informe tiene que seguir con los demás
            print(f"  MAL   {one.id}: {exc}")
            failures += 1
            continue
        print(f"  bien  {one.id:<14} {digest[:16]}")
    return 1 if failures else 0


def cmd_build(args: argparse.Namespace) -> int:
    version = _version()
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    cache = Path(args.cache).expanduser()
    epoch = str(args.epoch or _git_commit_date())

    chosen = list(t.distributed()) if args.all else [t.target(name) for name in args.target]

    # Un destino bloqueado no se construye: se explica por qué y se para. Sin esto se pierden
    # varios minutos compilando Rust para descubrir un problema que ya se conoce.
    for one in chosen:
        if one.blocked and not args.force:
            print(
                f"  {one.id} está bloqueado: {one.note}",
                file=sys.stderr,
            )
            print("  usa --force si quieres intentarlo igualmente", file=sys.stderr)
            return 2

    if not args.all and not args.include_study:
        skipped = [one.id for one in chosen if one.study]
        if skipped:
            print(
                f"  {', '.join(skipped)} está en estudio y no se empaqueta sin --include-study",
                file=sys.stderr,
            )
            return 2

    reports = []
    for one in chosen:
        print(f"· {one.id}: montando el motor", flush=True)
        with tempfile.TemporaryDirectory(prefix=f"campus-motor-{one.id}-") as work:
            built = payload.assemble(one, Path(work), cache=cache, epoch=epoch)
            lock = t.read_runtime_lock()
            (built.root / LEEME).write_text(
                _leeme(one, version, t.python_version(lock)), encoding="utf-8"
            )
            artifact = archive(one, built.root, out, version=version)
            report = _report(one, built, artifact, version)
        (out / f"{artifact.stem}.json").write_text(
            json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        print(
            f"  {artifact.name}  {report['artifact']['mib']} MiB  "
            f"árbol {report['tree']['mib']} MiB en {report['tree']['files']} ficheros",
            flush=True,
        )
        reports.append(report)

    (out / "motor-informe.json").write_text(
        json.dumps({"schema": 1, "version": version, "targets": reports}, indent=2, sort_keys=True)
        + "\n",
        encoding="utf-8",
    )
    return 0


def cmd_regenerate_locks(args: argparse.Namespace) -> int:
    """Regenera los locks con las etiquetas correctas de cada destino.

    Hay una trampa que costó un build rojo y que aquí se evita a propósito: `uv pip compile
    --python-platform` **no basta en macOS**. Si compilas para la otra arquitectura de macOS
    desde un Mac, uv resuelve con las etiquetas del anfitrión y mete ruedas arm64 en el lock de
    x86_64; con `--require-hashes` eso acaba en un intento de compilar Rust desde el sdist.

    Por eso, para los destinos de macOS se le pasa a uv un **intérprete real** del destino
    (`--python`), que es lo que define las etiquetas de verdad. En un Mac arm64 eso funciona
    para x86_64 si está Rosetta. Para Linux y Windows se usa `--python-platform`, que sí se
    respeta al no ser la plataforma del anfitrión.
    """

    lock = t.read_runtime_lock()
    chosen = list(t.distributed()) if args.all else [t.target(name) for name in args.target]
    for one in chosen:
        command = [
            "uv",
            "pip",
            "compile",
            str(t.REQUIREMENTS_IN),
            "-c",
            str(t.ROOT / "constraints.txt"),
            "--generate-hashes",
            "--no-cache",
            "-q",
            "-o",
            str(t.lock_path(one).with_suffix(".raw.txt")),
        ]
        if one.platform == "darwin":
            interpreter, _ = payload.fetch_runtime(t.runtime_pin(lock, one), Path(args.cache))
            resolved = interpreter / one.interpreter(t.python_version(lock)).split("server/")[-1]
            if not resolved.is_file():
                print(f"  falta el intérprete de {one.id}: {resolved}", file=sys.stderr)
                return 1
            command += ["--python", str(resolved)]
        else:
            command += ["--python-platform", one.uv_platform]
        print(f"· {one.id}", flush=True)
        payload._run(command, cwd=t.ROOT)

        # `uv pip compile` deja las rutas locales del proyecto en el lock; ahí no pintan nada.
        raw = t.lock_path(one).with_suffix(".raw.txt")
        kept = [
            line
            for line in raw.read_text(encoding="utf-8").splitlines()
            if line not in ("./core", "./mcp")
        ]
        t.lock_path(one).write_text("\n".join(kept) + "\n", encoding="utf-8")
        raw.unlink()
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    """Saca un artefacto a un directorio vacío y comprueba que arranca y habla MCP."""

    import protocol

    artifact = Path(args.artifact).resolve()
    if not artifact.is_file():
        print(f"no existe {artifact}", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory(prefix="campus-motor-verify-") as work:
        root = Path(work)
        if artifact.suffix == ".zip":
            with zipfile.ZipFile(artifact) as bundle:
                bundle.extractall(root)  # noqa: S202 - artefacto nuestro
        else:
            with tarfile.open(artifact) as bundle:
                bundle.extractall(root, filter="fully_trusted")  # noqa: S202 - artefacto nuestro
        stats = measure.tree_stats(root)
        print(f"árbol: {stats.as_dict()}")
        server = root / "server"
        runner = server / ("run.cmd" if os.name == "nt" else "run.sh")
        if not runner.is_file():
            print(f"falta el lanzador {runner.name}", file=sys.stderr)
            return 1
        if os.name != "nt" and not os.access(runner, os.X_OK):
            print("el lanzador no es ejecutable", file=sys.stderr)
            return 1
        manifest = {
            "server": {
                "mcp_config": {
                    "command": str(runner),
                    "args": [],
                    "env": {},
                }
            }
        }
        probe = protocol.run_probe(
            root,
            manifest,
            timeout=args.timeout,
            idle_seconds=args.idle,
        )
        print(
            f"protocolo {probe.protocol_version} · {len(probe.tools)} herramientas · "
            f"stdout limpio: {probe.clean} · {probe.duration_seconds}s"
        )
        print(f"tiempos: {probe.timings}")
        if probe.metrics:
            print(f"proceso: {probe.metrics}")
        if not probe.clean:
            print(f"ruido en stdout: {probe.non_protocol_lines[:3]}", file=sys.stderr)
            return 1
        return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Motor MCP local de la USC (stdio, sin cliente)")
    sub = parser.add_subparsers(dest="command")

    sub.add_parser("list", help="Los destinos y si se publican")

    check = sub.add_parser("check-runtime", help="Comprueba los sha256 de los intérpretes fijados")
    check.add_argument("--cache", default=str(Path.home() / ".cache" / "campus-usc-motor"))

    build = sub.add_parser("build", help="Monta y empaqueta el motor de uno o varios destinos")
    build.add_argument("--target", action="append", default=[])
    build.add_argument("--all", action="store_true", help="Todos los destinos publicables")
    build.add_argument("--include-study", action="store_true", help="Incluye los de estudio")
    build.add_argument("--force", action="store_true", help="Intenta también los bloqueados")
    build.add_argument("--out", default="dist")
    build.add_argument("--cache", default=str(Path.home() / ".cache" / "campus-usc-motor"))
    build.add_argument("--epoch", default="", help="Fecha fija; por defecto, la del commit")

    locks = sub.add_parser("regenerate-locks", help="Regenera los locks de dependencias")
    locks.add_argument("--target", action="append", default=[])
    locks.add_argument("--all", action="store_true")
    locks.add_argument("--cache", default=str(Path.home() / ".cache" / "campus-usc-motor"))

    verify = sub.add_parser("verify", help="Descomprime un artefacto y le habla MCP")
    verify.add_argument("--artifact", required=True)
    verify.add_argument("--timeout", type=float, default=120.0)
    verify.add_argument("--idle", type=float, default=2.0, help="Segundos de silencio a medir")

    args = parser.parse_args(argv)
    handlers = {
        "list": cmd_list,
        "check-runtime": cmd_check_runtime,
        "regenerate-locks": cmd_regenerate_locks,
        "build": cmd_build,
        "verify": cmd_verify,
    }
    if args.command not in handlers:
        parser.print_help()
        return 2
    return handlers[args.command](args)


if __name__ == "__main__":
    raise SystemExit(main())
