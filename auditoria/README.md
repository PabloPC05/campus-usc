# Auditoria remota independiente (fase de estabilizacion, rama `stabilize/remote-audit`)

Esto no es una revision de lectura: son pruebas sinteticas que se ejecutan y que **demuestran o
refutan** afirmaciones concretas de los PR #16 y #24-#28 del trabajo remoto. Ningun controlador
toca el Campus real, ni llaveros, ni sesiones, ni credenciales: todo ocurre sobre proveedores
simulados y fixtures inventadas.

Base auditada: `0926671` (#13). Los SHA auditados se fijan aqui, no se siguen ramas:

| PR | Rama | SHA auditado |
|---|---|---|
| #16 | `design/mcp-remoto` | `605084bad4c461ebc3f7f4f3bea54f553389f4af` |
| #24 | `remote/multiuser` | `c752cbbf72058b5ff770f68bef95d377d7094313` |
| #25 | `remote/write-safety` | `076547cd6bd808e7ba217291946db4e8b29535ff` |
| #26 | `remote/claude-package` | `81d3ef4adb729d67d0a8e5117e0f53ca9aee2dcb` |
| #27 | `remote/infra` | `866c03e1023b860d15e93923e362fb985721c1d7` |
| #28 | `remote/security-review` | `4819f363806a4b91715c51b6d767d9387a1d9d3c` |

## Como se ejecuta

```bash
# desde la raiz del repositorio, con un entorno que tenga pytest y pytest-asyncio
python -m pytest auditoria/tests -q

# o un controlador suelto, para leer su JSON de evidencias
python -m auditoria.pruebas.escrituras_carreras 076547c
```

`auditoria/lote.py` extrae cada SHA con `git archive` a un directorio temporal (no crea ramas,
no toca worktrees, no modifica el arbol) y ejecuta cada controlador en un subproceso con el
`PYTHONPATH` de su snapshot, de modo que nunca se importa el motor de la rama en curso en lugar
del codigo auditado. Cada controlador comprueba ademas en que fichero ha resuelto el import y
falla si no es el snapshot.

## Que significa cada resultado

Cada controlador devuelve una lista de comprobaciones con `ok` y `evidencia`. `ok` es el
**invariante que la rama afirma**, no la gravedad del fallo:

- `ok: true` — el invariante se sostiene; la prueba lo respalda.
- `ok: false` — el invariante se rompe; la evidencia dice como.

`auditoria/tests/test_auditoria.py` fija para cada comprobacion el valor esperado hoy. Las que
hoy se rompen van marcadas `xfail(strict=True)` con el identificador del hallazgo del informe
(`INFORME-AUDITORIA-REMOTA.md`): la suite queda verde y, en cuanto alguien arregle el codigo, la
prueba pasa a `XPASS` y avisa de que el informe hay que actualizarlo.

## Limites

- No se certifica ningun despliegue: nada de esto sale de la maquina ni se ha publicado.
- Los hallazgos sobre exposicion en red son **potenciales**: dependen de banderas y de un
  despliegue que este trabajo no hace.
- Este arnes no sustituye a la revision del conjunto integrado, que va despues.
