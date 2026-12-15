# syntax=docker/dockerfile:1
#
# Imagen del MCP remoto de solo lectura: el mismo `mcp_usc.http_app:create_app` que corre en
# un portátil, en un contenedor. Nada de navegador, nada de Playwright y nada de Xvfb: este
# despliegue no hace login, no guarda sesiones y no escribe en el Campus. Si alguien añade
# aquí un Chromium para «autenticar una vez», ya no es este diseño (ver INFRA_REMOTO.md).
#
# Construir desde la raíz del repositorio:  docker build -f infra/Dockerfile .
# Ejecutar:  docker run --rm -p 127.0.0.1:8000:8000 -e MCP_AUTH_TOKEN=... mcp-usc-remoto

FROM python:3.13-slim AS ruedas

ENV PIP_DISABLE_PIP_VERSION_CHECK=1 \
    PIP_NO_CACHE_DIR=1

WORKDIR /src
# Las dos piezas internas comparten versión y se publican juntas; aquí se construyen desde el
# árbol para no depender de PyPI (donde no existen) ni de un zip de rama.
COPY constraints.txt ./
COPY core ./core
COPY mcp ./mcp
RUN pip install --no-cache-dir build \
 && python -m build --wheel --outdir /ruedas ./core \
 && python -m build --wheel --outdir /ruedas ./mcp


FROM python:3.13-slim AS runtime

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    PORT=8000

# Un usuario sin privilegios y sin shell: el proceso solo necesita escuchar y leer su código.
RUN groupadd --gid 10001 mcp \
 && useradd --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin mcp

WORKDIR /app
COPY constraints.txt ./
COPY --from=ruedas /ruedas /ruedas
# Las dos ruedas internas se resuelven desde `/ruedas` (no existen en PyPI) y el resto desde
# el índice; `-c constraints.txt` fija la combinación que prueba CI.
RUN pip install --no-cache-dir -c constraints.txt --find-links /ruedas mcp-usc campus-usc-core \
 && rm -rf /ruedas

USER 10001:10001
EXPOSE 8000

# Cloud Run y otros hosts inyectan PORT; en local es 8000. Una sola instancia de uvicorn:
# las confirmaciones de escritura viven en memoria y este despliegue es de solo lectura.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["python", "-c", "import os,urllib.request;urllib.request.urlopen('http://127.0.0.1:'+os.getenv('PORT','8000')+'/healthz',timeout=4).read()"]

CMD ["sh", "-c", "exec uvicorn --factory mcp_usc.http_app:create_app --host 0.0.0.0 --port \"${PORT:-8000}\" --no-server-header --log-level info"]
