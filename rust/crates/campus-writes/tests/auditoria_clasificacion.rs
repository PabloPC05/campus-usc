//! Auditoría independiente de la clasificación de errores de escritura.
//!
//! `campus-writes::proveedor::traducir` no es público, así que aquí se comprueba por la puerta de
//! verdad: se envuelve un transporte que devuelve **cada** variante de `TransporteError` y se mira
//! qué clase sale. Las dos afirmaciones que importan:
//!
//! 1. **Un efecto ambiguo no se reintenta.** Si el envío pudo ocurrir, el motor contesta
//!    `outcome: unknown` con `do_not_retry: true` y no vuelve a escribir.
//! 2. **Un rechazo local no se disfraza de falta de sesión.** Lo que rechaza la política de
//!    destinos o la configuración del transporte no es `SinSesion`, porque reconectar no lo
//!    arregla, y desde luego no es incierto, porque la petición no llegó a existir.
//!
//! La prueba del producto cubre `ClaseFallo::Incierto` inyectado directamente en su proveedor
//! simulado; esta entra por el otro lado, por `TransporteError`, que es lo que el transporte HTTP
//! devuelve de verdad, y añade los dos casos que el producto no toca: `Http { 500 }` y
//! `DestinoNoPermitido`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use campus_auth::{Identidad, TransporteCampus, TransporteError};
use campus_writes::acciones::Peticion;
use campus_writes::aprobacion::AprobadorConcedido;
use campus_writes::error::ErrorEscritura;
use campus_writes::motor::{Configuracion, Motor};
use campus_writes::proveedor::{
    ClaseFallo, FalloProveedor, IdentidadSesion, ProveedorEscrituras, Simulado, SobreTransporte,
    simulado_del_crate,
};
use serde_json::{Value, json};

const EVENTO: &str = "Repaso ficticio de la auditoría";
const INICIO: i64 = 1_760_000_000;
const SIN_SESION: &str = "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.";

/// Un transporte que falla con la variante que se le diga. Sin red, sin estado, sin cuenta.
#[derive(Debug)]
struct TransporteQueFalla {
    error: TransporteError,
}

impl TransporteCampus for TransporteQueFalla {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Err(self.error.clone())
    }

    fn invocar(&self, _funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        Err(self.error.clone())
    }
}

/// La tabla de lo que tiene que salir, variante a variante.
fn tabla() -> Vec<(TransporteError, ClaseFallo, bool)> {
    vec![
        (TransporteError::SinSesion, ClaseFallo::SinSesion, false),
        (
            TransporteError::FuncionNoDisponible {
                funcion: "mod_assign_save_submission".to_owned(),
            },
            ClaseFallo::NoDisponible,
            false,
        ),
        (
            TransporteError::IdentidadInvalida,
            ClaseFallo::SinSesion,
            false,
        ),
        (
            TransporteError::Protocolo("el payload no tiene la forma esperada".to_owned()),
            ClaseFallo::Incierto,
            true,
        ),
        (
            TransporteError::DestinoNoPermitido,
            ClaseFallo::Rechazado,
            false,
        ),
        (
            TransporteError::CredencialRechazada,
            ClaseFallo::SinSesion,
            false,
        ),
        (
            TransporteError::SesionCaducada,
            ClaseFallo::SinSesion,
            false,
        ),
        (
            TransporteError::Http { estado: 401 },
            ClaseFallo::SinSesion,
            false,
        ),
        (
            TransporteError::Http { estado: 403 },
            ClaseFallo::SinSesion,
            false,
        ),
        (
            TransporteError::Http { estado: 500 },
            ClaseFallo::Incierto,
            true,
        ),
        (
            TransporteError::Http { estado: 404 },
            ClaseFallo::Incierto,
            true,
        ),
        (
            TransporteError::Http { estado: 502 },
            ClaseFallo::Incierto,
            true,
        ),
        (TransporteError::Red, ClaseFallo::Incierto, true),
        (
            TransporteError::RespuestaDemasiadoGrande,
            ClaseFallo::Incierto,
            true,
        ),
        (
            TransporteError::Configuracion("falta el token del webservice".to_owned()),
            ClaseFallo::Rechazado,
            false,
        ),
    ]
}

fn proveedor_que_falla(error: &TransporteError) -> SobreTransporte<TransporteQueFalla> {
    SobreTransporte::nuevo(TransporteQueFalla {
        error: error.clone(),
    })
}

#[test]
fn cada_variante_del_transporte_sale_con_su_clase_y_solo_lo_incierto_pudo_aplicarse() {
    let mut inciertas: Vec<String> = Vec::new();
    for (error, clase_esperada, pudo_aplicarse) in tabla() {
        let proveedor = proveedor_que_falla(&error);
        let etiqueta = format!("{error:?}");
        for (via, fallo) in [
            (
                "leer",
                proveedor.leer("core_course_get_courses", &json!({})),
            ),
            (
                "escribir",
                proveedor.escribir("mod_assign_submit_for_grading", &json!({})),
            ),
            ("identidad", proveedor.identidad().map(|_| Value::Null)),
        ] {
            let fallo: FalloProveedor = fallo.err().unwrap_or_else(|| {
                panic!("{etiqueta}: {via} contestó bien con un transporte que falla")
            });
            assert_eq!(
                fallo.clase, clase_esperada,
                "{etiqueta} por {via}: clase equivocada"
            );
            assert_eq!(
                fallo.clase.pudo_aplicarse(),
                pudo_aplicarse,
                "{etiqueta} por {via}: «pudo aplicarse» no cuadra"
            );
            assert!(
                !fallo.detalle.is_empty(),
                "{etiqueta} por {via}: el detalle está vacío"
            );
        }
        if clase_esperada == ClaseFallo::Incierto {
            inciertas.push(etiqueta);
        }
    }
    // Ni una más ni una menos: la lista es el contrato.
    assert_eq!(
        inciertas.len(),
        6,
        "hay {} variantes que se declaran inciertas: {inciertas:?}",
        inciertas.len()
    );
}

#[test]
fn un_rechazo_local_no_se_disfraza_de_falta_de_sesion() {
    // `DestinoNoPermitido` y `Configuracion` rechazan **antes** de construir la petición.
    for error in [
        TransporteError::DestinoNoPermitido,
        TransporteError::Configuracion("falta el token del webservice".to_owned()),
    ] {
        let proveedor = proveedor_que_falla(&error);
        let fallo = proveedor
            .escribir("mod_assign_submit_for_grading", &json!({}))
            .expect_err("un rechazo local no es un éxito");
        assert_eq!(fallo.clase, ClaseFallo::Rechazado, "{error:?}");
        assert_ne!(
            fallo.clase,
            ClaseFallo::SinSesion,
            "{error:?}: reconectar no arregla un rechazo local"
        );
        assert_ne!(
            fallo.clase,
            ClaseFallo::Incierto,
            "{error:?}: la petición no llegó a existir"
        );
    }
    // Y el rechazo de la política de destinos no repite la URL: puede llevar un token.
    let fallo = proveedor_que_falla(&TransporteError::DestinoNoPermitido)
        .escribir("mod_assign_submit_for_grading", &json!({}))
        .expect_err("rechazado");
    assert!(
        !fallo.detalle.contains("http") && !fallo.detalle.contains("wstoken"),
        "el rechazo repite la URL: {}",
        fallo.detalle
    );
}

#[test]
fn la_falta_de_sesion_sale_con_el_texto_del_oraculo() {
    for error in [
        TransporteError::SinSesion,
        TransporteError::CredencialRechazada,
        TransporteError::SesionCaducada,
        TransporteError::Http { estado: 401 },
        TransporteError::Http { estado: 403 },
    ] {
        let fallo = proveedor_que_falla(&error)
            .escribir("mod_assign_submit_for_grading", &json!({}))
            .expect_err("sin sesión no se escribe");
        assert_eq!(
            fallo.clase,
            ClaseFallo::SinSesion,
            "{error:?} tiene que ser falta de sesión"
        );
        assert!(
            fallo.detalle.contains("sesión") || fallo.detalle.contains("credencial"),
            "{error:?}: el detalle no habla de la sesión: {}",
            fallo.detalle
        );
        // Y el texto de `SinSesion` es exactamente el del oráculo, letra a letra.
        if matches!(error, TransporteError::SinSesion) {
            assert_eq!(fallo.detalle, SIN_SESION);
        }
    }
}

/// Un proveedor que lee del Campus simulado pero escribe a través del transporte que falla.
///
/// Así el motor recorre su camino entero —identidad, vista previa repetida, aprobación, token,
/// clave de idempotencia— y la escritura pasa por `traducir`, que es lo que se está auditando.
struct Puente {
    base: Simulado,
    error: TransporteError,
    intentos: AtomicUsize,
}

impl std::fmt::Debug for Puente {
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formato
            .debug_struct("Puente")
            .field("error", &self.error)
            .field("intentos", &self.intentos)
            .finish_non_exhaustive()
    }
}

impl ProveedorEscrituras for Puente {
    fn identidad(&self) -> Result<IdentidadSesion, FalloProveedor> {
        self.base.identidad()
    }

    fn leer(&self, funcion: &str, argumentos: &Value) -> Result<Value, FalloProveedor> {
        self.base.leer(funcion, argumentos)
    }

    fn escribir(&self, funcion: &str, argumentos: &Value) -> Result<Value, FalloProveedor> {
        self.intentos.fetch_add(1, Ordering::SeqCst);
        proveedor_que_falla(&self.error).escribir(funcion, argumentos)
    }
}

fn montaje(error: TransporteError) -> (Motor, Arc<Puente>) {
    let puente = Arc::new(Puente {
        base: simulado_del_crate(),
        error,
        intentos: AtomicUsize::new(0),
    });
    let configuracion =
        Configuracion::con_aprobacion(puente.clone(), Arc::new(AprobadorConcedido::nuevo()));
    let motor = Motor::nuevo(configuracion).expect("el motor se monta");
    (motor, puente)
}

fn crear_evento() -> Peticion {
    Peticion::CrearEventoPersonal {
        nombre: EVENTO.to_owned(),
        inicio: INICIO,
        descripcion: String::new(),
        duracion: 0,
        repeticiones: 0,
    }
}

fn token_de(contexto: &Value) -> String {
    contexto["confirmation_token"]
        .as_str()
        .expect("la vista previa permitida trae token")
        .to_owned()
}

#[test]
fn una_respuesta_incierta_del_transporte_deja_la_clave_envenenada_y_no_reintenta() {
    // `Http { 500 }` es el caso típico de «se envió y no sé qué pasó». El motor tiene que decir
    // «no lo sé», no reintentar, y no dejar que la misma clave vuelva a enviar.
    let (motor, puente) = montaje(TransporteError::Http { estado: 500 });
    let previa = motor
        .previsualizar(&crear_evento())
        .expect("la vista previa");
    let token = token_de(&previa);

    let resultado = motor
        .ejecutar_con_clave(&crear_evento(), &token, "auditoria-500")
        .expect("un resultado incierto no es un error: hay que poder contarlo al usuario");
    assert_eq!(resultado["outcome"], "unknown");
    assert_eq!(resultado["do_not_retry"], true);
    assert_eq!(resultado["request_may_have_been_sent"], true);
    assert_eq!(
        puente.intentos.load(Ordering::SeqCst),
        1,
        "se escribió más de una vez"
    );

    // Otra vista previa, misma clave: la clave está envenenada y no se vuelve a escribir.
    let previa = motor
        .previsualizar(&crear_evento())
        .expect("la vista previa");
    let otro_token = token_de(&previa);
    let error = motor
        .ejecutar_con_clave(&crear_evento(), &otro_token, "auditoria-500")
        .unwrap_err();
    assert!(
        matches!(error, ErrorEscritura::Idempotencia(_)),
        "la clave no se envenenó: {error:?}"
    );
    assert_eq!(
        puente.intentos.load(Ordering::SeqCst),
        1,
        "un efecto ambiguo se reintentó"
    );
}

#[test]
fn un_rechazo_local_del_transporte_no_envenena_la_clave_y_se_puede_reintentar() {
    // `DestinoNoPermitido` es «no se envió nada»: nada salió, así que reintentar es legítimo.
    // Si el motor lo tratara como incierto, la clave quedaría envenenada sin motivo; si lo
    // tratara como falta de sesión, mandaría al usuario a hacer `login` por un error de política.
    let (motor, puente) = montaje(TransporteError::DestinoNoPermitido);
    let previa = motor
        .previsualizar(&crear_evento())
        .expect("la vista previa");
    let token = token_de(&previa);

    let error = motor
        .ejecutar_con_clave(&crear_evento(), &token, "auditoria-politica")
        .unwrap_err();
    match error {
        ErrorEscritura::Proveedor(detalle) => {
            assert!(
                detalle.contains("no se envió nada"),
                "el rechazo no dice que no salió nada: {detalle}"
            );
        }
        otro => panic!("un rechazo local salió como {otro:?}"),
    }
    assert_eq!(puente.intentos.load(Ordering::SeqCst), 1);

    // La clave no está envenenada: con un token nuevo se vuelve a intentar y se escribe otra vez.
    let previa = motor
        .previsualizar(&crear_evento())
        .expect("la vista previa");
    let otro_token = token_de(&previa);
    let _ = motor.ejecutar_con_clave(&crear_evento(), &otro_token, "auditoria-politica");
    assert_eq!(
        puente.intentos.load(Ordering::SeqCst),
        2,
        "un rechazo local no puede envenenar la clave"
    );
}

#[test]
fn un_fallo_de_red_se_trata_como_incierto_y_no_como_falta_de_sesion() {
    // `Red` es lo contrario de `SinSesion`: el usuario no tiene que volver a hacer `login`, tiene
    // que mirar si la escritura llegó. Si el motor lo confundiera, el mensaje sería el de sesión
    // y la clave quedaría limpia para reintentar un efecto que pudo ocurrir.
    let (motor, puente) = montaje(TransporteError::Red);
    let previa = motor
        .previsualizar(&crear_evento())
        .expect("la vista previa");
    let token = token_de(&previa);
    let resultado = motor
        .ejecutar_con_clave(&crear_evento(), &token, "auditoria-red")
        .expect("incierto no es error");
    assert_eq!(resultado["outcome"], "unknown");
    assert_eq!(resultado["do_not_retry"], true);
    assert!(
        !resultado.to_string().contains("mcp-usc login"),
        "un fallo de red no puede mandar al usuario a hacer login: {resultado}"
    );
    assert_eq!(puente.intentos.load(Ordering::SeqCst), 1);
}
