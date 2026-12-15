# Campus Demo (ficticio)

Paquete de ejemplo para probar el alta de un MCP remoto **sin conectar nada real**.

- No es la USC ni ningún campus. Los datos de `datos/` están inventados.
- No pide credenciales, no acepta cookies ni sesiones y no escribe nada.
- La URL `https://mcp.example.com/campus-demo` no existe: no hay servidor desplegado.
- Las tres herramientas son de solo lectura y están anotadas como tales.

Sirve para dos cosas: entender qué lleva un paquete (manifiesto, configuración MCP y
material de revisión) y comprobar en local que un paquete no se lleva secretos, dominios
reales ni herramientas de escritura. La validación vive en `../validar_paquete.py` y la
explicación completa, en `../LEEME.md` y `../GUIA-MOVIL.md`.

No se ha enviado a ningún directorio ni se ha probado con una cuenta real.
