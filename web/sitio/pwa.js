/* Registra el service worker que guarda la guía para leerla sin conexión.
 *
 * Es el único script de las páginas de contenido, pesa menos de un kilobyte y
 * no habla con nadie: si falla, se pierde lo de «sin conexión» y nada más.
 */

(function () {
  "use strict";

  if (!("serviceWorker" in navigator)) {
    return;
  }

  var etiqueta = document.querySelector("script[data-sw]");
  if (!etiqueta) {
    return;
  }

  var ruta = etiqueta.getAttribute("data-sw");
  if (!ruta) {
    return;
  }

  window.addEventListener("load", function () {
    navigator.serviceWorker.register(ruta).catch(function () {
      /* Sin service worker se sigue leyendo la web; solo falta el modo sin conexión. */
    });
  });
})();
