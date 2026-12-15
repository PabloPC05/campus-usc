# Sondas de evaluación: Slint e Iced

Dos ventanas mínimas, con los mismos textos y los mismos controles, para medir lo que cuesta
cada toolkit antes de decidir. **No son la interfaz del producto** y no se compilan en CI.

```sh
cd rust/evaluacion/slint && /usr/bin/time -p cargo build --release
cd ../iced && /usr/bin/time -p cargo build --release
python3 ../../../rust/evaluacion/medir.py
```

Lo medido en macOS (Apple Silicon, Rust 1.100, `--release`), con la ventana abierta y en reposo:

| | Slint 1.8 | Iced 0.13 |
|---|---|---|
| Compilación en frío | 116 s | 107 s |
| Binario | 13,4 MB | 8,5 MB |
| RSS en reposo | 95 MB | 77 MB |
| RSS pico | 98 MB | 94 MB |
| Árbol accesible | no verificado / en desarrollo | no verificado / en desarrollo |

La conclusión está en `docs/RUST-GUI.md`; el cliente del contrato, que sí se prueba en CI, en
`rust/gui-contract/`.
