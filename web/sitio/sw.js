/* Service worker del sitio de presentación.
 *
 * Guarda la guía para leerla sin conexión. No hay backend, así que no hay nada
 * más que cachear: ni sesiones, ni datos del Campus, ni preferencias.
 *
 * Todas las rutas son relativas a la raíz del sitio, que es el ámbito del
 * propio service worker; así funciona igual en la raíz de un dominio que en un
 * proyecto de GitHub Pages servido en /campus-usc/.
 */

const VERSION = "campus-usc-v2";

const PAGINAS = [
  "",
  "404.html",
  "conectar/",
  "permisos/",
  "demo/",
  "movil/",
  "ordenador/",
  "claude/",
  "chatgpt/",
  "cli/",
  "descargas/",
  "faq/",
  "privacidad/",
  "accesibilidad/",
  "beta/",
  "app/",
  "gl/",
  "gl/conectar/",
  "gl/permisos/",
  "gl/demo/",
  "gl/movil/",
  "gl/ordenador/",
  "gl/claude/",
  "gl/chatgpt/",
  "gl/cli/",
  "gl/descargas/",
  "gl/faq/",
  "gl/privacidade/",
  "gl/accesibilidade/",
  "gl/beta/",
  "gl/app/",
];

const RECURSOS = [
  "estilos/estilo.css",
  "favicon.svg",
  "manifest.json",
  "pwa.js",
  "app/lista.js",
  "iconos/apple-touch-icon.png",
  "iconos/icono-192.png",
  "iconos/icono-512.png",
];

const PRECARGA = PAGINAS.concat(RECURSOS);

function absolute(relativa) {
  return new URL(relativa, self.registration.scope).href;
}

self.addEventListener("install", (evento) => {
  evento.waitUntil(
    caches
      .open(VERSION)
      .then((cache) => cache.addAll(PRECARGA.map(absolute)))
      .then(() => self.skipWaiting())
  );
});

self.addEventListener("activate", (evento) => {
  evento.waitUntil(
    caches
      .keys()
      .then((claves) =>
        Promise.all(claves.filter((clave) => clave !== VERSION).map((clave) => caches.delete(clave)))
      )
      .then(() => self.clients.claim())
  );
});

self.addEventListener("fetch", (evento) => {
  const peticion = evento.request;
  if (peticion.method !== "GET") return;
  if (new URL(peticion.url).origin !== self.location.origin) return;

  // Las páginas se piden a la red y, si no hay, se sirve la copia guardada.
  if (peticion.mode === "navigate") {
    evento.respondWith(
      fetch(peticion)
        .then((respuesta) => {
          const copia = respuesta.clone();
          caches.open(VERSION).then((cache) => cache.put(peticion, copia));
          return respuesta;
        })
        .catch(() =>
          caches
            .match(peticion, { ignoreSearch: true })
            .then((guardada) => guardada || caches.match(absolute("404.html")))
        )
    );
    return;
  }

  // Los recursos van primero de la caché y se refrescan por detrás.
  evento.respondWith(
    caches.match(peticion).then((guardada) => {
      const red = fetch(peticion)
        .then((respuesta) => {
          if (respuesta.ok) {
            const copia = respuesta.clone();
            caches.open(VERSION).then((cache) => cache.put(peticion, copia));
          }
          return respuesta;
        })
        .catch(() => guardada);
      return guardada || red;
    })
  );
});
