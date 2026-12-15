# Experimento: ventana AppKit nativa para macOS

**No se empaqueta. No es la interfaz del producto.** La interfaz es `desktop/qt`, una sola
implementación para macOS, Windows y Linux. Este directorio se conserva porque es la prueba de
lo que se midió antes de decidirlo, y porque sirve para reproducir los números:

| Medida (macOS, Apple Silicon, ventana con datos ficticios) | AppKit | Qt |
|---|---|---|
| Arranque hasta ventana pintada | 75 ms | 123 ms |
| RSS en reposo | 48–52 MB | 96 MB |
| Procesos hijos en reposo | 0 | 0 |
| Implementaciones a mantener | 3 (una por sistema) | 1 |

El AppKit gana en memoria y en arranque, y pierde en lo único que no se puede compensar:
tendría que existir una ventana WinUI para Windows y una GTK para Linux, cada una con su
accesibilidad, sus atajos y su copia de los textos. Eso es lo que se descartó.

```sh
./build.sh                      # swiftc, sin proyecto de Xcode ni dependencias
./build/CampusUSCAcceso --demo connected
./build/CampusUSCAcceso --self-test   # contrato de accesibilidad, JSON
./build/CampusUSCAcceso --measure     # arranque, RSS, hijos
```

El código sigue el mismo contrato que la ventana Qt: estados, textos y acciones salen de
`campus_usc_core.onboarding`, y la cáscara solo pinta. La diferencia es que la cáscara está
escrita dos veces (Swift aquí, Qt allí); por eso esta se queda como experimento.
