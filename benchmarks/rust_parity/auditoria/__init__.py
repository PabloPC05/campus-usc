"""Auditoría independiente del piloto Rust: el arnés de #44 contra el binario de #43.

Este paquete existe porque los dos PR no se habían hablado nunca. El arnés documenta una
interfaz (`pilot-core --transport stdio --parity-mock --parity-upstream …`) que el piloto no
implementa: el binario de #43 se llama `campus-mcp-rs`, no acepta argumentos y sirve sus
fixtures compilados dentro del ejecutable, sin abrir un socket.

Aquí no se reescribe ni el arnés ni el piloto. Se añade la pieza que faltaba —un adaptador
que arranca el binario como lo que es— y se corrigen las tres diferencias de método que
hacían imposible leer un resultado:

1. **Superficie contra alcance.** Que el piloto publique 4 herramientas de las 100 no es una
   diferencia de paridad: es el alcance declarado. Se mide aparte y se cuenta como cobertura.
2. **Efectos no observables.** El piloto no habla con el Campus sintético, así que su
   secuencia de peticiones al webservice no se puede ver desde fuera. Se informa como «no
   observable», no como «cero peticiones» (que sería una diferencia falsa), y se apunta como
   hueco de la fase 2.
3. **Perfiles iguales.** Las mediciones comparan lo mismo en los dos lados: mismo arranque,
   mismas herramientas, mismos argumentos. La carga del proceso completo se mide aparte y no
   se mezcla con la del camino caliente.
"""

from __future__ import annotations

__all__ = ["adaptador", "campus", "diferencial", "medir", "superficie"]
