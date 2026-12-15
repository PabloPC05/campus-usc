# Consolidación local: qué hay en esta rama y qué no

Estado de `stabilize/core-integration` (PR #34, **draft**) sobre la base `0926671` de
`integration/campus-feature-batch`. Nada de esto está fusionado en `main`, no se ha publicado
ninguna release ni etiqueta, y ningún prototipo remoto entra aquí.

## Qué se integra

| commit | origen | qué trae |
|---|---|---|
| `138116b` | #18 `c5ab8f2` | paridad MCP: búsqueda, cambios por cuenta, simular, calendario en texto |
| `b705a1d` | #20 `fe00841` | autenticación única en `core.auth_flow` |
| `b2b466d` | #20 `896c609` | el Tab no arrastra `asyncio` (Windows) |
| `4062ac2` | propio | el Tab no arrastra BeautifulSoup (regresión de #18, medida) |
| `9eeb773` | #29 `f26b086` | la instantánea no acaba en la carpeta de la cuenta siguiente |
| `8708916` | #30 `3aaaa09` | el instalador de una versión va fijado a su etiqueta y a su sha256 |
| `ba83e9a` | propio | una etiqueta no es una cerradura y un hash no es una firma |
| `8e9bb65` | #31 `83e1ca0` | el contador se lee dentro del candado |
| `8294311` | #31 `f60af6f` | arnés sintético multiusuario de #28 |
| `794b6b1` | #31 `eedbc40` | lecturas con efecto: matriz y contract tests |
| `361f179` | propio | Windows no tiene 0600: la prueba exige lo que la plataforma da |
| `e6984a5` | propio | la prueba de caché miraba una carpeta vacía; el registro no se comprobaba |
| `7c8ed9c` | propio | perfil y preferencias: 0600, 0700 y escritura atómica |
| `0686c8a` | #33 `b8b27ca` (parcial) | inventario congelado de la superficie MCP |

## Matriz de PR

**Subsumidas por esta rama** (no se cierran desde aquí; se cierran cuando se fusione):

| PR | cabeza | dónde queda |
|---|---|---|
| #3–#12, #14, #15 | ya en #13 | intactas: sus commits siguen siendo ancestros (`17510d0`, `d1aa7a7`, `14ae44c`, `8b98f6d`, `241bf91`, `adab175`, `c40659d`, `f357bbe`, `0816c63`, `a4d671b`, `42062c7`, `b32f137`+`f6ff8fe`) |
| #18 | `c5ab8f2` | `138116b` + el arreglo del Tab `4062ac2` |
| #20 | `896c609` | `b705a1d` + `b2b466d` |
| #29 | `f26b086` | `9eeb773` |
| #30 | `3aaaa09` | `8708916` + `ba83e9a` |
| #31 | `eedbc40` | `8e9bb65`, `8294311`, `794b6b1` + `e6984a5` |
| #33 | `b8b27ca` | solo el inventario, `0686c8a` |

**No subsumidas, fuera de esta rama:**

- **#21** (`28b3cda`, documentación de la vía móvil), **#22** (`904f684`, registro de PR): fuera de
  encargo, abiertas.
- **#32** (`84bab02`, auditoría remota): **no se integra**. De ella se aprovecha un solo hallazgo,
  C-01 (la prueba de caché era vacua), corregido en `e6984a5`. Su arnés y su informe auditan
  prototipos remotos, que no entran.
- **#33** en su mayor parte: el prototipo modular (`variante.py`, `variante_modular.json`,
  `test_superficie_modular.py`) se queda fuera. No cambia la superficie de herramientas y no se
  publica ninguna tasa de acierto.
- `stabilize/remote-*`, `design/mcp-remoto`, `remote/*`: prototipos remotos, fuera.

## Inventario congelado

Cien herramientas, **congeladas** hasta la integración a `main`. El número está en seis sitios
(`TOOL_INVENTORY` y cinco pruebas de contrato); `benchmarks/mcp_tool_surface/inventario.py` lo
comprueba contra el servidor vivo y falla si alguien añade o quita una herramienta sin pasar por
aquí. Medido en este árbol: 100 herramientas, 60 926 bytes de `tools/list`, contrato
`28b776265f2f3f8e…`, 77 de solo lectura y 23 con efecto.

## Riesgo residual, dicho sin adornos

1. ~~**`store.publish` valida y luego escribe; no hay cerrojo compartido entre procesos.**~~
   **Cerrado** por el cerrojo de `campus_usc_core.filelock` (rama `desktop/local-onboarding`):
   `publish`, `update`, `learn_identity` y `forget_identity` hacen su lectura-modificación-escritura
   dentro de `_store.lock`, y la revalidación de cuenta, huella de credencial y generación ocurre
   **dentro** del cerrojo. Lo que sigue fuera, y se dice en el docstring: otra máquina, y cualquier
   escritor que no tome el cerrojo (una versión anterior, un archivo editado a mano); a ese se le
   sigue parando revalidando, no confiando en la comprobación previa. El cerrojo falla cerrado: si
   no se puede tomar en cinco segundos, no se escribe.
2. ~~**Credenciales: escritura atómica 0600, pero leer-modificar-escribir sin cerrojo.**~~
   **Cerrado** para el archivo privado y el de estado, con un cerrojo de carpeta que **no** abraza
   ninguna llamada al llavero (desbloquearlo puede esperar a una persona). Lo que sigue fuera: el
   llavero no tiene compare-and-swap portable y hay una sola entrada, así que dos `campus entrar`
   simultáneos pueden perder la segunda escritura **en el llavero**; el archivo privado ya no.
   Además, en la distribución de escritorio la política estricta
   (`USC_CREDENTIALS_KEYRING=required`) no cae al archivo en claro: si no hay llavero, lanza
   `KeyringUnavailable` y no guarda nada.
3. **Windows no tiene 0600.** `os.chmod` solo mueve el bit de solo lectura; el resto lo decide la
   ACL de NTFS. Las pruebas lo dicen así en vez de fingir bits que no existen, y en POSIX se exige
   0600 exacto.
4. **Etiqueta y hash son una convención, no una cerradura.** Un asset de release se queda quieto
   mientras nadie edite la release, y el sha256 del bootstrap es integridad **dentro** de la
   release, no una firma: quien pueda reescribir la release reescribe los dos. El atestado de
   procedencia sigue explícitamente fuera (ver `DISTRIBUCION.md`, «Límites de confianza»).
5. **`ROADMAP.md`/`REMOTO.md`** ya no dicen que #18 y #20 estén fuera; el registro de `REMOTO.md`
   apunta a esta rama y avisa de que `97b6ea4` (el #20 anterior al rebase) no debe fusionarse.

## Onboarding y piloto Rust

La pantalla gráfica, su contrato portable y la comparación medida de toolkits están en
[`ONBOARDING-ESCRITORIO.md`](ONBOARDING-ESCRITORIO.md) y [`RUST-GUI.md`](RUST-GUI.md). En corto:
una sola UI Qt para macOS, Windows y Linux, el motor Python como dueño de la autenticación, y un
cliente del contrato escrito en Rust que demuestra que la GUI puede cambiar de lenguaje sin
duplicar la escalera. Nada de eso se ha empaquetado, publicado ni fusionado.

## Lo que no se ha verificado

- **Windows y Linux de verdad**: aquí solo hay macOS. Los tres fallos de Windows que traía la tanda
  se diagnosticaron por sus logs y se corrigieron en el código de las pruebas o en la prueba misma
  (decodificación UTF-8 del bootstrap, modos POSIX inexistentes, sockets del bucle de eventos), pero
  **la matriz de CI no se da por verde hasta verla**.
- **Nada del Campus real**: ni sesión, ni llavero, ni credenciales, ni red. Todo con fixtures
  sintéticas.
- **Ninguna publicación**: ni release, ni etiqueta, ni despliegue.
