# web — sitio de presentación

Páginas estáticas del proyecto, en castellano y gallego. Fase 5 de la hoja de
ruta, más el plan de la fase 6. Sin backend, sin cuentas, sin analítica y sin
recursos de otros servidores.

Escrito para leerse primero en un iPhone o un iPad: el CSS parte de una columna
y añade `min-width`, nunca al contrario.

## Lo que hay

```
web/
├── sitio/                    lo que se publica
│   ├── index.html            portada (castellano; el gallego en gl/)
│   ├── conectar/             el acceso privado desde el móvil: diseño y bloqueo
│   ├── permisos/             los cinco permisos, las nueve operaciones y la revocación
│   ├── demo/                 seis pantallas de demostración, con proveedor ficticio
│   ├── movil/                empezar desde Safari, sin terminal
│   ├── ordenador/            el camino del ordenador (secundario)
│   ├── claude/               Claude: local hoy, remoto en diseño
│   ├── chatgpt/              requisitos pendientes, sin fecha
│   ├── cli/                  el comando campus
│   ├── descargas/            sin versión publicada, y por qué
│   ├── faq/
│   ├── privacidad/
│   ├── accesibilidad/
│   ├── beta/                 plan de la beta voluntaria
│   ├── app/                  la lista local (única página con lógica propia)
│   ├── gl/                   las mismas páginas en galego
│   ├── 404.html
│   ├── estilos/estilo.css    una sola hoja, mobile-first
│   ├── iconos/               PNG generados por herramientas/iconos.py
│   ├── manifest.json         aplicación web instalable
│   ├── sw.js                 copia para leer sin conexión
│   └── pwa.js                registra el service worker
├── herramientas/
│   ├── comprobar.py          enlaces, accesibilidad básica y reglas del proyecto
│   ├── comprobar_sitio.py    la lógica de lo anterior
│   ├── construir.py          genera web/dist, y no publica nada
│   ├── iconos.py             dibuja los PNG sin dependencias
│   └── enlaces-permitidos.txt  los únicos enlaces externos admitidos
├── pruebas/test_sitio.py     pruebas del sitio, del contrato y de las herramientas
└── dist/                     lo construido (en .gitignore)
```

El contrato del acceso remoto que estas páginas explican está en
[`docs/remoto/contrato.md`](../docs/remoto/contrato.md) y, legible por máquina,
en [`docs/remoto/contrato.json`](../docs/remoto/contrato.json). Las pruebas
comprueban que las pantallas y el contrato dicen lo mismo.

## Verlo en local

```sh
cd web/sitio && python3 -m http.server 8000
```

Después, `http://localhost:8000/` para el castellano y
`http://localhost:8000/gl/` para el gallego. El service worker necesita
`http://` o `https://`; abrir los archivos con `file://` desactiva el modo sin
conexión, y las pruebas no lo detectarían.

## Comprobar y construir

```sh
python3 web/herramientas/comprobar.py                      # enlaces y accesibilidad
python3 -m unittest discover -s web/pruebas                # todas las pruebas
python3 web/herramientas/construir.py                      # genera web/dist
python3 web/herramientas/construir.py --base-url https://…  # con canonical y sitemap
```

`construir.py` comprueba antes y después de copiar: si algo está mal, no deja
una carpeta a medias.

## Publicar (no está hecho)

Ningún despliegue está autorizado ni configurado. Cuando lo esté, cualquiera de
las dos opciones gratuitas sirve:

- **Cloudflare Pages**: comando de construcción
  `python3 web/herramientas/construir.py --base-url $URL`, salida `web/dist`.
  Lee `_headers`, que el build escribe con CSP, `Referrer-Policy` y
  `X-Content-Type-Options`.
- **GitHub Pages**: publicar `web/dist`. El build escribe `.nojekyll`. Las
  cabeceras de `_headers` no se aplican aquí: es una limitación conocida.

Ninguna de las dos se ha activado, y no hay flujo de trabajo en `.github/` para
el sitio: enganchar las pruebas a CI es una línea en `ci.yml`, y ese archivo lo
toca el integrador (PR #13) en esta misma tanda.

## Reglas que las pruebas hacen cumplir

- Todos los enlaces internos existen y las anclas apuntan a algo.
- Los enlaces externos están en `enlaces-permitidos.txt`. Una dirección
  inventada, un «próximamente» o un archivo `.zip` que no existe hacen fallar la
  comprobación.
- Cada página tiene `lang`, un solo `h1`, navegación con `aria-label`, enlace de
  salto al contenido, tablas con `caption` y `scope`, imágenes con `alt` y
  botones con texto.
- La navegación y el pie son idénticos en todas las páginas de cada idioma, y
  cada página apunta a su pareja en el otro idioma, y la pareja de vuelta.
- No hay `max-width` en la hoja: si alguien la convierte en un sitio de
  escritorio estrechado, las pruebas fallan.
- Nada se carga de otro servidor, no hay rastreadores y no hay texto de
  plantilla.
- El manifiesto y sus iconos existen y declaran el tamaño real; el service worker
  solo precarga archivos que existen.
- **Ninguna página pide credenciales:** ni `type="password"`, ni campos con
  `contraseña`, `sesión`, `cookie`, `token` o `credencial` en su nombre.
- **Toda pantalla de demostración se identifica:** cada bloque con clase
  `demo__pantalla` lleva su insignia «Demostración» y la página dice que el
  proveedor es ficticio.
- **Ninguna página afirma que el acceso remoto ya funciona:** hay una lista de
  frases prohibidas («ya puedes conectar», «login USC operativo»…).
- **Ninguna página queda huérfana:** todas se alcanzan desde la portada.
- **El contrato y las pantallas dicen lo mismo:** cada permiso del contrato
  aparece en las dos versiones de `/permisos/`, cada operación irreversible
  aparece en la confirmación de `/demo/`, y toda escritura exige confirmación.

## Límites conocidos

- No hay auditoría formal de accesibilidad ni pruebas con VoiceOver en un
  dispositivo real. Lo que se afirma es lo que se puede ver en el código.
- No se ha revisado en un iPhone o iPad físico: el CSS está escrito para móvil y
  probado con las comprobaciones de arriba, no a ojo en un aparato.
- La navegación y el pie están repetidos en las 31 páginas. No hay plantilla en
  el repositorio: si cambia un enlace de la navegación, hay que tocar todas, y
  las pruebas avisan si quedan desiguales.
- Las pantallas de demostración son HTML estático: enseñan el flujo, no lo
  ejecutan. No hay botón que se pueda pulsar porque no hay nada detrás.
- El contrato es de diseño: no hay servidor, ni OAuth propio, ni endpoint de
  revocación. Lo que falta de cada línea está en
  `docs/remoto/contrato.md`.
- Las tablas se desplazan en horizontal dentro de su caja en pantallas muy
  estrechas; es legible, pero incómodo con texto muy grande.
- `canonical` y `hreflang` solo existen si se construye con `--base-url`: sin
  dirección pública no se inventan.
- La app no lee el Campus y no puede hacerlo. El detalle está en
  `docs/pwa.md`.
