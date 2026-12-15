/* La lista de la app: un cuaderno local, sin cuenta y sin red.
 *
 * Todo el texto que se escribe se guarda en el almacenamiento del navegador de
 * este dispositivo. No hay peticiones de red en este archivo, y por tanto no
 * hay nada que pueda enviar datos a ninguna parte.
 *
 * El texto de la interfaz viene de atributos `data-*` del HTML, para que la
 * misma lógica sirva en castellano y en gallego.
 */

(function () {
  "use strict";

  var CLAVE = "campus-usc:lista:v1";
  var raiz = document.getElementById("lista");
  if (!raiz) {
    return;
  }

  var form = document.getElementById("lista-alta");
  var campo = document.getElementById("lista-texto");
  var contenedor = document.getElementById("lista-elementos");
  var vacia = document.getElementById("lista-vacia");
  var aviso = document.getElementById("lista-aviso");
  var botonCompartir = document.getElementById("lista-compartir");
  var botonBorrar = document.getElementById("lista-borrar");

  if (!form || !campo || !contenedor || !vacia || !aviso) {
    return;
  }

  var textos = raiz.dataset;
  var elementos = [];
  var seGuarda = true;

  function identificador() {
    if (window.crypto && window.crypto.randomUUID) {
      return window.crypto.randomUUID();
    }
    return String(Date.now()) + "-" + String(Math.random()).slice(2);
  }

  function anunciar(texto) {
    aviso.textContent = "";
    // Un cambio real de texto: si se repite la misma frase, el lector no la vuelve a decir.
    window.setTimeout(function () {
      aviso.textContent = texto;
    }, 30);
  }

  function leer() {
    var crudo;
    try {
      crudo = window.localStorage.getItem(CLAVE);
    } catch (error) {
      seGuarda = false;
      return [];
    }
    if (!crudo) {
      return [];
    }
    try {
      var datos = JSON.parse(crudo);
      if (!Array.isArray(datos)) {
        return [];
      }
      return datos
        .filter(function (item) {
          return item && typeof item.texto === "string" && item.texto.trim() !== "";
        })
        .map(function (item) {
          return {
            id: typeof item.id === "string" && item.id ? item.id : identificador(),
            texto: item.texto.trim().slice(0, 200),
            hecho: Boolean(item.hecho),
          };
        });
    } catch (error) {
      return [];
    }
  }

  function guardar() {
    if (!seGuarda) {
      return;
    }
    try {
      window.localStorage.setItem(CLAVE, JSON.stringify(elementos));
    } catch (error) {
      seGuarda = false;
      anunciar(textos.error || "");
    }
  }

  function pintar() {
    contenedor.textContent = "";
    elementos.forEach(function (item) {
      var fila = document.createElement("li");
      fila.setAttribute("data-hecho", item.hecho ? "si" : "no");

      var casilla = document.createElement("input");
      casilla.type = "checkbox";
      casilla.id = "elemento-" + item.id;
      casilla.checked = item.hecho;
      casilla.addEventListener("change", function () {
        alternar(item.id);
      });

      var etiqueta = document.createElement("label");
      etiqueta.setAttribute("for", casilla.id);
      etiqueta.textContent = item.texto;

      var quitar = document.createElement("button");
      quitar.type = "button";
      quitar.textContent = textos.borrar || "Quitar";
      quitar.setAttribute("aria-label", (textos.borrar || "Quitar") + ": " + item.texto);
      quitar.addEventListener("click", function () {
        quitarElemento(item.id);
      });

      fila.appendChild(casilla);
      fila.appendChild(etiqueta);
      fila.appendChild(quitar);
      contenedor.appendChild(fila);
    });

    vacia.hidden = elementos.length > 0;
  }

  function buscando(id) {
    return elementos.findIndex(function (item) {
      return item.id === id;
    });
  }

  function alternar(id) {
    var indice = buscando(id);
    if (indice === -1) {
      return;
    }
    elementos[indice].hecho = !elementos[indice].hecho;
    guardar();
    pintar();
  }

  function quitarElemento(id) {
    var indice = buscando(id);
    if (indice === -1) {
      return;
    }
    elementos.splice(indice, 1);
    guardar();
    pintar();
    anunciar(textos.quitado || "");
  }

  function textoDeLaLista() {
    var lineas = elementos.map(function (item) {
      return (item.hecho ? "[x] " : "[ ] ") + item.texto;
    });
    return lineas.join("\n");
  }

  function compartir() {
    if (elementos.length === 0) {
      anunciar(textos.vacio || "");
      return;
    }

    var texto = textoDeLaLista();

    if (navigator.share) {
      navigator
        .share({ title: document.title, text: texto })
        .catch(function () {
          /* Cancelar la hoja de compartir no es un error que haya que anunciar. */
        });
      return;
    }

    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard
        .writeText(texto)
        .then(function () {
          anunciar(textos.copiado || "");
        })
        .catch(function () {
          window.prompt(textos.compartir || "", texto);
        });
      return;
    }

    window.prompt(textos.compartir || "", texto);
  }

  function borrarTodo() {
    if (elementos.length === 0) {
      anunciar(textos.vacio || "");
      return;
    }
    if (!window.confirm(textos.confirmar || "")) {
      return;
    }
    elementos = [];
    try {
      window.localStorage.removeItem(CLAVE);
    } catch (error) {
      seGuarda = false;
    }
    pintar();
    anunciar(textos.quitado || "");
  }

  form.addEventListener("submit", function (evento) {
    evento.preventDefault();
    var limpio = campo.value.trim().slice(0, 200);
    if (limpio === "") {
      campo.focus();
      return;
    }
    elementos.push({ id: identificador(), texto: limpio, hecho: false });
    campo.value = "";
    guardar();
    pintar();
    anunciar(textos.anadido || "");
    campo.focus();
  });

  if (botonCompartir) {
    botonCompartir.addEventListener("click", compartir);
  }

  if (botonBorrar) {
    botonBorrar.addEventListener("click", borrarTodo);
  }

  // Otra pestaña abierta con la misma lista: se mantiene al día.
  window.addEventListener("storage", function (evento) {
    if (evento.key === CLAVE) {
      elementos = leer();
      pintar();
    }
  });

  elementos = leer();
  pintar();
})();
