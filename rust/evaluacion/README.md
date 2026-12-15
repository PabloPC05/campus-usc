# Sondas de evaluación de la interfaz

Cuatro ventanas mínimas con el mismo contenido, para medir lo que cuesta cada toolkit **antes** de
escribir la ventana del producto. No son la interfaz: la interfaz está en
`crates/campus-ui-desktop` y su decisión, en [`../docs/UI-NATIVA.md`](../docs/UI-NATIVA.md).
Las sondas viven en la rama `rust/native-ui`, con sus revisiones y sus `Cargo.lock`: en esta rama
queda solo este registro y el producto.

```sh
python3 evaluacion/medir.py --compilar   # borra target/, compila cada sonda y mide
python3 evaluacion/medir.py              # mide lo ya compilado
python3 evaluacion/medir.py --producto   # mide además el binario campus-usc-ui
```

Cada sonda imprime `listo <ms>` al primer fotograma y, si se la llama sin argumentos, se queda en
reposo para muestrear la memoria. `medir.py` lee esa línea, muestrea `ps -o rss=` treinta veces,
cuenta los procesos hijos y pide el cierre con `SIGTERM` para comprobar que el proceso muere.

Qué se mide y qué no:

- **sí**: compilación en frío con `target/` borrado, tamaño del binario `--release`, RSS en reposo y
  pico, tiempo hasta el primer fotograma, hijos en reposo y cierre;
- **no**: firma, notarización, instalador, GPU en Windows/Linux, ni el aspecto en cada escritorio.

Lo medido en macOS 26.7 (Apple Silicon, Rust 1.100, `--release`) está en la tabla de
`docs/UI-NATIVA.md` §2. El JSON crudo de la última ejecución queda en `mediciones.json`.

Cada sonda usa la variante más ligera de su toolkit, que no es la misma en todas:

| Sonda | Renderizador | Accesibilidad |
| --- | --- | --- |
| `egui/` | `glow` (OpenGL) | AccessKit integrado |
| `iced/` | `tiny-skia` (software) | **no hay** en 0.14 |
| `slint/` | femtovg (por defecto) | función `accessibility` (AccessKit) |
| `tauri/` | WebView del sistema | la del WebView, no legible desde Rust |

Comparar memorias entre sondas con renderizadores distintos tiene el sesgo que se ve en la tabla:
la que pinta con GPU paga el driver gráfico del sistema. Por eso el producto se mide también sin
ventana (`--resumen`), donde no hay driver de por medio.

Slint se licencia como GPL-3.0-only, royalty-free con atribución o comercial: su sonda está aquí
solo para medir y **no se enlaza en el producto**.
