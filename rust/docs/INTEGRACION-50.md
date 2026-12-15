# Coordinación con la línea de fuentes públicas (#50): qué se junta y qué no se duplica

Esta rama (`rust/academic-completion`) y la de fuentes públicas (`rust/cli-public`, el PR #50) salen
del mismo punto —`rust/consolidation` en `4a1d2cd`— y avanzan en paralelo. Este documento fija el
contrato para juntarlas sin que ninguna de las dos reimplemente la otra. **Esta rama no copia ni un
parser de `campus-public`** y no añade su crate al workspace: hacerlo duplicaría 23 000 líneas y
rompería el workspace de quien no tenga el otro PR.

## 1. Qué trae cada una

| Línea | Aporta | No toca |
| --- | --- | --- |
| `rust/cli-public` (#50) | crate nuevo `campus-public` con `catalogo`, `planes`, `horarios`, `examenes`, `ics`, `cache`, `web`, `http` y `url`; binario `campus-fuentes`; `docs/FUENTES-PUBLICAS.md` y `docs/DELTA-INTEGRADOR.md` | los cinco crates del piloto, el paquete Python y el servidor MCP |
| `rust/academic-completion` (esta) | 17 lecturas P1 restantes, recursos y prompts del oráculo, histórico por identidad, la guarda de alcance, el arreglo del cambio de hora y el ledger que cuenta | el crate `campus-public`, que no existe aquí |

## 2. Lo único que hay que juntar a mano

1. **`rust/Cargo.toml`**, la línea de `members` con `crates/campus-public`, que trae #50. Conflicto
   de una línea con cualquier otra rama que añada miembros; el orden da igual.
2. **`rust/Cargo.lock`**, la entrada `campus-public` de #50. No hay paquetes nuevos: sus
   dependencias ya estaban fijadas.
3. **`rust/crates/campus-cli/src/ordenes.rs`**, si se quiere colgar `campus-fuentes` del binario del
   piloto: el `match` de `ejecutar` gana un brazo y el crate gana la dependencia de ruta, como
   describe #50 en su `DELTA-INTEGRADOR.md`. Esta rama no lo ha hecho porque la dependencia no
   existe aquí; el brazo sin `campus-public` no compila, y un `match` roto es peor que una tarea
   pendiente.
4. **`rust/docs/PARITY-LEDGER.md`**: el generador de esta rama cuenta ya las P1 reales, y las P3 que
   #50 implementa (`list_usc_degrees`, `get_official_exam_dates`, `list_degree_timetables`…) siguen
   como P3. Cuando #50 entre, el cambio es en el generador (`IMPLEMENTADAS_P3` o equivalente), no en
   el documento; `crates/campus-protocol/tests/ledger.rs` falla si los números y el registro se
   separan, y avisará de lo que haya que decidir.
5. **`rust/docs/CRATE-BOUNDARIES.md`**: una fila para `campus-public` y su regla de dependencia (no
   puede depender de `campus-auth`, que es lo que le permite no arrastrar credenciales).

## 3. El fallo DST de #50 está arreglado aquí, y hay que llevárselo

`campus-public::ics` no calcula el desfase por su cuenta: llama a `campus_core::madrid::desfase_madrid`
(`crates/campus-public/src/ics.rs`). Esa función estaba mal desde el piloto: `ultimo_domingo`
restaba el índice del día de la semana como si el domingo fuera 0, y con lunes = 0 el domingo es 6.
El cambio de hora caía hasta seis días antes de tiempo.

Los dorados de #50 lo pillan, porque incluyen los cambios de hora al segundo. Con el `madrid.rs` de
`3120432` (la base de las dos ramas), los cuatro casos de 2026 dan esto:

| instante UTC | oráculo (`public_cases.json`) | `madrid.rs` antes | `madrid.rs` ahora |
| --- | --- | --- | --- |
| `2026-03-29T00:59:59Z` | 1 | 1 | 1 |
| `2026-03-29T01:00:00Z` | 2 | **1** | 2 |
| `2026-10-25T00:59:59Z` | 2 | 2 | 2 |
| `2026-10-25T01:00:00Z` | 1 | **2** | 1 |

Dos de los siete casos de `desfases` fallaban. Por eso:

- al juntar, **el `campus-core/src/madrid.rs` que manda es el de esta rama** (commit que arregla
  `ultimo_domingo`); el de #50 es idéntico al viejo y pisarlo reintroduce el fallo;
- después de juntar, `cargo test -p campus-public --locked` en la rama integrada tiene que quedar en
  verde **sin tocar `public_cases.json`**: si un dorado hay que retocarlo, es que el port se ha
  desviado, no el dorado;
- los dorados nuevos de esta rama (`micro_cases.json`) cubren los mismos instantes y tres años más,
  así que el fallo no puede volver por ninguna de las dos puertas.

## 4. Lo que ninguna de las dos hace

- No se publica ninguna release, no se despliega nada, no se compra nada y no se toca configuración
  personal.
- `campus-public` **no** habla con la USC en esta fase: su `http` es un trait y sus pruebas van
  contra bucle local. El transporte HTTPS real con política de destinos sigue pendiente y es línea
  propia, no de esta tanda.
- Ni #50 ni esta rama anuncian herramientas nuevas en el cable del binario del piloto: el registro
  despacha más, el `tools/list` del binario sigue anunciando cuatro porque su transporte es
  sintético. Un servidor con transporte real las anuncia con una línea, y eso es de la fase de
  integración.

## 5. Orden de fusión recomendado

1. #50 primero (crate nuevo, cero conflictos con los cinco del piloto).
2. Esta rama después, resolviendo los cuatro puntos del apartado 2. El único fichero que las dos
   tocan de verdad es `rust/Cargo.toml`, y es la línea de `members`.
3. `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
   `cargo test --workspace --locked` y `cargo build --release --locked` en la rama integrada, en los
   tres sistemas, antes de anunciar nada.
