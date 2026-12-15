# Contrato con `rust/parity-harness`

`rust/parity-harness` es otra rama, con su propio worktree y su propio workspace. Este documento
es el acuerdo entre las dos: qué ficheros son de quién, en qué formato se hablan y qué comandos
puede dar por hechos el arnés. **Nada de aquí autoriza a tocar la otra rama.**

## Reparto de ficheros

| Ruta | Dueño | Notas |
| --- | --- | --- |
| `rust/Cargo.toml`, `rust/Cargo.lock` | piloto | `members = ["crates/*"]`, `exclude = ["parity-harness"]` |
| `rust/crates/**` | piloto | seis crates; el sexto, `campus-writes`, no está conectado al servidor |
| `rust/fixtures/**` | piloto | fixtures sintéticos, dorados y contratos de herramientas |
| `rust/docs/**` | piloto | esta documentación |
| `rust/tools/**` | piloto | generadores de dorados y de medidas (solo desarrollo) |
| `rust/parity-harness/**` | arnés | invisible para el workspace del piloto |

Cuando las dos ramas se junten, el arnés puede añadirse como miembro del workspace del piloto
(quitando su `exclude`) o quedarse como workspace independiente. Esa decisión es del integrador, no
de este piloto.

## Lo que el arnés puede ejecutar

Todo lo que necesita ya está en el binario, sin red y sin variables raras:

| Comando | Qué devuelve | Para qué lo usa el arnés |
| --- | --- | --- |
| `campus-mcp-rs serve` (o sin argumentos) | servidor MCP por stdio, JSON-RPC por línea | hablar protocolo de verdad |
| `campus-mcp-rs manifest` | `{"server": {...}, "tools": [...]}` en JSON | comparar el anuncio con `fixtures/golden/tools_manifest.json` |
| `campus-mcp-rs call <tool> [json]` | el texto exacto de `content[0].text` | comparar una respuesta sin montar el protocolo |
| `campus-mcp-rs doctor` | transporte, reloj y herramientas | comprobar el entorno |

Contrato de salida de `call`: escribe en **stdout** exactamente el mismo texto que el servidor
pondría en `content[0].text`, sin añadir nada. En **stderr** escribe el texto del error y sale con
código 1 cuando la herramienta falla (con `isError` en el cable, el código de salida es 0 porque el
protocolo funcionó). Un `--humano` cambia la salida a texto de terminal y **no** es lo que el arnés
debe usar para comparar.

## El reloj

`list_pending_work` depende de «ahora». El arnés lo congela con:

```bash
CAMPUS_USC_RS_AHORA=1765000000 cargo run --release -- call list_pending_work
```

Sin esa variable se usa el reloj del sistema. Los dorados del piloto se generaron con
`ahora = 1765000000`; el valor está guardado en `fixtures/golden/pilot_cases.json`.

## Formato de los dorados

`fixtures/golden/pilot_cases.json`:

```json
{
  "oraculo": "Python campus-usc",
  "revision": "<sha del repositorio Python con el que se generó>",
  "ahora": 1765000000,
  "generado_con": "rust/tools/python-oracle/make_golden.py",
  "casos": [
    {
      "nombre": "pendiente_una_parte",
      "herramienta": "simulate_grade",
      "argumentos": {"parts": [ ... ]},
      "texto": "<lo que el servidor Python pone en content[0].text>",
      "es_error": false
    }
  ]
}
```

`fixtures/golden/micro_cases.json` guarda las piezas sueltas (`html`, `marcas`, `claves`,
`numeros`, `saneados`), con la misma idea: entrada y salida esperada del oráculo.

`fixtures/protocol/tools/<nombre>.json` es la entrada completa de `tools/list` de cada herramienta
implementada, copiada del oráculo con `exclude_none`. Es lo que se anuncia.

## Reglas que el arnés puede exigir

1. Las cuatro herramientas anunciadas son exactamente
   `get_my_grades`, `list_courses`, `list_pending_work`, `simulate_grade`, en ese orden.
2. Ninguna otra herramienta aparece en `tools/list`, y las instrucciones del saludo dicen que hay
   cuatro.
3. Para cada caso del dorado, el texto de Rust es idéntico byte a byte al del oráculo.
4. stdout solo lleva mensajes JSON-RPC; ni avisos, ni banners, ni trazas.
5. Cerrar la entrada termina el proceso con código 0, tanto tras el saludo como antes de él.
6. En reposo no hay CPU, ni conexiones, ni procesos hijos.

## Reglas que el piloto espera del arnés

1. No escribe en `rust/crates/**`, `rust/fixtures/**` ni `rust/Cargo.*`.
2. Si un caso del arnés no coincide, primero se comprueba si el dorado es de la misma revisión del
   oráculo (`"revision"` en el JSON). Un dorado viejo se regenera, no se «arregla».
3. Si encuentra una divergencia real, se anota en `docs/PARITY-LEDGER.md` con su motivo; no se
   cambia el Rust para que pase sin entender por qué fallaba.

## Cómo regenerar los dorados (lado piloto)

```bash
python3 rust/tools/python-oracle/make_synthetic.py      # payloads de Moodle sintéticos
PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_golden.py
PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_micro_goldens.py
python3 rust/tools/python-oracle/make_parity_ledger.py  # docs/PARITY-LEDGER.md
```

Los tres necesitan el entorno fijado por `constraints.txt`, no tocan la USC y no ejecutan código
de terceros. `make_golden.py` además comprueba, arrancando el servidor Python, que el texto que
genera es exactamente el que el servidor escribe en el cable.
