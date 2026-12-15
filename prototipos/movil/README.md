# Prototipo: exportación explícita en iPhone e iPad

Núcleo de la única vía móvil que el proyecto puede defender hoy: **el alumno comparte lo que él
elige y nada más**. Sirve de banco de pruebas para una Share Extension o una acción de Atajos,
sin frameworks de Apple, sin dispositivo y sin red.

El contexto y la decisión están en [`docs/fase-4-movil-ios.md`](../../docs/fase-4-movil-ios.md).

## Qué hace

1. Recibe los archivos que la persona eligió en la hoja de compartir (texto, Markdown, HTML o un
   enlace) y convierte el contenido en texto limpio: fuera `script`, `style`, etiquetas y ruido.
2. Si el archivo contiene algo que parece una sesión o una credencial (`MoodleSession=`,
   `PHPSESSID=`, `SimpleSAMLSessionID=`, `SESSID=`, `Authorization:`, `Bearer`, JWT o una
   contraseña en claro), **rechaza la carga entera** y lo explica sin repetir el valor.
3. Devuelve una carga JSON pequeña con la huella SHA-256 de cada archivo, sus límites y
   `procedencia: {red: false, sesion: false, credenciales: false}`.
4. Frente a un enlace, solo acepta `https` sin credenciales incrustadas y **no lo abre**: lo
   guarda como referencia.

## Qué no hace, a propósito

- No hay red: el módulo no importa `socket`, `ssl`, `http.client` ni `urllib.request`, y hay una
  prueba que lo comprueba en un proceso nuevo.
- No hay sesión ni cookies, no se pide contraseña y no se escribe nada en disco.
- No es una app, no se instala en el teléfono y no habla con el Campus.
- No lee PDF todavía: devuelve un error claro en lugar de adivinar. Un PDF necesitaría `pypdf`,
  que ya es dependencia del motor.

## Cómo se ejecuta

```sh
cd prototipos/movil
PYTHONPATH=. python3 -m campus_export --archivo ~/Descargas/tema-3.md --tipo markdown \
    --asignatura "Bioloxía Celular"
PYTHONPATH=. python3 -m campus_export --archivo https://campus.usc.gal/mod/resource/view.php?id=9 \
    --tipo url --json
```

Imprime primero el resumen que se le enseñaría a la persona (qué se comparte y qué no) y después
la carga en JSON, que es lo que iría al asistente.

## Pruebas

```sh
python -m pytest prototipos/movil/pruebas
```

Dieciséis pruebas: texto limpio, determinismo, límites (número de archivos, tamaño, nombres con
rutas), guardas de secretos, enlaces, el flujo completo por línea de órdenes y la comprobación de
que no se carga ningún módulo de red. Solo necesitan `pytest`; el prototipo en sí usa la
biblioteca estándar.

## Cómo se convertiría en algo instalable

| Pieza de iOS | Qué haría con este código |
| --- | --- |
| Share Extension (`com.apple.share-services`) | Recibir el PDF, la página o el enlace que el alumno comparte y llamar a `construir_carga` |
| App Intents | Exponer "Preparar para el asistente" a Atajos, Siri y el botón de Acción |
| Atajos, sin app | Compartir → extraer texto → *Use Model* en el dispositivo → copiar al chat |

Ninguna de las tres necesita leer la sesión del Campus, y por eso el prototipo no la lee.
