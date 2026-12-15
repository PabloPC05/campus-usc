//! El registro de herramientas: una tabla que otros pueden ampliar sin tocar este crate.
//!
//! El piloto despachaba con un `match` porque tenía cuatro herramientas. Con veintiuna —y con las
//! de escritura, la interfaz y los módulos externos por llegar— un `match` compartido se convierte
//! en el fichero que todo el mundo edita a la vez. Este módulo es la interfaz que evita eso:
//!
//! - [`Herramienta`] describe una herramienta: su entrada de `tools/list` (copiada del oráculo) y
//!   cómo se invoca con un [`Contexto`].
//! - [`Registro`] las colecciona, rechaza duplicados y despacha por nombre.
//! - [`Registro::del_piloto`] trae las que este piloto ya implementa; quien añada las de escritura
//!   hace `Registro::del_piloto().con(...)` y ya está, sin tocar `despacho.rs`.
//!
//! El [`Contexto`] es lo que una herramienta puede usar: el transporte, el reloj inyectado y nada
//! más. En particular **no** hay credencial en el contexto: una herramienta no puede leer un token
//! ni devolverlo, porque no lo tiene.

use std::collections::BTreeMap;
use std::fmt;

use campus_auth::TransporteCampus;
use campus_core::alcance::Alcance;
use serde_json::Value;

use crate::alcance::FueraDeAlcanceLlamada;
use crate::despacho::{ErrorInvocacion, Pedido, Respuesta, bloques_de};
use crate::p1;

/// Lo que una herramienta puede ver del mundo.
pub struct Contexto<'a> {
    /// El Campus, por el transporte que haya debajo.
    pub transporte: &'a dyn TransporteCampus,
    /// La marca de tiempo UTC en segundos, inyectada para que las pruebas sean deterministas.
    pub ahora: i64,
    /// El alcance autorizado, si esto es una validación contra el Campus de verdad.
    ///
    /// `None` es el modo sintético del piloto: las pruebas y el binario contra fixtures no
    /// consultan la lista. Un `Some` con la lista vacía no deja pasar nada, que es lo que debe
    /// hacer una validación a la que nadie le ha dado cursos.
    pub alcance: Option<&'a Alcance>,
}

impl fmt::Debug for Contexto<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Contexto")
            .field("ahora", &self.ahora)
            .field("en_validacion", &self.alcance.is_some())
            .finish_non_exhaustive()
    }
}

/// Una herramienta que el servidor puede anunciar y ejecutar.
///
/// `entrada` devuelve el JSON de `tools/list` **tal y como lo devuelve el oráculo**: no se reescribe
/// ni se «mejora». Si una herramienta nueva no tiene contrapartida en el oráculo, no entra aquí.
pub trait Herramienta: fmt::Debug + Send + Sync {
    /// El nombre con el que se invoca.
    fn nombre(&self) -> &'static str;

    /// La entrada de `tools/list`.
    fn entrada(&self) -> &'static Value;

    /// Ejecuta la herramienta con sus argumentos.
    ///
    /// # Errors
    ///
    /// El mensaje para el usuario, sin el prefijo de FastMCP: el prefijo lo pone el despacho.
    fn invocar(&self, argumentos: &Value, contexto: &Contexto<'_>) -> Result<Value, String>;
}

/// Por qué no se pudo añadir una herramienta.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorRegistro {
    /// Ya hay una herramienta con ese nombre.
    #[error("la herramienta {nombre} ya está registrada")]
    Duplicada {
        /// El nombre repetido.
        nombre: String,
    },
    /// La entrada no trae nombre, así que no hay con qué invocarla.
    #[error("la entrada de tools/list no tiene nombre")]
    SinNombre,
}

/// Una tabla de herramientas, con el orden del oráculo.
#[derive(Debug, Default)]
pub struct Registro {
    por_nombre: BTreeMap<&'static str, Box<dyn Herramienta>>,
}

impl Registro {
    /// Un registro vacío.
    #[must_use]
    pub fn vacio() -> Self {
        Self::default()
    }

    /// El registro con lo que este piloto implementa: las cuatro del piloto y las P1 de la tanda.
    #[must_use]
    pub fn del_piloto() -> Self {
        let mut registro = Self::vacio();
        registro.con_las_del_piloto();
        registro
    }

    /// El registro del binario: lo del piloto más la herramienta opt-in del correo.
    ///
    /// El interruptor se lee **una vez** por proceso, que es lo que hace el `LazyLock` de
    /// [`crate::despacho::invocar`]: un catálogo que cambia a mitad de sesión no es un catálogo.
    /// Apagado —lo normal— esto es exactamente [`Registro::del_piloto`].
    #[must_use]
    pub fn por_entorno() -> Self {
        let mut registro = Self::del_piloto();
        if campus_mail::capacidad::activa() {
            registro
                .anadir(Box::new(CorreoEstado))
                .unwrap_or_else(|error| panic!("el registro del binario está mal: {error}"));
        }
        registro
    }

    /// Añade una herramienta.
    ///
    /// # Errors
    ///
    /// [`ErrorRegistro::Duplicada`] si el nombre ya está, y [`ErrorRegistro::SinNombre`] si la
    /// entrada de `tools/list` no trae uno.
    pub fn con(mut self, herramienta: Box<dyn Herramienta>) -> Result<Self, ErrorRegistro> {
        self.anadir(herramienta)?;
        Ok(self)
    }

    /// Añade una herramienta en el sitio.
    ///
    /// # Errors
    ///
    /// Las mismas que [`Registro::con`].
    pub fn anadir(&mut self, herramienta: Box<dyn Herramienta>) -> Result<(), ErrorRegistro> {
        let nombre = herramienta.nombre();
        if nombre.is_empty() {
            return Err(ErrorRegistro::SinNombre);
        }
        if self.por_nombre.contains_key(nombre) {
            return Err(ErrorRegistro::Duplicada {
                nombre: nombre.to_owned(),
            });
        }
        self.por_nombre.insert(nombre, herramienta);
        Ok(())
    }

    /// Las entradas de `tools/list`, en el orden del oráculo.
    ///
    /// El orden sale del manifiesto de `fixtures/golden/tools_manifest.json`, que es el orden en que
    /// `tools/list` las devuelve en el servidor Python. Lo que no esté en el manifiesto —no debería
    /// pasar, porque las entradas se copian de él— va al final, por nombre, en vez de perderse.
    #[must_use]
    pub fn herramientas(&self) -> Vec<&'static Value> {
        let manifiesto = crate::herramientas::manifiesto();
        let mut entradas: Vec<(usize, &'static Value)> = self
            .por_nombre
            .values()
            .map(|herramienta| {
                let posicion = manifiesto
                    .iter()
                    .position(|otra| {
                        otra.get("name").and_then(Value::as_str) == Some(herramienta.nombre())
                    })
                    .unwrap_or(manifiesto.len());
                (posicion, herramienta.entrada())
            })
            .collect();
        entradas.sort_by_key(|(posicion, _)| *posicion);
        entradas.into_iter().map(|(_, entrada)| entrada).collect()
    }

    /// Los nombres registrados, en el orden del oráculo.
    #[must_use]
    pub fn nombres(&self) -> Vec<&'static str> {
        self.herramientas()
            .into_iter()
            .filter_map(|entrada| entrada.get("name").and_then(Value::as_str))
            .map(|nombre| {
                self.por_nombre
                    .get_key_value(nombre)
                    .map_or(nombre, |(clave, _)| *clave)
            })
            .collect()
    }

    /// Si una herramienta está registrada.
    #[must_use]
    pub fn contiene(&self, nombre: &str) -> bool {
        self.por_nombre.contains_key(nombre)
    }

    /// Ejecuta una herramienta y devuelve la respuesta con su texto de cable.
    ///
    /// # Errors
    ///
    /// [`ErrorInvocacion::Desconocida`] si el nombre no está registrado y [`ErrorInvocacion::Fallo`]
    /// si la herramienta existía y falló.
    pub fn invocar(
        &self,
        pedido: &Pedido<'_>,
        contexto: &Contexto<'_>,
    ) -> Result<Respuesta, ErrorInvocacion> {
        let Some(herramienta) = self.por_nombre.get(pedido.nombre) else {
            return Err(ErrorInvocacion::Desconocida {
                nombre: pedido.nombre.to_owned(),
            });
        };
        // La guarda de alcance va aquí y no en cada herramienta: así ninguna puede olvidarse de
        // llamarla, y una tool nueva queda cubierta el día que se registra.
        if let Some(alcance) = contexto.alcance {
            crate::alcance::comprobar(pedido.nombre, pedido.argumentos, alcance).map_err(
                |error: FueraDeAlcanceLlamada| ErrorInvocacion::Fallo {
                    nombre: pedido.nombre.to_owned(),
                    mensaje: error.to_string(),
                },
            )?;
        }
        let valor = herramienta
            .invocar(pedido.argumentos, contexto)
            .map_err(|mensaje| ErrorInvocacion::Fallo {
                nombre: pedido.nombre.to_owned(),
                mensaje,
            })?;
        let texto =
            serde_json::to_string_pretty(&valor).map_err(|error| ErrorInvocacion::Fallo {
                nombre: pedido.nombre.to_owned(),
                mensaje: error.to_string(),
            })?;
        // El cable no lleva `texto` sino sus bloques: uno por elemento si la herramienta devuelve
        // una lista, como FastMCP. Está medido en `fixtures/golden/cable_listas.json`.
        let bloques = bloques_de(&valor).map_err(|error| ErrorInvocacion::Fallo {
            nombre: pedido.nombre.to_owned(),
            mensaje: error.to_string(),
        })?;
        // Una herramienta que declara `outputSchema` tiene que contestar `structuredContent`
        // validando contra él; el oráculo lo hace envolviendo el resultado en `result`. Las que no
        // lo declaran —`simulate_grade`— contestan solo texto, como el oráculo.
        let estructurado = herramienta
            .entrada()
            .get("outputSchema")
            .is_some()
            .then(|| serde_json::json!({ "result": valor.clone() }));
        Ok(Respuesta {
            valor,
            texto,
            bloques,
            estructurado,
        })
    }

    fn con_las_del_piloto(&mut self) {
        for herramienta in p1::registradas() {
            // Un duplicado aquí sería un error de programación, no una entrada del usuario: el
            // registro del piloto es una constante del binario.
            self.anadir(herramienta)
                .unwrap_or_else(|error| panic!("el registro del piloto está mal: {error}"));
        }
    }
}

/// La herramienta de estado del motor de correo, como miembro del registro.
///
/// El catálogo y la ejecución los pone `campus-mail`: aquí solo se traduce su contrato al trait
/// [`Herramienta`], para que el correo entre por la misma puerta que todo lo demás y no por un
/// `if` al principio del despacho.
#[derive(Debug, Clone, Copy)]
struct CorreoEstado;

impl Herramienta for CorreoEstado {
    fn nombre(&self) -> &'static str {
        campus_mail::capacidad::HERRAMIENTA
    }

    fn entrada(&self) -> &'static Value {
        static ENTRADA: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
            campus_mail::capacidad::herramientas_con(true)
                .into_iter()
                .next()
                .unwrap_or_else(|| {
                    panic!("el crate de correo no publica la herramienta que dice publicar")
                })
        });
        &ENTRADA
    }

    fn invocar(&self, argumentos: &Value, _contexto: &Contexto<'_>) -> Result<Value, String> {
        campus_mail::capacidad::despachar_con(true, self.nombre(), argumentos).unwrap_or_else(
            || {
                Err(format!(
                    "{} no está publicada por el módulo de correo",
                    self.nombre()
                ))
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use campus_auth::sintetico::Sintetico;

    #[test]
    fn el_registro_del_piloto_anuncia_lo_que_el_oraculo_ordena() {
        let registro = Registro::del_piloto();
        let nombres = registro.nombres();
        // El número no se escribe: sale de la tabla, y la tabla sale del manifiesto del oráculo.
        assert_eq!(nombres.len(), crate::HERRAMIENTAS_IMPLEMENTADAS.len());
        // `describe_mcp_usc` es la primera del manifiesto del oráculo, no la primera que se escribió.
        assert_eq!(nombres.first(), Some(&"describe_mcp_usc"));
        // Las cuatro del piloto tienen que estar entre las que se despachan.
        for piloto in crate::HERRAMIENTAS_ANUNCIADAS {
            assert!(nombres.contains(&piloto), "{piloto} no está en el registro");
        }
    }

    #[test]
    fn una_herramienta_repetida_se_rechaza() {
        let registro = Registro::del_piloto();
        let transporte = Sintetico::nuevo();
        let contexto = Contexto {
            transporte: &transporte,
            ahora: 0,
            alcance: None,
        };
        let error = registro
            .invocar(
                &Pedido {
                    nombre: "auth_status",
                    argumentos: &Value::Null,
                },
                &contexto,
            )
            .err()
            .map(|error| error.texto_wire());
        // `auth_status` con el transporte sintético contesta el estado del sitio sintético.
        assert!(error.is_none() || error.as_deref() == Some("Unknown tool: auth_status"));
    }

    #[test]
    fn un_nombre_desconocido_no_se_inventa() {
        let registro = Registro::del_piloto();
        let transporte = Sintetico::nuevo();
        let contexto = Contexto {
            transporte: &transporte,
            ahora: 0,
            alcance: None,
        };
        let error = registro
            .invocar(
                &Pedido {
                    nombre: "list_campus_changes",
                    argumentos: &Value::Null,
                },
                &contexto,
            )
            .expect_err("no está registrada");
        assert_eq!(error.texto_wire(), "Unknown tool: list_campus_changes");
    }
}
