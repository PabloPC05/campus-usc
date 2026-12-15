# Prototipo: la pantalla de acceso de la fase 2

Traduce el contrato de login de la fase 2 (`campus_usc_core.auth_flow`) a lo que una interfaz
gráfica enseña. La fase 2 decide el orden de los intentos; esto decide **qué botón se puede
ofrecer, qué se dice mientras se espera y qué queda si falla**.

El contrato está en el docstring de `core/src/campus_usc_core/auth_flow.py` (PR #20) y en la
sección «Una sola forma de entrar» del README.

## Qué resuelve

- **Antes**: `pantalla(capabilities())` devuelve estado, explicación, botón principal, botones
  secundarios y avisos, sin abrir nada. Si no hay navegador, el botón es descargar el de acceso;
  si no hay pantalla, no se ofrece descargar nada; Safari aparece solo si está permitido.
- **Durante**: `texto_de_evento(...)` para los cuatro momentos del contrato (`renewing`,
  `safari`, `safari_failed`, `window`). Un evento nuevo se dice tal cual, no se traga.
- **Después**: `resumen(LoginResult.as_dict())` dice quién entró y cómo; sin identidad, solo
  «sesión iniciada» y la sugerencia de consultar el estado.
- **Si falla**: `fallo(codigo)` da título, explicación y qué hacer. **Solo `no_browser` propone
  descargar algo**; `safari_*` y el resto se arreglan de otra forma.

## Dos decisiones que no son técnicas

- **Nunca se ofrece «pegar una sesión».** El contrato de la fase 2 tiene ese método
  (`moodle_http_session`) y el CLI lo usa, pero una cookie en la configuración de texto de una
  extensión es justo lo que la fase 4 prohíbe. `pantalla()` lo deja fuera salvo que se pida
  explícitamente con `permitir_pegar_sesion=True`.
- **Ninguna pantalla pide correo ni contraseña.** La explicación lo dice: se escriben en la web
  oficial de la USC, y la sesión acaba en el llavero del sistema, no en un archivo de ajustes.

## Uso

```python
from campus_sesion import pantalla, opciones, texto_de_evento, resumen, fallo

vista = pantalla(capabilities())  # pinta botones y avisos
vista["boton_principal"]["accion"]  # "entrar" | "descargar_navegador" | None

resultado = await log_in(
    LoginOptions(
        on_event=lambda evento, detalle: pintar(texto_de_evento(evento, detalle)),
        cancel=evento_cancelar.is_set,
        **opciones(minutos=15, safari=vista_safari_marcado),
    )
)
pintar(resumen(resultado.as_dict()))
```

## Pruebas

```sh
python -m pytest prototipos/sesion/pruebas
```

Veintisiete pruebas con diccionarios que imitan `capabilities()`, `LoginResult.as_dict()` y los
códigos de error: no hacen falta ni navegador, ni llavero, ni Campus, ni la rama de la fase 2
mergeada. Entre ellas: que sin pantalla no se ofrezca descargar nada, que el resumen no copie
campos de más (aunque el resultado traiga una cookie), y que solo `no_browser` proponga descargar.

## Qué falta para usarlo de verdad

- Cambiar los diccionarios de las pruebas por llamadas reales cuando #20 esté mergeado; el
  contrato no debería cambiar de forma.
- La ventana en sí (Tk, WinUI, SwiftUI) no está aquí: esto es la lógica que cualquiera de ellas
  comparte, y por eso se puede probar sin pantalla.
