"""The installer's menu: what it recommends for each computer, and the line it runs."""

from __future__ import annotations

import hashlib
import importlib.util
import sys
import types
from pathlib import Path

import pytest

spec = importlib.util.spec_from_file_location(
    "instalar", Path(__file__).resolve().parents[1] / "instalar.py"
)
instalar = importlib.util.module_from_spec(spec)
sys.modules["instalar"] = instalar  # dataclasses look their module up there
spec.loader.exec_module(instalar)


def machine(**changes):
    values = {"system": "Windows", "browser": "Edge", "screen": True, "installed": False}
    return instalar.Machine(**{**values, **changes})


@pytest.mark.parametrize(
    ("situation", "bundled", "words"),
    [
        (machine(), False, "tienes Edge"),
        (machine(system="macOS", browser=None, others=["Safari"]), True, "veo Safari"),
        (machine(system="Linux", browser=None, screen=False), False, "SSH"),
        (machine(system="Linux", browser="Chromium"), False, "tienes Chromium"),
    ],
)
def test_the_bundled_browser_only_when_it_helps(situation, bundled, words):
    wanted, why = instalar.recommend_browser(situation)
    assert wanted is bundled and words in why


def test_without_a_release_it_is_the_development_channel():
    assert instalar.Plan(False, False).target() == f"campus-usc @ {instalar.CANAL_DESARROLLO}"
    both = instalar.Plan(True, True)
    assert both.target().startswith("campus-usc[horarios,navegador] @ ")
    assert both.size_mb() == instalar.CORE_MB + instalar.BROWSER_MB


def test_a_published_version_is_an_exact_requirement():
    assert instalar.Plan(False, False, version="0.11.0").target() == "campus-usc==0.11.0"
    assert instalar.Plan(True, False, version="0.11.0").target() == "campus-usc[horarios]==0.11.0"


# --- the channel is decided, never guessed ------------------------------------------------


def test_without_a_published_version_it_does_not_install_main(monkeypatch, capsys):
    """No release is not a reason to install a branch behind your back."""

    monkeypatch.setattr(instalar, "publicada", lambda version=None: None)
    with pytest.raises(SystemExit):
        instalar.resolver(None)
    output = capsys.readouterr()
    assert "--desarrollo" in output.out + output.err


def test_a_network_failure_is_not_a_reason_to_install_main(monkeypatch, capsys):
    def sin_red(version=None):
        raise instalar.SinRed("sin red")

    monkeypatch.setattr(instalar, "publicada", sin_red)
    with pytest.raises(SystemExit):
        instalar.resolver(None)
    assert "No instalo lo último de main" in capsys.readouterr().err


def test_a_version_that_was_never_published_is_not_installed(monkeypatch, capsys):
    monkeypatch.setattr(instalar, "publicada", lambda version=None: None)
    with pytest.raises(SystemExit):
        instalar.resolver("0.10.0")
    assert "No hay ninguna versión publicada 0.10.0" in capsys.readouterr().err


def test_the_development_channel_is_asked_for_and_does_not_even_ask_github(monkeypatch, capsys):
    monkeypatch.setattr(instalar, "publicada", lambda version=None: pytest.fail("preguntó"))
    assert instalar.resolver(None, desarrollo=True) is None
    assert "canal de desarrollo" in capsys.readouterr().out


def test_si_takes_the_recommendation_without_asking(monkeypatch):
    monkeypatch.setattr("builtins.input", lambda prompt: pytest.fail("asked"))
    options = instalar.argparse.Namespace(si=True, horarios=None, navegador=None)
    plan = instalar.choose(machine(system="macOS", browser=None), options)
    assert plan == instalar.Plan(horarios=False, navegador=True)
    plan = instalar.choose(machine(), options)
    assert plan == instalar.Plan(horarios=False, navegador=False)


def test_answers_choose_the_parts(monkeypatch):
    answers = iter(["s", ""])  # add horarios, keep the recommendation for the browser
    monkeypatch.setattr("builtins.input", lambda prompt: next(answers))
    options = instalar.argparse.Namespace(si=False, horarios=None, navegador=None)
    plan = instalar.choose(machine(), options)
    assert plan == instalar.Plan(horarios=True, navegador=False)


def test_without_a_screen_it_never_offers_the_window(monkeypatch):
    asked = []
    monkeypatch.setattr("builtins.input", lambda prompt: asked.append(prompt) or "n")
    options = instalar.argparse.Namespace(si=False, horarios=None, navegador=None)
    plan = instalar.choose(machine(system="Linux", browser=None, screen=False), options)
    assert plan.navegador is False and all("navegador" not in q for q in asked)
    text = "\n".join(instalar.describe(machine(system="Linux", browser=None, screen=False)))
    assert "pegando la sesión" in text


def test_without_a_terminal_it_never_asks_nor_opens_the_login(monkeypatch, capsys):
    import io

    ran = []
    monkeypatch.setattr("sys.stdin", io.StringIO(""))  # curl | sh with no terminal, or CI
    monkeypatch.setattr("builtins.input", lambda prompt: pytest.fail("asked"))
    monkeypatch.setattr(instalar, "look", lambda: machine())
    monkeypatch.setattr(instalar, "install", lambda plan, version=None: 0)
    monkeypatch.setattr(instalar, "resolver", lambda version, desarrollo=False: None)
    monkeypatch.setattr(instalar.subprocess, "run", lambda *a, **k: ran.append(a))
    assert instalar.main([]) == 0
    assert ran == []  # no `campus entrar`
    assert "Sin terminal para preguntar" in capsys.readouterr().out


def test_simulating_installs_nothing(monkeypatch, capsys):
    monkeypatch.setattr(instalar, "look", lambda: machine())
    monkeypatch.setattr(instalar, "install", lambda plan, version=None: pytest.fail("installed"))
    monkeypatch.setattr(instalar, "resolver", lambda version, desarrollo=False: None)
    assert instalar.main(["--simular", "--si"]) == 0
    output = capsys.readouterr().out
    assert "Se instalará: el Campus" in output and "simulación" in output


# --- which files are installed ------------------------------------------------------------


def _con_datos(version: str = "0.11.0", *, faltan: tuple[str, ...] = ()):
    """A version whose hashes match the bytes a fake download will return."""

    datos: dict[str, bytes] = {}
    paquetes: dict[str, dict] = {}
    ficheros: dict[str, str] = {}
    for nombre in ("campus-usc", "campus-usc-core", "campus-usc-horarios"):
        if nombre in faltan:
            continue
        wheel = f"{nombre.replace('-', '_')}-{version}-py3-none-any.whl"
        datos[wheel] = f"wheel {nombre}".encode()
        paquetes[nombre] = {"wheel": wheel}
        ficheros[wheel] = hashlib.sha256(datos[wheel]).hexdigest()
    datos["constraints.txt"] = b"httpx==0.29.0\n"
    ficheros["constraints.txt"] = hashlib.sha256(datos["constraints.txt"]).hexdigest()
    return (
        instalar.Publicada(
            version=version,
            tag=f"v{version}",
            commit="0" * 40,
            paquetes=paquetes,
            ficheros=ficheros,
        ),
        datos,
    )


def test_the_release_command_uses_the_verified_folder(tmp_path):
    argumentos = instalar.argv("uv", instalar.Plan(True, False, version="0.11.0"), tmp_path)
    assert "--constraint" in argumentos and str(tmp_path / "constraints.txt") in argumentos
    assert "--find-links" in argumentos and str(tmp_path) in argumentos
    assert argumentos[-1] == "campus-usc[horarios]==0.11.0"
    assert "--no-config" in argumentos
    # fuera de la carpeta, las de fuera: el índice sigue haciendo falta, fijado por constraints
    assert "--no-index" not in argumentos


def test_the_development_channel_brings_its_own_pieces():
    argumentos = instalar.argv("uv", instalar.Plan(True, True))
    assert argumentos.count("--with") == 2
    assert any(item.startswith("campus-usc-core[browser-auth] @") for item in argumentos)
    assert any("#subdirectory=modulos/horarios" in item for item in argumentos)
    assert instalar.CANAL_DESARROLLO in argumentos[argumentos.index("--with") - 1]


def test_the_manifest_and_the_tag_have_to_be_the_same_version():
    publicada, _ = _con_datos("0.11.0")
    manifiesto = {
        "esquema": 1,
        "version": publicada.version,
        "commit": publicada.commit,
        "ficheros": publicada.ficheros,
        "paquetes": publicada.paquetes,
    }
    assert instalar.desde_manifiesto(manifiesto, "v0.11.0").version == "0.11.0"
    with pytest.raises(instalar.ArtefactoAlterado):
        instalar.desde_manifiesto(manifiesto, "v0.12.0")


def test_a_manifest_without_hashes_is_not_installable():
    with pytest.raises(instalar.ArtefactoAlterado):
        instalar.desde_manifiesto({"esquema": 1, "version": "0.11.0"}, "v0.11.0")


def test_a_piece_that_the_manifest_does_not_publish_is_an_error():
    publicada, _ = _con_datos(faltan=("campus-usc-horarios",))
    with pytest.raises(instalar.ArtefactoAlterado):
        publicada.requeridos(instalar.Plan(True, False, version="0.11.0"))


def test_the_verified_files_are_kept_for_the_next_time(monkeypatch, tmp_path):
    publicada, datos = _con_datos()
    monkeypatch.setattr(instalar, "pedir", lambda url: datos[url.rsplit("/", 1)[-1]])
    monkeypatch.setattr(instalar, "carpeta_artefactos", lambda version: tmp_path / version)
    ejecutado = []

    def run(args, **kwargs):
        ejecutado.append(args)
        return types.SimpleNamespace(returncode=0)

    monkeypatch.setattr(instalar.subprocess, "run", run)
    assert instalar.install(instalar.Plan(False, False, version="0.11.0"), publicada) == 0
    guardados = sorted(path.name for path in (tmp_path / "0.11.0").iterdir())
    assert "constraints.txt" in guardados
    assert any(name.startswith("campus_usc-0.11.0") for name in guardados)
    assert ejecutado and ejecutado[0][1:3] == ["tool", "install"]
    assert "--find-links" in ejecutado[0]  # se instala desde la carpeta descargada


def test_a_tampered_download_is_not_installed(monkeypatch, tmp_path):
    publicada, datos = _con_datos()
    roto = dict(datos)
    wheel = next(name for name in datos if name.startswith("campus_usc-"))
    roto[wheel] = b"otros bytes"
    monkeypatch.setattr(instalar, "pedir", lambda url: roto[url.rsplit("/", 1)[-1]])
    monkeypatch.setattr(instalar, "carpeta_artefactos", lambda version: tmp_path / version)
    ejecutado = []
    monkeypatch.setattr(
        instalar.subprocess,
        "run",
        lambda *a, **k: ejecutado.append(a) or types.SimpleNamespace(returncode=0),
    )
    assert instalar.install(instalar.Plan(False, False, version="0.11.0"), publicada) == 1
    assert ejecutado == []  # uv no llegó a ejecutarse: los bytes no eran los del manifiesto
    assert not (tmp_path / "0.11.0").exists()


def test_the_folder_is_the_same_one_the_program_uses(monkeypatch, tmp_path):
    from campus_usc import artefactos

    monkeypatch.setenv("CAMPUS_ARTEFACTOS", str(tmp_path))
    assert instalar.carpeta_artefactos("0.11.0") == artefactos.carpeta("0.11.0")


def test_going_back_is_asking_for_that_version(monkeypatch, capsys):
    atras, _ = _con_datos("0.10.0")
    monkeypatch.setattr(instalar, "look", lambda: machine())
    monkeypatch.setattr(instalar, "install", lambda plan, version=None: pytest.fail("installed"))
    monkeypatch.setattr(instalar, "resolver", lambda version, desarrollo=False: atras)
    assert instalar.main(["--simular", "--si", "--version", "0.10.0"]) == 0
    output = capsys.readouterr().out
    assert "la versión 0.10.0 publicada" in output
    assert "campus-usc==0.10.0" in output
