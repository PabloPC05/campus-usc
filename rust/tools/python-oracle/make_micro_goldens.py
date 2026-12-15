"""Genera los dorados de las piezas sueltas del dominio, desde el propio oráculo.

Complementa a `make_golden.py`: allí se comparan herramientas completas, aquí las funciones
que el piloto reimplementó a mano (texto HTML, horas de Madrid, claves de nombre, números
escritos a mano y saneado de una respuesta). Son las que más fácil se desvían en silencio.

Uso:

    PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_micro_goldens.py
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
DESTINO = RAIZ / "fixtures" / "golden" / "micro_cases.json"

HTML = [
    None,
    "",
    "sin etiquetas",
    "<p>Hola</p>",
    "<script>alert(1)</script>texto",
    "<style>a{color:red}</style>visible",
    "<noscript>no</noscript>sí",
    "<svg><path d='M0'/></svg>después",
    "<b>a</b><i>b</i>",
    "&#233;l vive",
    "&amp;amp; doble",
    "&nbsp;x&nbsp;",
    "<div>a<br>b</div>",
    "<a href=\"x\">enlace</a>",
    "<SCRIPT>oculto</SCRIPT>visible",
    "<p>Entrega del <strong>informe</strong>: revisa las <em>citas</em>.</p>",
    "<ul><li>uno</li><li>dos</li></ul>",
    "  espacios   de   más  ",
    "&laquo;comillas&raquo; y &hellip;",
    "<!-- comentario -->texto",
    "<p>sin cerrar",
];

MARCAS = [
    0,
    1,
    820454400,
    1765000000,
    "1765000000",
    "0",
    "",
    1500000000,
    1700000000,
    2000000000,
    4102444800,
    -86400,
]

CLAVES = [
    "Prácticas",
    "  PRACTICAS ",
    "Exámen",
    "Straße",
    "ﬁchero",
    "Múltiples   espacios",
    "ÑANDÚ",
    "a-b",
]

NUMEROS = ["7,5", "7.5", "8", "", "abc", "Infinity", "  9  ", "1e2", "-3", "0,1"]

SANEADOS = [
    {
        "usergrades": [
            {
                "courseid": 101,
                "graderaw": 8.5,
                "feedback": "<p>Bien</p>",
                "token": "secreto",
                "wstoken": "otro",
                "sesskey": "xyz",
                "nested": {"password": "no", "ok": 1},
            }
        ],
        "url": "https://campusvirtual.usc.es/x.php?a=1&wstoken=abc&b=2#frag",
        "texto": "clave=secreta y api_key=otra",
    },
    {"vacio": [], "nulo": None, "cero": 0, "falso": False, "flotante": 1.5},
    {"lista": [{"servicesalt": "x", "resourcekey": "y", "visible": "z"}]},
]


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    from campus_usc_core.grade_simulation import clave, numero
    from campus_usc_core.security import html_to_text
    from campus_usc_core.domain import _timestamp
    from campus_usc_core.student_capabilities import sanitise_result

    html = [{"entrada": valor, "esperado": html_to_text(valor)} for valor in HTML]
    html.append(
        {
            "entrada": "<p>una etiqueta larga que se recorta</p>",
            "limite": 12,
            "esperado": html_to_text("<p>una etiqueta larga que se recorta</p>", limit=12),
        }
    )
    marcas = [{"entrada": valor, "esperado": _timestamp(valor)} for valor in MARCAS]
    claves = [{"entrada": valor, "esperado": clave(valor)} for valor in CLAVES]
    numeros = []
    for valor in NUMEROS:
        try:
            numeros.append({"entrada": valor, "esperado": str(numero(valor, que="x"))})
        except Exception as error:  # noqa: BLE001
            numeros.append({"entrada": valor, "error": str(error)})
    saneados = [
        {"entrada": valor, "esperado": sanitise_result(json.loads(json.dumps(valor)))}
        for valor in SANEADOS
    ]

    documento = {
        "oraculo": "Python campus-usc",
        "generado_con": "rust/tools/python-oracle/make_micro_goldens.py",
        "html": html,
        "marcas": marcas,
        "claves": claves,
        "numeros": numeros,
        "saneados": saneados,
    }
    DESTINO.parent.mkdir(parents=True, exist_ok=True)
    DESTINO.write_text(json.dumps(documento, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"escrito {DESTINO.relative_to(RAIZ)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
