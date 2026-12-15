# Auditoría de ejecución y seguridad: `campus-auth`

Segunda pasada. Informe del agente de validación: es el único documento de esta fase que recoge
**salida real de comandos**. Todo lo que aquí se afirma se ejecutó en este equipo. Lo que no se pudo
ejecutar se dice en la sección 7 y no se presenta como probado.

## 0. Objeto, commit y entorno

| Dato | Valor |
| --- | --- |
| Rama | `rust/auth-completion` |
| `git rev-parse HEAD` | `174789b06ae8953196357a023aee36530abd850a` |
| Árbol de trabajo | **cambios sin commitear**: 18 modificados, 15 sin seguimiento |
| Sistema | macOS, `aarch64-apple-darwin` |
| `cargo` / `rustc` | 1.100.1 / 1.100.1 |
| `python3` | 3.15.2 |

Aviso para el integrador: **el SHA no ha cambiado respecto de la auditoría anterior**. Los arreglos
de H-1 a H-5 están en el árbol de trabajo, no en un commit. Lo auditado son esos cambios sin
commitear: `crates/campus-auth/src/{cerrojo.rs,sesion.rs,almacen.rs,fuente.rs}`,
`tests/{almacen.rs,flujo.rs}`, `crates/campus-cli/src/bin/campus-motor.rs`.

---

## 1. Comandos ejecutados en esta pasada

Todos desde `rust/`. La columna «salida» es el código de salida del proceso.

| # | Comando | Salida | Tiempo | Resultado |
| --- | --- | --- | --- | --- |
| 1 | `cargo fmt --all --check` | 0 | 0 s | sin diferencias |
| 2 | `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 | 1 s | 0 avisos |
| 3 | `cargo test --workspace --locked --no-fail-fast` | **0** | 21 s | **144 ejecutadas, 144 en verde, 0 en rojo** |
| 4 | `cargo build --release --locked` | 0 | 22 s | los dos binarios construidos |
| 5 | `cargo doc --workspace --no-deps` | 0 | 1 s | **1 aviso** de `campus-core` (H-6) |
| 6 | `cargo tree --workspace -e normal --locked --prefix none \| sort -u` | 0 | 0 s | 97 líneas, política de CI cumplida |
| 7 | `python3 tools/licencias.py` | 0 | 0 s | 212 externas, todas en la lista blanca |
| 8 | `cargo check --target x86_64-pc-windows-msvc -p campus-auth --all-targets` | 0 | 1 s | tipa para Windows |
| 9 | `campus-motor --pruebas` (4 órdenes) | 0 | — | 4 órdenes, 4 respuestas |
| 10 | `campus-motor --doctor` | 0 | — | `keychain` / `keyring_only` |
| 11 | `campus-mcp-rs` por stdio | 0 | — | 1 línea, `stderr` vacío |

### Repeticiones (estabilidad)

| Ejecución | Resultado |
| --- | --- |
| suite completa, pasada 1 (comando 3) | 144/144 verde, 21 s |
| suite completa, pasada 2 | 144/144 verde, `real 19,82 s` |
| suite completa, pasada 3 | 144/144 verde, `real 11,67 s` |
| `tests/flujo.rs` × 5 | 27/27 verde en las cinco; **10,04–10,06 s** siempre |
| `tests/almacen.rs` × 5 | 25/25 verde en las cinco; **0,23–0,24 s** siempre |

Trece ejecuciones, cero rojos, cero intermitencias. La prueba sensible al tiempo
(`con_el_estado_reservado_no_se_entra_ni_se_cierra`) tarda lo mismo siempre porque espera dos veces
`ESPERA` de verdad; no depende de una carrera.

### Recuento de pruebas por binario

| Crate | Binario | Ejecutadas | Verdes |
| --- | --- | --- | --- |
| `campus-auth` | `tests/almacen.rs` | 25 | 25 |
| `campus-auth` | `tests/flujo.rs` | 27 | 27 |
| `campus-auth` | `tests/fuente.rs` | 10 | 10 |
| `campus-auth` | `tests/idp_sintetico.rs` | 10 | 10 |
| `campus-auth` | `tests/llavero.rs` | 16 | 16 |
| `campus-auth` | `tests/motor.rs` | 18 | 18 |
| `campus-auth` | `tests/sesion.rs` | 18 | 18 |
| `campus-cli` | `tests/stdio.rs` | 7 | 7 |
| `campus-cli` | unittests `src/bin/campus-motor.rs` | 2 | 2 |
| `campus-core` | `tests/micro_paridad.rs` | 6 | 6 |
| `campus-protocol` | `tests/paridad_piloto.rs` | 5 | 5 |
| **Total** | | **144** | **144** |

Por crate: `campus-auth` 124, `campus-cli` 9, `campus-core` 6, `campus-protocol` 5, `campus-ui` 0.
Cuentas estáticas (`#[test]`): 127 en `campus-auth` y 147 en el workspace; la diferencia son las 3
pruebas de `tests/llavero.rs` detrás de `#[cfg(windows)]` (`:477`, `:511`, `:537`), que aquí no se
compilan.

---

## 2. Estado de los hallazgos

| Id | Severidad | Estado | Evidencia |
| --- | --- | --- | --- |
| H-1 | bloqueante | **cerrado** | `tests/flujo.rs:934` monta dos pasos; verde en 13 ejecuciones |
| H-2 | alto | **cerrado** | cerrojo compartido y comprobación dentro; ver §3 |
| H-3 | medio | **cerrado** | `cerrojo.rs:192-206`; 6 pruebas nuevas, ver §4 |
| H-4 | bajo | **cerrado** | `fuente.rs:291` antes de `:297` |
| H-5 | bajo | **cerrado** | `campus-motor.rs:190-209` y `:182-187`; 5/5 sin restos |
| H-6 | bajo | **abierto** | el aviso de rustdoc sigue (`campus-core/src/html.rs:9`) |
| H-7 | bajo | **cerrado** | recuentos y atribución de tiempo cuadran (`AUTH-SESION.md:670-672`), ver §6 |
| R-1 | bajo | **abierto** | `adoptar` escribe la cookie fuera del cerrojo, ver §5 |
| A-1 | — | aceptado | residuo `.stale-` que el propio arreglo documenta |
| A-2 | — | aceptado | las lecturas no reservan el cerrojo (por diseño) |
| A-3 | — | aceptado | cerrar puede fallar con «estado ocupado» |
| A-4 | — | aceptado | la suite pasa de ~2 s a ~12–20 s |

---

## 3. H-2 verificado en el código

Los cinco puntos pedidos, uno a uno.

**(a) El cerrojo es el mismo archivo en `abrir` y en `cerrar`.** Las dos llaman a la misma función,
`reservar_estado` (`src/sesion.rs:1077`), que envuelve a `cerrojo_de_estado` (`:1065-1069`) y toma
`ruta_cerrojo(self.metadatos)` → `<config>/sesion.json.lock`. Puntos de llamada:

- `src/sesion.rs:945` — `cerrar`
- `src/sesion.rs:1005` — `abrir`

El camino de `metadatos` se deriva de una sola forma (`Gestor::nuevo`, `:762-764`:
`almacen.ruta_archivo().with_file_name(NOMBRE_METADATOS)`), así que dos `Gestor` sobre la misma
carpeta apuntan al mismo fichero de cerrojo. No es una deducción: la prueba
`con_el_estado_reservado_no_se_entra_ni_se_cierra` (`tests/flujo.rs:1027`) toma **ese** cerrojo a
mano (`ruta_cerrojo(&escenario.metadatos())`, `:1029`) y consigue bloquear las dos operaciones.

**(b) La comprobación de generación está dentro del cerrojo.** `let _estado` se toma en
`src/sesion.rs:1005` y `cambio_desde` se consulta en `:1006`. El diff de esta pasada lo deja claro:
el bloque del chequeo se movió de antes a después de tomar el cerrojo. En `cerrar`, el cerrojo se
toma en `:945` y la generación sube en `:947`.

**(c) Ninguna escritura se escapa.** Todas las escrituras del estado están entre la toma y el final
del ámbito:

| Qué | `abrir` | `cerrar` |
| --- | --- | --- |
| metadatos | `:1011`, `:1016`, `:1023` | `:952` |
| cookie | `:1012` (`guardar(CLAVE_SESION)`), `:1022` | `:948` |
| `sesskey` | `:1021` → `guardar_contexto` (`:1043`/`:1046`) | `:950` |
| generación | `:1026` | `:947` |

La única excepción es R-1 (§5), que no es una escritura de `abrir`/`cerrar` sino de una lectura.

**(d) El guardia vive hasta el final del ámbito.** Está ligado a `_estado`, no a `_`. En Rust un
enlace con nombre se libera al salir del bloque, así que el cerrojo se suelta **después** de
construirse el `Ok(SesionAutorizada { .. })` de `:1027-1035` (se libera en `:1036`) y después del
`contexto.map_err(...)` de `:954` (se libera en `:955`). Si fuera `let _ = ...` se soltaría en la
misma línea y el arreglo no serviría; no es el caso.

**(e) No hay auto-bloqueo.** `escribir_metadatos` (`:1094-1100`) y `borrar_metadatos` (`:1103-1108`)
ya **no** construyen ningún `Cerrojo`: escriben y borran directamente, con el comentario que lo
justifica en `:1090-1093`. En el crate solo quedan tres construcciones de `Cerrojo::nueva`
(`almacen.rs:792`, `sesion.rs:1068`, `generacion.rs:166`), y ninguna de las dos funciones de estado
es una de ellas.

**¿Queda alguna ventana?** No entre la comprobación y la escritura, y la razón es estructural: para
cerrar hay que tomar el mismo fichero, y si se toma antes que la comprobación, la comprobación lo
detecta; si se toma después, espera a que el inicio de sesión suelte. Los dos órdenes posibles
terminan bien. La prueba de la ventana concreta (un cierre que caiga entre `:1006` y `:1011`) no
existe y no puede existir sin un gancho dentro de la sección crítica: lo que la cierra es la
exclusión mutua, y lo que la prueba demuestra es que la exclusión existe y que falla cerrado
(`tests/flujo.rs:1027-1079`).

**Lo que las pruebas de resurrección demuestran y lo que no.** Las dos nuevas
(`tests/flujo.rs:961` y `:999`) usan `FlujoQueCierraDesdeFuera`, que cierra desde una **segunda
instancia real de `Gestor`** sobre los mismos ficheros y el mismo `LlaveroMemoria`
(`otro_gestor`, `:714-725`). Pero lo hacen **dentro** de `obtener` (`:744-749`), es decir, antes de
la comprobación. Ese caso ya lo cubría la prueba anterior y lo resolvía el chequeo de generación,
no el cerrojo. Son buenas pruebas de regresión de la invariante, y no son la prueba del cerrojo: la
prueba del cerrojo es la de `:1027`.

**Análisis de los tres cerrojos (pregunta 4).** Hay tres ficheros de cerrojo en juego:

| Cerrojo | Fichero | Dónde se toma |
| --- | --- | --- |
| A | `sesion.json.lock` | `sesion.rs:1068` |
| B | `credenciales.json.lock` | `almacen.rs:792` |
| C | `session-state.lock` | `generacion.rs:166` (`NOMBRE_CERROJO`, `:54`) |

`abrir` y `cerrar` toman A primero y, ya dentro, B (`almacen.guardar`/`borrar`) y C
(`nueva_generacion`, cuyos únicos dos llamantes son `sesion.rs:947` y `:1026`, ambos con A tomado).
**No hay ningún camino que tome B o C antes que A** —`Almacen` no conoce el cerrojo de estado, y
`nueva_generacion` solo se llama desde dentro de A— así que el orden es siempre A→B y A→C, sin ciclo.
**No hay abrazo mortal posible.** Lo que sí hay es una espera acotada: A se retiene mientras se
toman B (hasta `ESPERA` = 5 s) y C (hasta 1 s), de modo que un `cerrar` concurrente puede esperar y
rendirse (A-3).

---

## 4. H-3 verificado en el código

`confirmar_apartado` (`src/cerrojo.rs:192-206`) recibe el registro juzgado (`esperado`), el fichero
al que fue a parar el `rename` (`apartado`) y el sitio de origen (`sitio`), y hace esto:

1. lee el dueño del apartado (`:197`) y compara **el token** con el esperado (`:198`);
2. si no coincide, el `rename` se llevó un cerrojo ajeno y vivo: intenta devolverlo con
   `fs::hard_link(apartado, sitio)` (`:199`) y solo si eso funciona borra la entrada sobrante
   (`:200`), devolviendo `false` (`:202`);
3. si coincide, lo borra (`:204`) y devuelve `true`.

Las dos propiedades pedidas:

- **No puede borrar el cerrojo de un tercero.** Cuando el token no coincide, el único borrado está
  dentro del `if fs::hard_link(...).is_ok()`, y en ese caso el inodo sigue vivo a través de `sitio`:
  se borra una entrada de directorio de más, no el cerrojo. Si el enlace falla, **no se borra nada**.
- **La devolución no pisa un hueco ocupado.** `fs::hard_link` falla con `EEXIST` si `sitio` ya
  existe, al contrario que `rename`, que lo sobrescribiría. Elegir el enlace duro es justo lo que
  evita pisar.

Seis pruebas nuevas lo ejercen, todas en verde: `tests/almacen.rs:341` (coincide → se borra),
`:364` (**ajeno con el hueco ocupado**: no se borra el apartado y el token del tercero sigue en su
sitio, comprobado en `:400-404`), `:409` (ajeno con el hueco libre → vuelve), `:439` (un cerrojo
joven no se aparta), `:461` (apartar uno abandonado no deja basura) y `:494` (el camino normal no
deja apartados). La prueba de `:364` es la que demuestra las dos propiedades a la vez.

---

## 5. Hallazgo residual abierto: R-1

**`bajo`** — Con la política `optional`, una **lectura** puede volver a escribir la cookie en el
llavero, y esa escritura no está bajo el cerrojo A.

`Almacen::leer_con_peticion` llama a `self.adoptar(...)` desde el camino de lectura cuando hay una
copia en claro más nueva que la marca del llavero:

- `src/almacen.rs:522` — `Ok(None) => ... self.adoptar(nombre, &valor)`
- `src/almacen.rs:537` — `if self.archivo_es_mas_nuevo(...) { self.adoptar(nombre, &del_fichero) }`
- `src/almacen.rs:772` — `fn adoptar` → `self.llavero.escribir(&self.servicio, nombre, valor)`

Intercalado con un cierre: un lector lee el fichero en claro en `:514`, un `cerrar` en otra
instancia borra cookie, `sesskey`, metadatos y fichero con A tomado, y el lector, que ya tenía el
valor en memoria, lo adopta en `:522`/`:537` **después**. La cookie vuelve al llavero, con la
generación ya subida, y `estado()` la vuelve a ver como sesión.

**Alcance real, para no exagerarlo:** con la política de serie (`SoloLlavero`) es inalcanzable,
porque `leer_con_peticion` corta en `src/almacen.rs:511` y nunca llama a `adoptar`. Hace falta
`USC_CREDENTIALS_KEYRING=optional`, una copia en claro con marca más nueva que el llavero, y una
lectura que se solape con el cierre. Ninguna prueba lo ejercita.

Arreglo sugerido (no aplicado): que `adoptar` y `quitar_del_archivo` tomen A, o que la migración se
haga solo desde `guardar`, nunca desde `leer`.

---

## 6. H-7: las cifras de los documentos cuadran

`docs/AUTH-SESION.md` se corrigió y **todo cuadra** con el árbol, recuentos y atribución de tiempo.
Comprobado cifra a cifra con los mismos comandos que cita el documento:

| Afirmación del documento | Comando | Sale |
| --- | --- | --- |
| 127 estáticas en `campus-auth` (`:644`) | `grep -c '#\[test\]' crates/campus-auth/tests/*.rs` | 25+27+10+10+19+18+18 = **127** |
| 147 estáticas en el workspace (`:645`) | `grep -rho '#\[test\]\|#\[tokio::test\]' crates/ \| wc -l` | **147** |
| 124 ejecutadas en `campus-auth`, 144 en total (`:663`) | `cargo test --workspace --locked` | **124** y **144**, 0 rojos |
| reparto por crate: 124 + 9 + 6 + 5 + 0 (`:664`) | — | suma **144** |
| `tests/llavero.rs` 19 estáticas, 16 ejecutadas (`:657`) | `grep -c` + ejecución | **19** y **16** |
| las 3 de Windows en `llavero.rs:477, 511, 537` (`:666`) | `grep -n 'cfg(windows)'` | **477, 511, 537** |
| tabla por fichero (`:653-661`) | `grep -c '#\[test\]'` | 25, 18, 19, 27, 10, 18, 10 |
| trece ejecuciones (`:668`) | — | 3 pasadas + 5 + 5 = **13** |

La atribución de tiempo, que era lo último que fallaba, ya está bien en `:670-672`: «una sola prueba
espera de verdad los dos `ESPERA` de 5 s del cerrojo —5 al entrar y 5 al cerrar—, y las otras 26
suman 0,25 s». Medido:

```
cargo test -p campus-auth --test flujo con_el_estado_reservado_no_se_entra_ni_se_cierra
  -> 1 passed; finished in 10.05s          (26 filtered out)
cargo test -p campus-auth --test flujo -- --skip con_el_estado_reservado_no_se_entra_ni_se_cierra
  -> 26 passed; finished in 0.27s          (1 filtered out)
```

Los dos `ESPERA` son de 5,0 s (`cerrojo.rs:47`) y los paga una sola prueba,
`con_el_estado_reservado_no_se_entra_ni_se_cierra` (`tests/flujo.rs:1027`), que llama a `autorizar`
(entrar) y a `olvidar` (cerrar), cada una con un `reservar_estado` que espera su plazo. Las otras 26
no esperan. La cifra «0,25 s» es una magnitud, no un cronómetro: en las dos tandas de medida salió
0,25 s y 0,27 s, y lo que la frase afirma —que esas 26 no esperan— se sostiene igual. Con eso, H-7
queda **cerrado**.

---

## 7. Lo que esta auditoría no prueba

1. **El llavero real.** No se ha leído ni escrito ninguna credencial del Keychain de este equipo.
   Que el backend esté compilado se comprueba (`--doctor` dice `keychain`); que guarde y devuelva,
   no. Todo lo del llavero es con `LlaveroMemoria`, `LlaveroBloqueado` o el constructor de mentira
   de `keyring` (`tests/llavero.rs:52`). Se verificó que ninguna prueba toca el almacén del sistema:
   `tests/almacen.rs:586` construye `Almacen::desde_entorno()` pero solo pregunta `politica()`,
   `servicio()` y `plataforma()`, y `:607/:614` usan `backend_compilado()`, que construye la entrada
   de sonda sin leerla.
2. **Windows y Linux no se ejecutan.** Aquí solo hay macOS. Las 3 pruebas de permisos de Windows no
   se compilan; `cargo check --target x86_64-pc-windows-msvc` prueba que **tipa**, no que `icacls`
   haga lo suyo. Linux no se ha compilado.
3. **La exclusión mutua entre procesos no se prueba con dos procesos.** Todo ocurre en un proceso:
   dos instancias de `Gestor` sobre los mismos ficheros, y un `Cerrojo` tomado a mano. Que `O_EXCL`
   separe dos procesos de verdad es una propiedad del sistema de archivos que aquí no se ejerce.
4. **La ventana de H-2 no tiene prueba directa.** Está cerrada por construcción (mismo cerrojo,
   comprobación dentro) y eso se verifica leyendo el código y el diff; no hay una prueba que
   interrumpa entre la comprobación y la escritura, porque no hay punto de inyección.
5. **Ningún proveedor de identidad ni Campus real.** Ni una petición. El sitio de
   `tests/soporte_idp/` es un servidor de juguete en `127.0.0.1`, sin TLS.
6. **Ningún lector de pantalla y ningún navegador.** El documento cumple las claves que lee
   `Documento::desde_json`, pero no se comprobó la lectura con VoiceOver/NVDA ni el orden de foco.
7. **La CI no se ha visto correr.** Se reprodujo localmente, comando a comando, lo que hace
   `.github/workflows/rust.yml`, salvo los pasos de empaquetado y artefactos.
8. **Nada de concurrencia bajo carga.** Las repeticiones buscan intermitencia, no comportamiento
   bajo contención real de disco.

---

## 8. Bloqueos de integración que siguen siendo ciertos

Se verificaron sobre `origin/rust/academic-http` con `git show` y `git ls-tree`, sin *checkout*.
Nada de esto lo arregla esta fase.

1. **Política de dependencias incompatible con la rama del transporte HTTP (#47).**

   | | esta rama | `origin/rust/academic-http` |
   | --- | --- | --- |
   | `rustls` | prohibido | **obligatorio** (`reqwest 0.12.28` con `rustls-tls-webpki-roots`) |
   | `security-framework` | **obligatorio en macOS** | **prohibido en los tres sistemas** |
   | `keyring` | obligatorio | **0 referencias** |
   | `reqwest`/`hyper` | prohibidos | obligatorios |

   El origen es que #47 quita `keyring` de `campus-auth` y por eso puede prohibir
   `security-framework` en macOS. Unidas las dos ramas, el paso «El árbol de dependencias» no puede
   quedar en verde con ninguna de las dos reglas.

2. **Dos `Secreto` distintos para lo mismo. No es una fuga: los dos redactan.** Aquí el `Debug` es
   `Secreto(<redactado>)` (`src/secreto.rs:54-58`) y no hay `Display`. En #47 el `Debug` es
   `Secreto([REDACTED])` (`redaccion.rs:47-51`) y el `Display` escribe `[REDACTED]`
   (`redaccion.rs:53-57`): **un `{}` de más allí tampoco imprime el valor**. El problema es de forma
   y de superficie pública, no de confidencialidad:

   | | aquí (`src/secreto.rs`) | #47 (`src/redaccion.rs`) |
   | --- | --- | --- |
   | `exponer` | `pub` (`:31`) | `pub(crate)` (`:24`) |
   | `huella()` | no | sí, `u64` (`:39`) |
   | `redactar()` | no | sí (`:65`) |
   | `Display` | no | `[REDACTED]` (`:55`) |
   | `Debug` | `Secreto(<redactado>)` | `Secreto([REDACTED])` |

   Al unir hay que quedarse con uno. Si se adopta el de #47, el `Debug` cambia de texto y `exponer`
   pasa a `pub(crate)`: en esta rama `exponer` se llama **19 veces desde las pruebas de
   integración** (`tests/{almacen,flujo,fuente,idp_sintetico,llavero,sesion}.rs`), que son crates
   aparte, así que esas llamadas dejarían de compilar. Y el ejemplo de `AUTH-SESION.md`
   (`sesion.con_secreto(|secreto| pedir_al_campus(secreto.exponer(), cuenta))`) también supone
   `pub`. Fuera de `campus-auth` nadie más lo usa.

3. **La fusión del crate no es mecánica.** Aquí `src/lib.rs` declara **16 módulos**
   (`grep -cE '^(pub )?mod ' crates/campus-auth/src/lib.rs` → 16) sobre 17 ficheros `.rs`; el
   decimoséptimo es `lib.rs`, que no es un módulo. En `origin/rust/academic-http`
   (`312043216f88c080392ced3259dd999e66f884f0`, el commit que se leyó) el mismo comando da **6
   módulos** sobre 10 ficheros `.rs`. Solo coinciden por nombre tres: `lib.rs`, `servicio.rs` y
   `sintetico.rs`. `contrato.rs` (aquí) y `credencial.rs`+`politica.rs` (#47) cubren terreno
   parecido con nombres distintos. Conviene decidir el mapa de módulos antes de tocar el merge.

4. **Documental, resuelto:** los recuentos y la atribución de tiempo de `docs/AUTH-SESION.md`
   cuadran con el árbol (`:644-672`); era el último punto de H-7.

---

## 9. Nota sobre `tests/auditoria.rs`

No se ha creado. No hay ningún caso nuevo que falle: las 144 pruebas están en verde en 13
ejecuciones. R-1 (sección 5) no tiene prueba porque reproducirlo de forma fiable exige una política
no por defecto, una copia en claro y una carrera; queda descrito con `fichero:línea` para que lo
arregle quien sea dueño de `almacen.rs`, junto con la idea de arreglo. Añadir hoy una prueba en rojo
a propósito dejaría la suite peor que como está.

---

## 10. Veredicto final

**La suite está verde y no queda ningún hallazgo bloqueante.**

Estado del árbol en el momento de cerrar este informe:

| Dato | Valor |
| --- | --- |
| `git rev-parse HEAD` | `174789b06ae8953196357a023aee36530abd850a` (sin cambios en toda la auditoría) |
| `git status --porcelain` | 18 ficheros modificados (`M`), 15 sin seguimiento (`??`) |
| Este informe | `?? rust/docs/AUDIT-AUTH.md` — el único fichero que escribió la auditoría |
| Último `.rs` modificado | `crates/campus-cli/src/bin/campus-motor.rs`, 19:20:57 |

Los arreglos de H-1 a H-5 y de H-7 están **sin commitear**: no hay commit que los recoja. El
integrador debe saber que lo auditado es el árbol de trabajo, no un SHA con los cambios dentro.

Hallazgos por estado: **cerrados** H-1, H-2, H-3, H-4, H-5 y H-7. **Abiertos, ninguno bloqueante**:
H-6 (un aviso de rustdoc en `campus-core/src/html.rs:9`) y R-1 (con la política `optional`, una
lectura puede reescribir la cookie fuera del cerrojo; `almacen.rs:522` y `:537`). **Aceptados** A-1
a A-4. Los bloqueos de integración de la sección 8 —política `security-framework`/`rustls` contra
#47, dos `Secreto` y la fusión de módulos— siguen siendo ciertos y no los resuelve esta fase.

## Incidencia: pruebas contra el llavero real

Esta sección la escribe el integrador de la fase 2 y va **sin secretos**: no hay ningún valor,
nombre de cuenta ni ruta de nadie. Se cuenta para que no vuelva a pasar.

**Qué pasó.** Una tanda de pruebas del backend nativo (`LlaveroSistema`) se ejecutó sin que el
almacén de mentira de `keyring` estuviera instalado. Las pruebas del backend nativo escriben, leen y
borran a propósito —es su contrato—, así que la credencial **sintética** de la prueba acabó en el
Keychain real del sistema, bajo el servicio `mcp-usc`, y la misma tanda la borró después. No se
leyó ni se escribió ningún dato de la persona que lanzó `cargo test`, y la entrada que se creó fue
la de la prueba, con su nombre de sintética.

**Qué no se hace.** No se ha inspeccionado el llavero, ni se ha borrado ni restaurado ninguna
entrada personal, ni se ha repetido ninguna prueba que pudiera tocar el almacén del sistema.

**Qué impide que se repita.** Tres cosas, en capas:

1. `LlaveroSistema::nuevo_de_prueba()` es el único constructor que una prueba puede usar. Consulta
   la sonda de `keyring` —el constructor que hay instalado de verdad, no el `cfg` de la plataforma—
   y devuelve `None` cuando detrás hay un Keychain, un Credential Manager, un Secret Service o
   `keyutils`. La prueba falla en vez de escribir.
2. `crates/campus-auth/tests/sin_llavero_real.rs` recorre los `tests/` de todos los crates y falla
   si alguien vuelve a escribir `LlaveroSistema::nuevo()` o `Almacen::desde_entorno()` en una
   prueba. La lista de lo prohibido está en el propio fichero.
3. `tests/almacen.rs` inyecta `LlaveroMemoria` en vez de construir el adaptador del sistema, y
   `tests/llavero.rs` instala el almacén de mentira antes de tocar nada.

**Lo que sigue siendo verdad.** Un llavero es del sistema operativo y no de una prueba: cualquier
prueba nueva que quiera ejercitar el adaptador nativo tiene que instalar el almacén de mentira
primero y usar el constructor de prueba. Si una prueba necesita un backend en memoria, el camino es
`LlaveroMemoria`, no el llavero de la máquina.
