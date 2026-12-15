//! Idempotencia y el estado que no se puede olvidar.
//!
//! El token ya impide ejecutar dos veces la misma confirmación. La clave de idempotencia cubre
//! otra cosa: que el **mismo efecto** llegue dos veces por el camino de abajo (un reintento del
//! transporte, un cliente que repite la llamada) y que un resultado **desconocido** no se convierta
//! en un segundo envío.
//!
//! Tres estados, sin cuarto:
//!
//! | Estado | Significa | Qué permite |
//! | --- | --- | --- |
//! | `EnCurso` | reservada, sin respuesta todavía | nada: otra llamada con la misma clave se rechaza |
//! | `Aplicada` | el Campus contestó que sí | devolver el resultado guardado sin volver a escribir |
//! | `Desconocida` | se envió y no se sabe | nada, nunca: la clave queda envenenada |
//!
//! Reglas que vienen de #35 y #36 y que aquí son código:
//!
//! - el digesto de la clave cubre el payload **y** los adjuntos, así que la misma clave con otro
//!   contenido es un rechazo, no un replay mentiroso;
//! - no se evicta `EnCurso` ni `Desconocida`: si el almacén se llena, se rechaza la escritura en
//!   lugar de olvidar una operación que puede estar viva;
//! - una negativa **declarada** del Campus no es `Desconocida`: se responde `ok: false` y el token
//!   ya está gastado, pero la clave no se envenena.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::azar::FuenteAzar;
use crate::digesto::sha256_hex;
use crate::error::ErrorEscritura;

/// Cuántas claves se recuerdan como máximo.
pub const CAPACIDAD_POR_DEFECTO: usize = 256;
/// El texto de un rechazo por clave reutilizada.
pub const CLAVE_REUTILIZADA: &str =
    "La clave de idempotencia ya se usó para otro contenido; no se envió nada.";
/// El texto de un rechazo por resultado desconocido.
pub const CLAVE_DESCONOCIDA: &str = "La clave de idempotencia quedó con un resultado desconocido: no se puede reintentar. Comprueba el estado con una lectura.";

/// Lo que se sabe de una clave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    /// Reservada y sin respuesta.
    EnCurso,
    /// El Campus confirmó el efecto.
    Aplicada,
    /// Se envió y no hay forma de saber si ocurrió.
    Desconocida,
}

#[derive(Debug, Clone)]
struct Entrada {
    digesto: String,
    estado: Estado,
    resultado: Option<Value>,
}

/// Qué toca hacer con una clave recién reservada.
#[derive(Debug, Clone)]
pub enum Turno {
    /// Nadie la había usado: se puede escribir.
    Nuevo,
    /// Ya se escribió antes con el mismo contenido: se devuelve aquel resultado.
    YaAplicado(Value),
}

/// Claves de idempotencia y su estado.
#[derive(Clone)]
pub struct AlmacenIdempotencia {
    capacidad: usize,
    entradas: Arc<Mutex<BTreeMap<String, Entrada>>>,
}

impl fmt::Debug for AlmacenIdempotencia {
    fn fmt(&self, formato: &mut fmt::Formatter<'_>) -> fmt::Result {
        formato
            .debug_struct("AlmacenIdempotencia")
            .field("capacidad", &self.capacidad)
            .field("usadas", &self.usadas())
            .finish_non_exhaustive()
    }
}

impl AlmacenIdempotencia {
    /// Un almacén con capacidad limitada.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si la capacidad es cero.
    pub fn nuevo(capacidad: usize) -> Result<Self, ErrorEscritura> {
        if capacidad == 0 {
            return Err(ErrorEscritura::Peticion(
                "la capacidad del almacén de idempotencia debe ser mayor que cero".to_owned(),
            ));
        }
        Ok(Self {
            capacidad,
            entradas: Arc::new(Mutex::new(BTreeMap::new())),
        })
    }

    /// Cuántas claves se recuerdan.
    #[must_use]
    pub fn usadas(&self) -> usize {
        self.entradas
            .lock()
            .expect("el almacén no se envenena")
            .len()
    }

    /// El estado de una clave, si se conoce.
    #[must_use]
    pub fn estado(&self, clave: &str) -> Option<Estado> {
        self.entradas
            .lock()
            .expect("el almacén no se envenena")
            .get(clave)
            .map(|entrada| entrada.estado)
    }

    /// Reserva la clave para un contenido concreto.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Idempotencia`] si la clave está en curso, envenenada o usada con otro
    /// contenido, y también si el almacén está lleno: en ese caso no se escribe nada.
    pub fn reservar(&self, clave: &str, digesto: &str) -> Result<Turno, ErrorEscritura> {
        valida_clave(clave)?;
        let mut entradas = self.entradas.lock().expect("el almacén no se envenena");
        match entradas.get(clave) {
            None => {
                if entradas.len() >= self.capacidad {
                    return Err(ErrorEscritura::Idempotencia(
                        "El almacén de idempotencia está lleno: no se escribe nada para no olvidar operaciones vivas."
                            .to_owned(),
                    ));
                }
                entradas.insert(
                    clave.to_owned(),
                    Entrada {
                        digesto: digesto.to_owned(),
                        estado: Estado::EnCurso,
                        resultado: None,
                    },
                );
                Ok(Turno::Nuevo)
            }
            Some(entrada) => {
                if entrada.digesto != digesto {
                    return Err(ErrorEscritura::Idempotencia(CLAVE_REUTILIZADA.to_owned()));
                }
                match entrada.estado {
                    Estado::Aplicada => Ok(Turno::YaAplicado(
                        entrada.resultado.clone().unwrap_or(Value::Null),
                    )),
                    Estado::EnCurso => Err(ErrorEscritura::Idempotencia(
                        "Hay una escritura en curso con esta clave; no se envía otra.".to_owned(),
                    )),
                    Estado::Desconocida => {
                        Err(ErrorEscritura::Idempotencia(CLAVE_DESCONOCIDA.to_owned()))
                    }
                }
            }
        }
    }

    /// Marca la clave como aplicada, con el resultado que se devolvió.
    pub fn aplicar(&self, clave: &str, resultado: Value) {
        if let Some(entrada) = self
            .entradas
            .lock()
            .expect("el almacén no se envenena")
            .get_mut(clave)
        {
            entrada.estado = Estado::Aplicada;
            entrada.resultado = Some(resultado);
        }
    }

    /// Marca la clave como desconocida: se envió y no hay respuesta que valga.
    pub fn desconocer(&self, clave: &str) {
        if let Some(entrada) = self
            .entradas
            .lock()
            .expect("el almacén no se envenena")
            .get_mut(clave)
        {
            entrada.estado = Estado::Desconocida;
            entrada.resultado = None;
        }
    }

    /// Suelta una reserva que **no** llegó a enviarse. Devuelve si la soltó.
    ///
    /// Solo se suelta `EnCurso`: liberar una clave aplicada borraría la prueba de que se escribió,
    /// y liberar una desconocida invitaría a repetir un efecto que puede existir.
    pub fn liberar(&self, clave: &str) -> bool {
        let mut entradas = self.entradas.lock().expect("el almacén no se envenena");
        match entradas.get(clave).map(|entrada| entrada.estado) {
            Some(Estado::EnCurso) => entradas.remove(clave).is_some(),
            _ => false,
        }
    }
}

/// Comprueba la forma de una clave: 1 a 128 caracteres de `[A-Za-z0-9._:-]`, como el oráculo.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si la clave no tiene esa forma.
pub fn valida_clave(clave: &str) -> Result<(), ErrorEscritura> {
    let valida = !clave.is_empty()
        && clave.chars().count() <= 128
        && clave.chars().all(|caracter| {
            caracter.is_ascii_alphanumeric() || matches!(caracter, '.' | '_' | ':' | '-')
        });
    if valida {
        Ok(())
    } else {
        Err(ErrorEscritura::Peticion(
            "client_request_id debe tener entre 1 y 128 caracteres alfanuméricos, punto, guion, guion bajo o dos puntos"
                .to_owned(),
        ))
    }
}

/// Una clave nueva, con la forma que usa el oráculo (`mcp-` y 24 hexadígitos).
///
/// # Errors
///
/// [`ErrorEscritura::Azar`] si no hay entropía.
pub fn clave_nueva(azar: &dyn FuenteAzar) -> Result<String, ErrorEscritura> {
    let mut bytes = [0u8; 12];
    azar.rellenar(&mut bytes)?;
    Ok(format!("mcp-{}", sha256_hex(&bytes)[..24].to_owned()))
}

#[cfg(test)]
mod pruebas {
    use serde_json::json;

    use super::{AlmacenIdempotencia, CLAVE_DESCONOCIDA, CLAVE_REUTILIZADA, Estado, Turno};

    #[test]
    fn la_misma_clave_y_el_mismo_contenido_devuelven_lo_aplicado() {
        let almacen = AlmacenIdempotencia::nuevo(8).unwrap();
        assert!(matches!(
            almacen.reservar("mcp-1", "d").unwrap(),
            Turno::Nuevo
        ));
        almacen.aplicar("mcp-1", json!({"ok": true}));

        let turno = almacen.reservar("mcp-1", "d").unwrap();
        assert!(matches!(turno, Turno::YaAplicado(valor) if valor == json!({"ok": true})));
    }

    #[test]
    fn la_misma_clave_con_otro_contenido_se_rechaza() {
        let almacen = AlmacenIdempotencia::nuevo(8).unwrap();
        almacen.reservar("mcp-1", "d").unwrap();
        let error = almacen.reservar("mcp-1", "otro").unwrap_err();
        assert_eq!(error.to_string(), CLAVE_REUTILIZADA);
    }

    #[test]
    fn una_clave_en_curso_no_admite_otra_llamada() {
        let almacen = AlmacenIdempotencia::nuevo(8).unwrap();
        almacen.reservar("mcp-1", "d").unwrap();
        assert!(almacen.reservar("mcp-1", "d").is_err());
    }

    #[test]
    fn una_clave_desconocida_no_se_reintenta() {
        let almacen = AlmacenIdempotencia::nuevo(8).unwrap();
        almacen.reservar("mcp-1", "d").unwrap();
        almacen.desconocer("mcp-1");
        assert_eq!(almacen.estado("mcp-1"), Some(Estado::Desconocida));
        assert_eq!(
            almacen.reservar("mcp-1", "d").unwrap_err().to_string(),
            CLAVE_DESCONOCIDA
        );
        assert!(!almacen.liberar("mcp-1"));
        assert_eq!(almacen.estado("mcp-1"), Some(Estado::Desconocida));
    }

    #[test]
    fn el_almacen_lleno_rechaza_en_vez_de_olvidar() {
        let almacen = AlmacenIdempotencia::nuevo(1).unwrap();
        almacen.reservar("mcp-1", "d").unwrap();
        assert!(almacen.reservar("mcp-2", "d").is_err());
        assert_eq!(almacen.usadas(), 1);
    }

    #[test]
    fn las_claves_tienen_la_forma_del_oraculo() {
        let almacen = AlmacenIdempotencia::nuevo(4).unwrap();
        assert!(almacen.reservar("mcp-abc.123:_x-y", "d").is_ok());
        assert!(almacen.reservar("", "d").is_err());
        assert!(almacen.reservar("con espacio", "d").is_err());
        assert!(almacen.reservar(&"a".repeat(129), "d").is_err());
    }
}
