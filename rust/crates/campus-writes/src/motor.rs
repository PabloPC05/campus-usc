//! El motor: vista previa, revalidación bajo cerrojo, aprobación, consumo y una sola escritura.
//!
//! El orden no es negociable y es lo que hace segura la escritura:
//!
//! ```text
//! preview_*  ──────────────► token ligado a (cuenta, generación, petición, contexto)
//! ejecutar   ── cerrojo ──► 1. validar argumentos
//!                            2. identidad fresca (cuenta y generación)
//!                            3. repetir la vista previa y comparar: si Moodle ya no lo permite,
//!                               se rechaza **sin gastar el token**
//!                            4. aprobación humana, con el contexto exacto delante
//!                            5. reservar la clave de idempotencia
//!                            6. consumir el token (atómico, un solo uso)
//!                            7. escribir UNA vez, sin reintentos
//!                            8. aplicada → resultado; incierta → `outcome: unknown`
//! ```
//!
//! El cerrojo serializa a los escritores locales para que no haya ventana entre «he comprobado que
//! se puede» y «lo he hecho». Lo que Moodle cambie por su cuenta no lo puede cerrar ningún cerrojo
//! local: por eso el paso 3 se repite, el 6 ata el token al contexto nuevo y el 8 prefiere decir «no
//! sé» antes que repetir un envío.

use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

use crate::acciones::{self, FalloEjecucion, Peticion, ResultadoEjecucion};
use crate::aprobacion::{Aprobador, AprobadorAusente, Decision, SolicitudAprobacion};
use crate::azar::{AzarDelSistema, FuenteAzar};
use crate::confirmacion::{AlmacenConfirmaciones, Recibo, TTL_POR_DEFECTO};
use crate::digesto::digesto_de;
use crate::error::ErrorEscritura;
use crate::idempotencia::{AlmacenIdempotencia, CAPACIDAD_POR_DEFECTO, Turno, clave_nueva};
use crate::proveedor::{IdentidadSesion, ProveedorEscrituras};
use crate::reloj::{Reloj, RelojDelSistema};

/// Si el motor escribe o solo enseña.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// Solo vistas previas. Es el modo por defecto y el único que debería anunciarse sin revisión.
    SoloLectura,
    /// Escrituras con aprobación humana. Se activa a propósito, nunca por omisión.
    EscriturasConAprobacion,
}

/// Cómo se monta un motor.
pub struct Configuracion {
    /// De dónde salen las lecturas y adónde va la escritura.
    pub proveedor: Arc<dyn ProveedorEscrituras>,
    /// El reloj que caduca los tokens.
    pub reloj: Arc<dyn Reloj>,
    /// La superficie humana. Sin él no hay escrituras.
    pub aprobador: Arc<dyn Aprobador>,
    /// La entropía de los tokens.
    pub azar: Arc<dyn FuenteAzar>,
    /// TTL de las confirmaciones, en segundos.
    pub ttl_confirmacion: u64,
    /// Cuántas claves de idempotencia se recuerdan.
    pub capacidad_idempotencia: usize,
    /// Si se escribe o no.
    pub modo: Modo,
}

impl std::fmt::Debug for Configuracion {
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formato
            .debug_struct("Configuracion")
            .field("ttl_confirmacion", &self.ttl_confirmacion)
            .field("capacidad_idempotencia", &self.capacidad_idempotencia)
            .field("modo", &self.modo)
            .finish_non_exhaustive()
    }
}

impl Configuracion {
    /// Un motor de solo lectura sobre un proveedor.
    #[must_use]
    pub fn solo_lectura(proveedor: Arc<dyn ProveedorEscrituras>) -> Self {
        Self {
            proveedor,
            reloj: Arc::new(RelojDelSistema::nuevo()),
            aprobador: Arc::new(AprobadorAusente),
            azar: Arc::new(AzarDelSistema),
            ttl_confirmacion: TTL_POR_DEFECTO,
            capacidad_idempotencia: CAPACIDAD_POR_DEFECTO,
            modo: Modo::SoloLectura,
        }
    }

    /// Un motor que ejecuta lo que el aprobador conceda.
    #[must_use]
    pub fn con_aprobacion(
        proveedor: Arc<dyn ProveedorEscrituras>,
        aprobador: Arc<dyn Aprobador>,
    ) -> Self {
        Self {
            aprobador,
            modo: Modo::EscriturasConAprobacion,
            ..Self::solo_lectura(proveedor)
        }
    }
}

/// Lo que el servidor usa para todo: leer contexto, acuñar tokens y escribir una vez.
pub struct Motor {
    proveedor: Arc<dyn ProveedorEscrituras>,
    aprobador: Arc<dyn Aprobador>,
    azar: Arc<dyn FuenteAzar>,
    confirmaciones: AlmacenConfirmaciones,
    idempotencia: AlmacenIdempotencia,
    modo: Modo,
    cerrojo: Mutex<()>,
}

impl std::fmt::Debug for Motor {
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formato
            .debug_struct("Motor")
            .field("modo", &self.modo)
            .field("confirmaciones", &self.confirmaciones)
            .field("idempotencia", &self.idempotencia)
            .finish_non_exhaustive()
    }
}

impl Motor {
    /// Monta el motor.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si el TTL o la capacidad no valen.
    pub fn nuevo(configuracion: Configuracion) -> Result<Self, ErrorEscritura> {
        let confirmaciones = AlmacenConfirmaciones::nuevo(
            configuracion.ttl_confirmacion,
            configuracion.reloj,
            configuracion.azar.clone(),
        )?;
        let idempotencia = AlmacenIdempotencia::nuevo(configuracion.capacidad_idempotencia)?;
        Ok(Self {
            proveedor: configuracion.proveedor,
            aprobador: configuracion.aprobador,
            azar: configuracion.azar,
            confirmaciones,
            idempotencia,
            modo: configuracion.modo,
            cerrojo: Mutex::new(()),
        })
    }

    /// Un motor de solo lectura sobre el reloj del sistema.
    ///
    /// # Errors
    ///
    /// Solo si los valores por defecto dejarán de ser válidos, que no es el caso.
    pub fn solo_lectura(proveedor: Arc<dyn ProveedorEscrituras>) -> Result<Self, ErrorEscritura> {
        Self::nuevo(Configuracion::solo_lectura(proveedor))
    }

    /// El modo en el que está.
    #[must_use]
    pub fn modo(&self) -> Modo {
        self.modo
    }

    /// Cuántos tokens vivos hay.
    #[must_use]
    pub fn confirmaciones_pendientes(&self) -> usize {
        self.confirmaciones.pendientes()
    }

    /// La vista previa: enseña lo que pasaría y, si se puede, acuña el token.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura`] si los argumentos no valen o si una lectura falla.
    pub fn previsualizar(&self, peticion: &Peticion) -> Result<Value, ErrorEscritura> {
        peticion.validar()?;
        let identidad = self.identidad()?;
        let contexto = self.contexto(peticion, identidad)?;
        if contexto.get("allowed") != Some(&Value::Bool(true)) {
            return Ok(contexto);
        }
        let ligado = ligado(identidad, peticion, &contexto);
        let recibo = self
            .confirmaciones
            .emitir(peticion.clave_confirmacion(), &ligado)?;
        Ok(con_recibo(contexto, &recibo, identidad))
    }

    /// Ejecuta la petición con un token, con una clave de idempotencia nueva.
    ///
    /// # Errors
    ///
    /// Ver [`Self::ejecutar_con_clave`].
    pub fn ejecutar(&self, peticion: &Peticion, token: &str) -> Result<Value, ErrorEscritura> {
        let clave = clave_nueva(self.azar.as_ref())?;
        self.ejecutar_con_clave(peticion, token, &clave)
    }

    /// Ejecuta la petición con un token y una clave de idempotencia del transporte.
    ///
    /// La clave es lo que permite que un reintento del camino de abajo devuelva el resultado ya
    /// aplicado en vez de escribir otra vez. Si el transporte no tiene identificador de entrega,
    /// usa [`Self::ejecutar`] y el motor acuña uno.
    ///
    /// # Errors
    ///
    /// - [`ErrorEscritura::SoloLectura`] si el motor no escribe.
    /// - [`ErrorEscritura::Permiso`] si la vista previa repetida ya no lo permite (el token no se
    ///   gasta).
    /// - [`ErrorEscritura::AprobacionAusente`] o [`ErrorEscritura::AprobacionRechazada`] si no hay
    ///   aprobación humana (el token no se gasta).
    /// - [`ErrorEscritura::Idempotencia`] si la clave está en curso, reutilizada o envenenada.
    /// - [`ErrorEscritura::Confirmacion`] si el token no vale (se gasta siempre).
    /// - [`ErrorEscritura::Proveedor`] si el envío no salió.
    ///
    /// Un resultado **incierto** no es error: devuelve `outcome: "unknown"` con
    /// `do_not_retry: true`.
    pub fn ejecutar_con_clave(
        &self,
        peticion: &Peticion,
        token: &str,
        clave: &str,
    ) -> Result<Value, ErrorEscritura> {
        if self.modo == Modo::SoloLectura {
            return Err(ErrorEscritura::SoloLectura);
        }
        peticion.validar()?;
        let _cerrojo = self
            .cerrojo
            .lock()
            .expect("el cerrojo de escritura no se envenena");

        let identidad = self.identidad()?;
        let contexto = self.contexto(peticion, identidad)?;
        if contexto.get("allowed") != Some(&Value::Bool(true)) {
            let motivo = contexto
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("Moodle ya no permite esta acción");
            return Err(ErrorEscritura::Permiso(motivo.to_owned()));
        }
        let ligado = ligado(identidad, peticion, &contexto);
        let digesto = digesto_de(peticion.clave_confirmacion(), &ligado);

        match self.idempotencia.reservar(clave, &digesto)? {
            Turno::YaAplicado(resultado) => return Ok(resultado),
            Turno::Nuevo => {}
        }

        let solicitud = SolicitudAprobacion::nuevo(
            peticion.herramienta(),
            peticion.peticion_json(),
            contexto.clone(),
        );
        match self.aprobador.decidir(&solicitud) {
            Decision::Aprobada => {}
            Decision::Ausente => {
                self.idempotencia.liberar(clave);
                return Err(ErrorEscritura::AprobacionAusente);
            }
            Decision::Rechazada(motivo) => {
                self.idempotencia.liberar(clave);
                return Err(ErrorEscritura::AprobacionRechazada(motivo));
            }
        }

        if let Err(error) =
            self.confirmaciones
                .consumir(token, peticion.clave_confirmacion(), &ligado)
        {
            self.idempotencia.liberar(clave);
            return Err(error);
        }

        match self.escribir(peticion, &contexto, clave) {
            Ok(ResultadoEjecucion::Aplicado(resultado)) => {
                self.idempotencia.aplicar(clave, resultado.clone());
                Ok(resultado)
            }
            Ok(ResultadoEjecucion::Desconocido) => {
                self.idempotencia.desconocer(clave);
                Ok(acciones::resultado_desconocido(peticion.herramienta()))
            }
            Err(FalloEjecucion::NoEnviada(detalle)) => {
                self.idempotencia.liberar(clave);
                Err(ErrorEscritura::Proveedor(detalle))
            }
            Err(FalloEjecucion::Incierta(_detalle)) => {
                self.idempotencia.desconocer(clave);
                Ok(acciones::resultado_desconocido(peticion.herramienta()))
            }
        }
    }

    /// Retira un token pendiente. Devuelve si existía.
    pub fn revocar(&self, token: &str) -> bool {
        self.confirmaciones.revocar(token)
    }

    /// Retira todos los tokens: al cerrar sesión o al cambiar de cuenta.
    pub fn revocar_todo(&self) {
        self.confirmaciones.revocar_todo();
    }

    fn identidad(&self) -> Result<IdentidadSesion, ErrorEscritura> {
        self.proveedor
            .identidad()
            .map_err(|fallo| ErrorEscritura::Proveedor(fallo.detalle))
    }

    fn contexto(
        &self,
        peticion: &Peticion,
        identidad: IdentidadSesion,
    ) -> Result<Value, ErrorEscritura> {
        let proveedor = self.proveedor.as_ref();
        match peticion {
            Peticion::ActualizarFinalizacionManual {
                course_id,
                cmid,
                completada,
            } => acciones::finalizacion::previsualizar_actualizacion(
                proveedor,
                identidad,
                *course_id,
                *cmid,
                *completada,
            ),
            Peticion::MarcarCursoAutoFinalizado { course_id } => {
                acciones::finalizacion::previsualizar_curso(proveedor, identidad, *course_id)
            }
            Peticion::CrearEventoPersonal {
                nombre,
                inicio,
                descripcion,
                duracion,
                repeticiones,
            } => acciones::calendario::previsualizar_creacion(
                proveedor,
                identidad,
                &acciones::calendario::NuevoEvento {
                    nombre,
                    inicio: *inicio,
                    descripcion,
                    duracion: *duracion,
                    repeticiones: *repeticiones,
                },
            ),
            Peticion::BorrarEventoPersonal { evento_id, alcance } => {
                acciones::calendario::previsualizar_borrado(
                    proveedor, identidad, *evento_id, *alcance,
                )
            }
        }
    }

    fn escribir(
        &self,
        peticion: &Peticion,
        contexto: &Value,
        clave: &str,
    ) -> Result<ResultadoEjecucion, FalloEjecucion> {
        let proveedor = self.proveedor.as_ref();
        match peticion {
            Peticion::ActualizarFinalizacionManual {
                cmid, completada, ..
            } => acciones::finalizacion::ejecutar_actualizacion(proveedor, *cmid, *completada),
            Peticion::MarcarCursoAutoFinalizado { course_id } => {
                acciones::finalizacion::ejecutar_curso(proveedor, *course_id)
            }
            Peticion::CrearEventoPersonal {
                nombre,
                inicio,
                descripcion,
                duracion,
                repeticiones,
            } => acciones::calendario::ejecutar_creacion(
                proveedor,
                contexto,
                &acciones::calendario::NuevoEvento {
                    nombre,
                    inicio: *inicio,
                    descripcion,
                    duracion: *duracion,
                    repeticiones: *repeticiones,
                },
                clave,
            ),
            Peticion::BorrarEventoPersonal { evento_id, alcance } => {
                acciones::calendario::ejecutar_borrado(proveedor, *evento_id, *alcance, clave)
            }
        }
    }
}

fn ligado(identidad: IdentidadSesion, peticion: &Peticion, contexto: &Value) -> Value {
    json!({
        "authenticated_user_id": identidad.user_id,
        "generation": identidad.generacion,
        "parameters": {
            "request": peticion.peticion_json(),
            "context": contexto,
        },
    })
}

fn con_recibo(contexto: Value, recibo: &Recibo, identidad: IdentidadSesion) -> Value {
    let mut salida = match contexto {
        Value::Object(mapa) => mapa,
        otro => {
            let mut mapa = Map::new();
            mapa.insert("previous".to_owned(), otro);
            mapa
        }
    };
    salida.insert(
        "confirmation_token".to_owned(),
        Value::String(recibo.token().to_owned()),
    );
    salida.insert(
        "expires_in_seconds".to_owned(),
        Value::from(recibo.segundos()),
    );
    salida.insert("requires_confirmation".to_owned(), Value::Bool(true));
    salida.insert(
        "authenticated_user_id".to_owned(),
        Value::from(identidad.user_id),
    );
    Value::Object(salida)
}
