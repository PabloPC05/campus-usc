# PWA ligera: qué se puede y qué no se puede con un sitio estático

Evaluación hecha para la fase 5 de la hoja de ruta (web de presentación), con la
prioridad puesta en quien estudia desde un iPhone o un iPad.

## Qué se ha decidido

Se incluye una aplicación web ligera, con manifiesto y service worker, que
**no lee el Campus**. Sirve para tres cosas y solo tres:

1. leer la guía sin conexión, con la copia guardada por el service worker;
2. llevar una lista propia de entregas y estudio, guardada en el dispositivo;
3. compartir esa lista con la hoja de compartir del sistema.

Se instala desde Safari con «Compartir → Añadir a pantalla de inicio». No hay
cuenta, ni servidor, ni analítica, ni cookies.

## Por qué no se puede leer el Campus desde el navegador

La sesión del Campus vive en una cookie `HttpOnly` del dominio del Campus. Una
página servida desde otro dominio —esta, o cualquier otra— no puede leerla, no
puede enviarla con sus peticiones y no puede abrir el Campus con ella. Además,
Moodle en la USC tiene desactivado el servicio web para aplicaciones
(`enablemobilewebservice = 0`), así que tampoco existe una vía de API para un
cliente sin sesión.

Consecuencias, que están escritas en el sitio:

- cualquier web que pida la contraseña de la USC para «enseñarte tus notas» está
  recogiendo credenciales, no leyendo el Campus;
- la única vía real hoy es un programa ejecutado en el ordenador de la persona,
  con la sesión guardada en su llavero;
- la vía que serviría al móvil es un servidor remoto propio, que no está
  desplegado ni decidido (fase 7 de la hoja de ruta).

## Qué se descartó y por qué

| Idea | Por qué no |
|---|---|
| Traer horarios o exámenes desde `usc.gal` en el navegador | Las páginas públicas no envían cabeceras CORS: el navegador bloquearía la lectura. Y hacerlo desde muchos móviles castigaría servidores que no son del proyecto. |
| Guardar la sesión del Campus en el navegador | No se puede técnicamente, y sería lo contrario de lo que defiende el proyecto. |
| Un backend pequeño para «hacer de puente» | Es el servidor remoto de la fase 7: exige aislamiento, consentimiento, revocación, coste y revisión. No se improvisa en la fase 5. |
| Analítica «solo para saber cuánta gente entra» | Contradice la privacidad que anuncia el sitio y no hace falta para nada. |
| Sincronizar la lista entre dispositivos | Requiere cuentas y servidor. La lista es un cuaderno local, y así se explica. |

## Cómo está hecho

- `manifest.json`: nombre, `start_url` y `scope` relativos (`"."`), para que
  funcione igual en la raíz de un dominio y en un proyecto de GitHub Pages
  servido en `/campus-usc/`.
- `sw.js`: precarga las 25 páginas y los recursos; las navegaciones van a la red
  y, si no hay, a la copia guardada; los recursos van a la caché y se refrescan
  por detrás. Solo se cachean peticiones `GET` del mismo origen.
- `pwa.js`: registra el service worker en todas las páginas. Es el único script
  de las páginas de contenido y no hace peticiones de red.
- `app/lista.js`: la lista. Guarda en `localStorage` y escribe el texto con
  `textContent`, nunca con `innerHTML`. Sin JavaScript, la página lo dice y el
  resto de la web sigue funcionando.
- `iconos/`: tres PNG generados por `web/herramientas/iconos.py`, con la marca
  propia del proyecto. `apple-touch-icon.png` va a sangre porque iOS pinta de
  negro la transparencia.

## Límites conocidos

- El modo sin conexión empieza a funcionar después de la primera visita; no hay
  precarga en la primera carga de la página.
- En iOS, el almacenamiento de una web añadida a la pantalla de inicio puede
  borrarse si el sistema libera espacio. La lista no está pensada para ser la
  única copia de nada importante.
- No hay auditoría formal de accesibilidad todavía, ni pruebas con VoiceOver en
  dispositivos reales: es lo primero que pide la beta.
- No hay cifrado ni bloqueo de la lista: cualquiera con el dispositivo
  desbloqueado puede abrirla.

## Cómo comprobarlo

```sh
python3 -m unittest discover -s web/pruebas
python3 web/herramientas/comprobar.py
```

Entre otras cosas, las pruebas verifican que el manifiesto y sus iconos existen,
que el service worker solo precarga archivos que existen de verdad, y que las
páginas de contenido no llevan más JavaScript que `pwa.js`.
