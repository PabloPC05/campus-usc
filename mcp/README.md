# mcp-usc

El **servidor MCP** del Campus Virtual de la USC: expone el motor
[`campus-usc-core`](https://github.com/PabloPC05/campus-usc/tree/main/core) como herramientas
para agentes de IA. Es una capa fina; toda la lógica vive en el motor.

También se puede servir por HTTP (`mcp-usc serve --transport http` o
`uvicorn --factory mcp_usc.http_app:create_app`): es de solo lectura, exige
`Authorization: Bearer` y no custodia sesiones. La validación de runtimes, los ejemplos de
despliegue y el modelo de coste están en `INFRA_REMOTO.md`.
