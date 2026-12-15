# syntax=docker/dockerfile:1
#
# Imagen del gateway remoto único: `campus_usc_remote.app:create_app`, el mismo app ASGI que
# sirve /mcp, /humano/*, los endpoints OAuth y /healthz. Nada de navegador, nada de Playwright
# y nada de Xvfb: este despliegue no hace login, no guarda sesiones y no escribe en el Campus.
# Tampoco entra aquí `mcp_usc`: el servidor con motor local del PR #27 no es este diseño, y el
# proveedor de datos del gateway es en proceso y sintético (`campus_usc_remote.simulated`).
#
# ESTADO: configuración local reproducible, **no validada como imagen**. En este equipo no hay
# Docker (`docker` no existe), así que no se ha construido ni arrancado. Ver INFRA_REMOTO.md
# §10: lo que se ha comprobado es el contenido del archivo y las piezas que sí corren sin
# Docker (el app por socket/ASGI en proceso y el comando de arranque).
#
# Construir desde la raíz del repositorio:  docker build -f infra/Dockerfile .
# Ejecutar (solo loopback en el host, sin secretos y con identidades ficticias):
#   docker run --rm -p 127.0.0.1:8000:8000 \
#     -e REMOTE_ISSUER_URL=http://127.0.0.1:8000 \
#     -e REMOTE_RESOURCE_URL=http://127.0.0.1:8000/mcp \
#     -e REMOTE_ALLOW_SIMULATED_IDENTITIES=true \
#     -e REMOTE_WRITES_ENABLED=false \
#     campus-usc-remoto-local

FROM python:3.13-slim AS ruedas

ENV PIP_DISABLE_PIP_VERSION_CHECK=1 \
    PIP_NO_CACHE_DIR=1

WORKDIR /src
# Las dos piezas que necesita el gateway comparten versión y se publican juntas; aquí se
# construyen desde el árbol para no depender de PyPI (donde no existen) ni de un zip de rama.
COPY constraints.txt ./
COPY core ./core
COPY remote ./remote
RUN pip install --no-cache-dir build \
 && python -m build --wheel --outdir /ruedas ./core \
 && python -m build --wheel --outdir /ruedas ./remote


FROM python:3.13-slim AS runtime

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    PORT=8000 \
    # 127.0.0.1 por defecto: sin un HOST explícito, el proceso no escucha en una interfaz de
    # red. El compose lo cambia a la interfaz privada del contenedor porque Docker no puede
    # publicar un puerto al loopback de dentro; el puerto publicado sigue siendo 127.0.0.1.
    HOST=127.0.0.1

# Un usuario sin privilegios y sin shell: el proceso solo necesita escuchar y leer su código.
RUN groupadd --gid 10001 mcp \
 && useradd --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin mcp

WORKDIR /app
COPY constraints.txt ./
COPY --from=ruedas /ruedas /ruedas
# `[serve]` trae uvicorn, que es lo único que el gateway necesita de más. `-c constraints.txt`
# fija la combinación que prueba CI.
RUN pip install --no-cache-dir -c constraints.txt --find-links /ruedas \
      "campus-usc-remote[serve]" campus-usc-core \
 && rm -rf /ruedas

USER 10001:10001
EXPOSE 8000

# El estado por defecto es un nodo en memoria; con `REMOTE_STATE_URL=sqlite:////tmp/...` hay un
# fichero, y con `read_only: true` (compose) hace falta el tmpfs de /tmp. Una sola instancia:
# ver INFRA_REMOTO.md §8 sobre lo que implica el estado de un nodo.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["python", "-c", "import os,urllib.request;urllib.request.urlopen('http://127.0.0.1:'+os.getenv('PORT','8000')+'/healthz',timeout=4).read()"]

# `python -m campus_usc_remote` **no** sirve: es una autocomprobación que valida la configuración
# y sale (no hay `--serve` a propósito). Por eso el comando es el app ASGI por uvicorn. Una sola
# instancia de uvicorn: las confirmaciones y los grants viven en un nodo, no en una red.
CMD ["sh", "-c", "exec uvicorn --factory campus_usc_remote.app:create_app --host \"${HOST}\" --port \"${PORT}\" --no-server-header --log-level info"]
