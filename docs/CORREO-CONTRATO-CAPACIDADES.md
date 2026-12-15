# Contrato de capacidades: correo en los paquetes de escritorio

Tres ramas trabajan en paralelo sobre cómo se instala y se ofrece este MCP en Claude Desktop,
ChatGPT Desktop y el asistente local de primer arranque. Esta rama **no toca su empaquetado**: lo
que hace es dejar escrito el contrato que tienen que consumir, para que el correo no se cablee de
tres maneras distintas ni se encienda por sorpresa en una instalación que nadie lo ha pedido.

Lo que esta rama sí cambia, y es todo lo que cambia en el registro: `mcp_usc/server.py` importa
`mcp_usc.correo` y llama a `registrar(mcp)` una vez, antes de `run()`. Nada más.

## Dos capas que no se mezclan

| Capa | Qué es | De quién depende |
|---|---|---|
| **Motor MCP local** | el servidor `mcp-usc serve`: STDIO estándar, Python 3.11+, sin sistema operativo privilegiado ni servicio del sistema | de nadie: corre en macOS, Windows y Linux por igual, y en eso no hay extras |
| **Motor de correo** | conseguir el permiso y, cuando exista, hablar con el buzón | de MSAL (opcional) y del llavero del sistema; **no** de Lisa, ni de NixOS, ni del Badulaque. El contrato de datos y las fixtures están en `docs/CORREO-CONTRATO-MOTOR.md`; un piloto en Rust está autorizado y **no** escrito |
| **Cliente propietario** | Claude Desktop, ChatGPT Desktop y su forma de declarar el servidor, sus permisos y su manifiesto | de ese cliente y de su rama; aquí solo se documenta el contrato que consumen |

Que el motor MCP sea STDIO estándar es lo que permite que la misma capacidad aparezca en los tres
clientes sin escribir tres veces nada. Lo que **no** se hace desde aquí es tocar el empaquetado de
cada uno.

## Identidad de la capacidad

| Dato | Valor |
|---|---|
| Identificador de capacidad | `correo_usc` |
| Estado | opcional, **apagada por defecto** |
| Interruptor | `MCP_USC_CORREO=1` (`si`, `true`, `yes` también valen) |
| Motor propio | no: este módulo no lee ni envía correo (`docs/CORREO-REUTILIZACION.md`) |
| Servidor propio | no: ni Lisa ni el Badulaque, todo en el equipo del alumno |
| Servidor MCP en la nube | no aplica: esto es STDIO local, como el resto |

## Superficie que publica

Cinco herramientas, todas con el prefijo `correo_usc_`, con estas anotaciones (las mismas que usa
el servidor para declarar el inventario): `correo_usc_estado` es solo lectura;
`correo_usc_previsualizar_desconexion` es vista previa; `correo_usc_conectar_cuenta`,
`correo_usc_elegir_cuenta` y `correo_usc_desconectar_cuenta` son efectos locales no destructivos y
no idempotentes (`openWorldHint` verdadero).

Sin `MCP_USC_CORREO=1` no aparece ninguna. El inventario congelado del servidor (cien herramientas)
sigue siendo cien: se comprueba en `mcp/tests/test_manifest.py`, `mcp/tests/test_mcp_stdio.py` y
`mcp/tests/correo/test_correo_herramientas.py`.

## Variables de entorno que el paquete puede ofrecer

Las de `docs/CORREO-MODULO.md`. Para el paquete, lo mínimo es: `MCP_USC_CORREO`,
`MCP_USC_CORREO_CLIENT_ID` y, si se quiere acotar la universidad, `MCP_USC_CORREO_TENANT`. Las
demás tienen valores por defecto razonables y no hace falta enseñarlas.

Reglas que el paquete **debe** respetar:

1. **No encender la capacidad sola.** Ni al instalar, ni al actualizar, ni porque el cliente lo
   pida. Un módulo que abre un navegador y pide permisos de un buzón no se enciende por defecto.
2. **No traer un identificador de cliente.** Ni de Thunderbird ni de Office ni de ninguna CLI de
   Microsoft: el módulo los rechaza, y el paquete no debe empaquetar la tentación.
3. **Enseñar el estado, no los tokens.** `correo_usc_estado` es la herramienta para mostrar si está
   configurado; nunca se guardan tokens en un archivo del paquete, ni en el registro de
   instalación.
4. **No decidir la cuenta.** La elige la persona con `correo_usc_elegir_cuenta`.
5. **Fallar cerrado y contarlo.** Sin llavero del sistema, sin MSAL o sin aplicación registrada, el
   módulo dice qué falta. El paquete no debe reintentar en silencio ni simular que funciona.

## Dependencia

El módulo necesita MSAL, y **solo el módulo**: el servidor arranca sin él y lo declara en
`faltan_dependencias`. Para el empaquetado, la línea que corresponde es un extra, no una
dependencia obligatoria, con la misma versión de las cuatro piezas cuando toque:

```toml
[project.optional-dependencies]
correo = ["msal>=1.31,<2"]
```

y la referencia interna, cuando exista el extra que lo instale junto con el paquete, iría con
versión exacta como las demás (`campus-usc-core[correo]==0.11.0`), no con una URL de rama: lo pide
`ci/dependencias_internas.py` y lo explica `DISTRIBUCION.md`.

Esta rama **no modifica** `pyproject.toml`, `instalar.py`, `instalar.sh`, `instalar.ps1`,
`ci/distribucion.py` ni `DISTRIBUCION.md`: son precisamente los ficheros donde las tres ramas de
escritorio y la de distribución están trabajando. Decidir dónde entra el extra y con qué nombre
público es de quien lleve el paquete; aquí solo queda el requisito y el nombre canónico.

## Cómo debe aparecer en un cliente (Claude Desktop, ChatGPT Desktop)

- El servidor es el mismo de siempre (`mcp-usc serve`), con las variables de arriba en su bloque de
  entorno. No hace falta otro ejecutable ni otro transporte.
- Si el cliente pide una lista de capacidades para su manifiesto, `correo_usc` es la capacidad y
  las cinco herramientas son su superficie, con las anotaciones de arriba.
- Si el paquete muestra una casilla «Correo universitario», su texto debe decir las tres cosas que
  importan: **(a)** requiere registrar tu propia aplicación en Microsoft Entra, **(b)** el permiso
  lo tiene que consentir la universidad, y **(c)** este módulo solo guarda el acceso: no lee ni
  envía correo todavía.
- Nada de esto necesita red al instalar: es una variable de entorno y una dependencia opcional.

## Qué se comprueba antes de fusionar cualquiera de las tres ramas

- `python -m pytest mcp/tests/correo` pasa (107 pruebas, sin red) en macOS, Windows y Linux: la
  matriz de `ci.yml` ya corre `mcp` en los tres, e instala MSAL para la prueba de la biblioteca real.
- `python -m pytest` en `mcp/` sigue en verde (1146 pruebas), con el inventario congelado intacto.
- El paquete no enciende `MCP_USC_CORREO` por su cuenta: se revisa en su propio diff.
- El paquete no incluye ningún identificador de cliente ni ningún token: se revisa en su propio
  diff, y el módulo rechaza el más habitual de todos modos.
- Ninguna de las tres ramas introduce una dependencia de sistema operativo para esta capacidad: ni
  NixOS, ni systemd, ni rutas de Lisa. El llavero del sistema y MSAL bastan.
- Ninguna rama anuncia lectura de correo mientras no haya motor: hoy `correo_usc_estado` dice
  `lectura_de_mensajes.disponible = false`, y el paquete no debe prometer lo contrario.
