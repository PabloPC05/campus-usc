//! El almacén de confirmaciones: un token, un uso, un payload, una cuenta, un rato.
//!
//! Es el puerto directo de `campus_usc_core/confirmations.py` de #34, con las cuatro reglas que
//! sus pruebas fijan y que aquí se vuelven a atacar (ver `tests/seguridad.rs`):
//!
//! 1. El token vale para **una** acción y **un** payload exactos: cambiar un parámetro lo invalida.
//! 2. Vale **una sola vez**. Un intento rechazado también lo gasta, así que un token robado no se
//!    puede probar dos veces con payloads distintos.
//! 3. Caduca entre 30 y 900 segundos, y el TTL se comprueba con el reloj inyectado.
//! 4. La comparación del digesto es en tiempo constante.
//!
//! El token no aparece en `Debug` ni en ningún mensaje de error: solo se entrega una vez, en el
//! JSON del `preview_*`, para que el cliente lo enseñe y lo devuelva con la aprobación.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::azar::FuenteAzar;
use crate::digesto::{base64_url, digesto_de, igualdad_constante};
use crate::error::ErrorEscritura;
use crate::reloj::Reloj;

/// El mínimo que acepta el oráculo.
pub const TTL_MINIMO: u64 = 30;
/// El máximo que acepta el oráculo.
pub const TTL_MAXIMO: u64 = 900;
/// El TTL que usa el oráculo por defecto.
pub const TTL_POR_DEFECTO: u64 = 300;
/// La longitud del nombre de acción, igual que en el oráculo.
pub const LONGITUD_MAXIMA_ACCION: usize = 100;
/// Bytes de entropía por token: 18 dan 24 caracteres URL-safe, como `secrets.token_urlsafe(18)`.
const BYTES_DE_TOKEN: usize = 18;

/// El texto del oráculo para un token que no sirve. Se repite literal a propósito: es contrato.
pub const TOKEN_INVALIDO: &str = "Token de confirmación inválido, caducado o ligado a otros parámetros. Solicita una nueva vista previa.";

/// Lo que se entrega al cliente cuando una vista previa puede ejecutarse.
#[derive(Clone)]
pub struct Recibo {
    token: String,
    segundos: u64,
}

impl Recibo {
    /// El token, para devolverlo en el JSON y volver a llamar. No se registra, no se imprime.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Los segundos que le quedan de vida en el momento de emitirlo.
    #[must_use]
    pub fn segundos(&self) -> u64 {
        self.segundos
    }

    /// Las cuatro claves del oráculo, para mezclarlas con el contexto de la vista previa.
    #[must_use]
    pub fn json(&self) -> Value {
        json!({
            "confirmation_token": self.token,
            "expires_in_seconds": self.segundos,
            "requires_confirmation": true,
        })
    }
}

impl fmt::Debug for Recibo {
    fn fmt(&self, formato: &mut fmt::Formatter<'_>) -> fmt::Result {
        formato
            .debug_struct("Recibo")
            .field("token", &"<redactado>")
            .field("segundos", &self.segundos)
            .finish()
    }
}

#[derive(Debug, Clone)]
struct Pendiente {
    accion: String,
    digesto: String,
    expira: f64,
}

/// Tokens vivos, en memoria, por proceso y por cuenta.
#[derive(Clone)]
pub struct AlmacenConfirmaciones {
    segundos: u64,
    reloj: Arc<dyn Reloj>,
    azar: Arc<dyn FuenteAzar>,
    pendientes: Arc<Mutex<BTreeMap<String, Pendiente>>>,
}

impl fmt::Debug for AlmacenConfirmaciones {
    fn fmt(&self, formato: &mut fmt::Formatter<'_>) -> fmt::Result {
        formato
            .debug_struct("AlmacenConfirmaciones")
            .field("ttl_segundos", &self.segundos)
            .field("pendientes", &self.pendientes())
            .finish_non_exhaustive()
    }
}

impl AlmacenConfirmaciones {
    /// Un almacén con un TTL concreto.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si el TTL sale de `[30, 900]`, igual que el oráculo: un token
    /// eterno no es un token.
    pub fn nuevo(
        ttl_segundos: u64,
        reloj: Arc<dyn Reloj>,
        azar: Arc<dyn FuenteAzar>,
    ) -> Result<Self, ErrorEscritura> {
        if !(TTL_MINIMO..=TTL_MAXIMO).contains(&ttl_segundos) {
            return Err(ErrorEscritura::Peticion(format!(
                "ttl_segundos debe estar entre {TTL_MINIMO} y {TTL_MAXIMO}"
            )));
        }
        Ok(Self {
            segundos: ttl_segundos,
            reloj,
            azar,
            pendientes: Arc::new(Mutex::new(BTreeMap::new())),
        })
    }

    /// El TTL configurado.
    #[must_use]
    pub fn ttl_segundos(&self) -> u64 {
        self.segundos
    }

    /// Cuántos tokens vivos hay, ya purgados.
    #[must_use]
    pub fn pendientes(&self) -> usize {
        let mut pendientes = self.pendientes.lock().expect("el almacén no se envenena");
        purgar(&mut pendientes, self.reloj.monotono());
        pendientes.len()
    }

    /// Acuña un token para una acción y un payload exactos.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si la acción no es válida, [`ErrorEscritura::Azar`] si no hay
    /// entropía.
    pub fn emitir(&self, accion: &str, payload: &Value) -> Result<Recibo, ErrorEscritura> {
        if accion.is_empty() || accion.chars().count() > LONGITUD_MAXIMA_ACCION {
            return Err(ErrorEscritura::Peticion("action no es válida".to_owned()));
        }
        let ahora = self.reloj.monotono();
        let mut pendientes = self.pendientes.lock().expect("el almacén no se envenena");
        purgar(&mut pendientes, ahora);
        let mut bytes = [0u8; BYTES_DE_TOKEN];
        self.azar.rellenar(&mut bytes)?;
        let token = base64_url(&bytes);
        pendientes.insert(
            token.clone(),
            Pendiente {
                accion: accion.to_owned(),
                digesto: digesto_de(accion, payload),
                expira: ahora + a_f64(self.segundos),
            },
        );
        Ok(Recibo {
            token,
            segundos: self.segundos,
        })
    }

    /// Gasta un token. Sea cual sea el resultado, el token ya no existe.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Confirmacion`] si el token falta, no existe, caducó o está ligado a otra
    /// acción o a otro payload. Ese error **no** dice cuál de las cuatro cosas pasó: el oráculo
    /// tampoco, y decirlo ayudaría a quien prueba tokens.
    pub fn consumir(
        &self,
        token: &str,
        accion: &str,
        payload: &Value,
    ) -> Result<(), ErrorEscritura> {
        if token.is_empty() {
            return Err(ErrorEscritura::Confirmacion(
                "Se requiere un token de confirmación".to_owned(),
            ));
        }
        let ahora = self.reloj.monotono();
        let mut pendientes = self.pendientes.lock().expect("el almacén no se envenena");
        purgar(&mut pendientes, ahora);
        let gastado = pendientes.remove(token);
        let digesto = digesto_de(accion, payload);
        match gastado {
            Some(pendiente)
                if pendiente.expira >= ahora
                    && pendiente.accion == accion
                    && igualdad_constante(&pendiente.digesto, &digesto) =>
            {
                Ok(())
            }
            _ => Err(ErrorEscritura::Confirmacion(TOKEN_INVALIDO.to_owned())),
        }
    }

    /// Retira un token sin gastarlo en una escritura. Devuelve si existía.
    pub fn revocar(&self, token: &str) -> bool {
        self.pendientes
            .lock()
            .expect("el almacén no se envenena")
            .remove(token)
            .is_some()
    }

    /// Retira todos los tokens vivos.
    ///
    /// Es lo que hay que llamar al cerrar sesión o al cambiar de cuenta: el oráculo lo hace al
    /// revocar la sesión, porque un token vivo puede acuñar una escritura con la cuenta nueva.
    pub fn revocar_todo(&self) {
        self.pendientes
            .lock()
            .expect("el almacén no se envenena")
            .clear();
    }
}

/// El TTL en segundos, como f64. El rango válido es 30..=900, así que no se pierde nada; el
/// `allow` existe porque el lint no puede saber ese rango.
#[allow(clippy::cast_precision_loss)]
fn a_f64(segundos: u64) -> f64 {
    segundos as f64
}

fn purgar(pendientes: &mut BTreeMap<String, Pendiente>, ahora: f64) {
    pendientes.retain(|_, pendiente| pendiente.expira >= ahora);
}

#[cfg(test)]
mod pruebas {
    use std::sync::Arc;

    use serde_json::json;

    use super::{AlmacenConfirmaciones, TTL_MAXIMO, TTL_MINIMO};
    use crate::azar::AzarFijo;
    use crate::error::ErrorEscritura;
    use crate::reloj::RelojManual;

    fn almacen(ttl: u64) -> (AlmacenConfirmaciones, Arc<RelojManual>) {
        let reloj = Arc::new(RelojManual::en(1_000.0));
        let azar = Arc::new(AzarFijo::con(vec![7, 8, 9]));
        let almacen =
            AlmacenConfirmaciones::nuevo(ttl, reloj.clone(), azar).expect("el TTL es válido");
        (almacen, reloj)
    }

    #[test]
    fn el_ttl_fuera_de_rango_no_construye() {
        let reloj = Arc::new(RelojManual::default());
        let azar = Arc::new(AzarFijo::con(vec![1]));
        assert!(AlmacenConfirmaciones::nuevo(TTL_MINIMO - 1, reloj.clone(), azar.clone()).is_err());
        assert!(AlmacenConfirmaciones::nuevo(TTL_MAXIMO + 1, reloj, azar).is_err());
    }

    #[test]
    fn el_token_sirve_una_vez_y_solo_con_su_payload() {
        let (almacen, _) = almacen(300);
        let payload = json!({"course_id": 101});
        let recibo = almacen
            .emitir("contextual.mark_course_self_completed", &payload)
            .unwrap();
        assert_eq!(almacen.pendientes(), 1);

        let ajeno = almacen.consumir(
            recibo.token(),
            "contextual.mark_course_self_completed",
            &json!({"course_id": 102}),
        );
        assert!(ajeno.is_err());
        // El intento fallido ya lo gastó: el dueño tampoco puede.
        let propio = almacen.consumir(
            recibo.token(),
            "contextual.mark_course_self_completed",
            &payload,
        );
        assert!(propio.is_err());
        assert_eq!(almacen.pendientes(), 0);
    }

    #[test]
    fn otra_accion_con_el_mismo_payload_no_vale() {
        let (almacen, _) = almacen(300);
        let payload = json!({"cmid": 1});
        let recibo = almacen
            .emitir(
                "contextual.update_activity_completion_status_manually",
                &payload,
            )
            .unwrap();
        assert!(
            almacen
                .consumir(
                    recibo.token(),
                    "contextual.mark_course_self_completed",
                    &payload
                )
                .is_err()
        );
    }

    #[test]
    fn el_token_caduca_en_el_segundo_exacto() {
        let (almacen, reloj) = almacen(30);
        let payload = json!({"event_id": 7001});
        let recibo = almacen
            .emitir("contextual.delete_personal_calendar_event", &payload)
            .unwrap();

        reloj.avanzar(30.0);
        assert!(
            almacen
                .consumir(
                    recibo.token(),
                    "contextual.delete_personal_calendar_event",
                    &payload
                )
                .is_ok()
        );

        let recibo = almacen
            .emitir("contextual.delete_personal_calendar_event", &payload)
            .unwrap();
        reloj.avanzar(31.0);
        assert!(
            almacen
                .consumir(
                    recibo.token(),
                    "contextual.delete_personal_calendar_event",
                    &payload
                )
                .is_err()
        );
    }

    #[test]
    fn revocar_todo_no_deja_nada_vivo() {
        let (almacen, _) = almacen(300);
        let recibo = almacen
            .emitir("contextual.mark_course_self_completed", &json!({}))
            .unwrap();
        almacen.revocar_todo();
        assert_eq!(almacen.pendientes(), 0);
        assert!(matches!(
            almacen.consumir(
                recibo.token(),
                "contextual.mark_course_self_completed",
                &json!({})
            ),
            Err(ErrorEscritura::Confirmacion(_))
        ));
    }

    #[test]
    fn el_recibo_no_filtra_el_token_en_debug() {
        let (almacen, _) = almacen(300);
        let recibo = almacen
            .emitir("contextual.mark_course_self_completed", &json!({}))
            .unwrap();
        let texto = format!("{recibo:?} {almacen:?}");
        assert!(!texto.contains(recibo.token()));
    }
}
