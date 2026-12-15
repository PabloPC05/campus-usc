# Banco de la superficie MCP: lo que se conserva de #33

De #33 (`b8b27ca`) se conserva **el inventario y lo que se puede medir sin red**, no el prototipo
modular: `variante.py`, `variante_modular.json` y `test_superficie_modular.py` se quedan fuera de
la consolidación local. No cambian la superficie de herramientas, no se fusionan aquí y su prueba
es la que hacía rojo Windows (`socketpair` del bucle de eventos contra una prohibición de sockets
demasiado amplia).

## Qué hay aquí

| fichero | qué es |
|---|---|
| `inventario.py` | comprueba, contra el servidor vivo, que la superficie sigue congelada en 100 herramientas y que las seis de #18 conservan nombre, anotaciones y propiedades |
| `nuevas_18.json` | registro de esas seis, tomado del manifiesto de `c5ab8f2` |

```sh
python3 benchmarks/mcp_tool_surface/inventario.py
python3 benchmarks/mcp_tool_surface/inventario.py --json
```

Sale con 1 si aparece o desaparece una herramienta, si `TOOL_INVENTORY` deja de cuadrar con lo que
el servidor publica, o si una de las seis cambia de anotaciones o de propiedades.

## Medido en este árbol

Con las seis de #18 dentro (macOS, CPython 3.14.9):

| qué | valor |
|---|---|
| herramientas | **100** (4 recursos, 4 prompts) |
| bytes de `tools/list` | **60 926** |
| `contract_sha256` | `28b776265f2f3f8e…` (determinista; lo fija `test_manifest`) |
| anotaciones | 77 de solo lectura, 23 con efecto |
| efectos declarados | 20 escrituras con confirmación, 22 vistas previas, 1 escritura local, 2 lecturas con estado |

## Lo que este banco **no** dice

- **Ninguna tasa de acierto.** No se ha ejecutado ningún modelo ni se ha llamado a ninguna API de
  pago. «El texto de una herramienta distingue el candidato correcto de sus rivales» es una
  propiedad del texto, no una medida de que un modelo acierte.
- **Ningún ahorro de la variante modular.** Su 34 % de bytes era una hipótesis del prototipo, que
  no entra en esta rama; aquí solo está el coste real de la superficie explícita.
- **Ninguna latencia de una máquina concreta.** Los bytes son deterministas; los milisegundos no.
