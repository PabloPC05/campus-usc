//! El llavero del sistema de verdad, con un backend de mentira inyectado.
//!
//! `keyring` guarda su constructor de credenciales en un estático del proceso, así que lo primero
//! que hace cada prueba de este fichero es instalar uno de mentira: a partir de ahí ninguna entrada
//! puede llegar al llavero de la persona. Como las credenciales de mentira también viven en el
//! proceso, las pruebas se turnan con un cerrojo: un error inyectado no puede acabar en la llamada
//! de otra.
//!
//! El almacén de mentira que trae el crate no sirve tal cual para estas pruebas: guarda el valor
//! **dentro de la entrada**, y `LlaveroSistema` crea una entrada nueva en cada llamada, así que un
//! escribir→leer se quedaría en «no hay nada». Lo que se instala aquí reparte credenciales sobre un
//! mapa del proceso y, para los errores, se apoya en el `MockCredential` del crate:
//! `MockCredential::set_error` funciona como lo documenta `keyring`, y es lo que se usa para
//! comprobar que `NoStorageAccess` llega como «no disponible» y no como fallo.
//!
//! Lo que se guarda es una cadena inventada. Ni red, ni llavero real, ni credencial de nadie.

mod comun;

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock, PoisonError};

use campus_auth::almacen::{
    Almacen, CLAVE_SESION, Llavero, LlaveroError, Origen, Politica, VARIABLE_LLAVERO,
    pide_sin_llavero, politica_desde, politica_desde_entorno,
};
use campus_auth::llavero::{Backend, LlaveroSistema};
#[cfg(unix)]
use campus_auth::permisos::{MODO_ARCHIVO, MODO_DIRECTORIO};
use campus_auth::permisos::{es_privado, modo_de, preparar_directorio, proteger_archivo};
use comun::{carpeta, reloj_generico, sin_credencial_de_entorno};
use keyring::credential::{Credential, CredentialApi, CredentialBuilderApi, CredentialPersistence};
use keyring::mock::MockCredential;

/// La sesión de mentira que usan estas pruebas. No es de nadie.
const SINTETICA: &str = "sesion-sintetica-de-prueba";

/// El servicio inventado con el que se prueba el llavero.
const SERVICIO: &str = "mcp-usc-de-prueba";

/// El turno de las pruebas de este fichero: de una en una, por el almacén compartido.
static TURNO: Mutex<()> = Mutex::new(());

/// Lo que el almacén de mentira recuerda entre entradas: `(servicio, nombre)` → valor.
static VALORES: Mutex<BTreeMap<(String, String), String>> = Mutex::new(BTreeMap::new());

/// Instala el almacén de mentira —una sola vez por proceso— y espera el turno de esta prueba.
fn almacen_de_mentira() -> MutexGuard<'static, ()> {
    static UNA_VEZ: Once = Once::new();
    UNA_VEZ.call_once(|| {
        keyring::set_default_credential_builder(Box::new(ConstructorConMemoria));
    });
    TURNO.lock().unwrap_or_else(PoisonError::into_inner)
}

/// El valor de la sonda: el `MockCredential` del crate, compartido, para inyectar errores.
fn sonda() -> &'static Arc<MockCredential> {
    static SONDA: OnceLock<Arc<MockCredential>> = OnceLock::new();
    SONDA.get_or_init(|| Arc::new(MockCredential::default()))
}

/// Los valores guardados ahora mismo.
fn valores() -> MutexGuard<'static, BTreeMap<(String, String), String>> {
    VALORES.lock().unwrap_or_else(PoisonError::into_inner)
}

// --- el backend de mentira que usan estas pruebas ------------------------------------------------

/// El constructor que reparte credenciales con memoria y sin disco.
struct ConstructorConMemoria;

impl CredentialBuilderApi for ConstructorConMemoria {
    fn build(
        &self,
        _objetivo: Option<&str>,
        servicio: &str,
        nombre: &str,
    ) -> keyring::Result<Box<Credential>> {
        Ok(Box::new(CredencialDeMentira {
            servicio: servicio.to_owned(),
            nombre: nombre.to_owned(),
            sonda: Arc::clone(sonda()),
        }))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    /// Lo mismo que dice el almacén de mentira del crate: el valor no sale del proceso.
    fn persistence(&self) -> CredentialPersistence {
        CredentialPersistence::EntryOnly
    }
}

/// Una credencial de mentira con memoria: el mapa del proceso más la sonda de errores.
struct CredencialDeMentira {
    servicio: String,
    nombre: String,
    sonda: Arc<MockCredential>,
}

impl CredencialDeMentira {
    fn clave(&self) -> (String, String) {
        (self.servicio.clone(), self.nombre.clone())
    }

    /// Toma el error inyectado, si lo hay, como haría la siguiente llamada del mock del crate.
    fn error_inyectado(&self) -> Option<keyring::Error> {
        let interno = self
            .sonda
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        interno.borrow_mut().error.take()
    }
}

impl CredentialApi for CredencialDeMentira {
    fn set_secret(&self, secreto: &[u8]) -> keyring::Result<()> {
        if let Some(error) = self.error_inyectado() {
            return Err(error);
        }
        let Ok(texto) = String::from_utf8(secreto.to_vec()) else {
            return Err(keyring::Error::BadEncoding(secreto.to_vec()));
        };
        valores().insert(self.clave(), texto);
        Ok(())
    }

    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        if let Some(error) = self.error_inyectado() {
            return Err(error);
        }
        valores()
            .get(&self.clave())
            .map(|valor| valor.clone().into_bytes())
            .ok_or(keyring::Error::NoEntry)
    }

    fn delete_credential(&self) -> keyring::Result<()> {
        if let Some(error) = self.error_inyectado() {
            return Err(error);
        }
        if valores().remove(&self.clave()).is_some() {
            Ok(())
        } else {
            Err(keyring::Error::NoEntry)
        }
    }

    /// La sonda, para que `MockCredential::set_error` siga funcionando como lo documenta la crate.
    fn as_any(&self) -> &dyn Any {
        &*self.sonda
    }
}

// --- el llavero, de verdad, contra el backend de mentira ---------------------------------------

#[test]
fn escribir_leer_y_borrar_dan_la_vuelta_completa() {
    let _turno = almacen_de_mentira();
    let llavero = LlaveroSistema::nuevo();

    llavero.escribir(SERVICIO, CLAVE_SESION, SINTETICA).unwrap();
    assert_eq!(
        llavero.leer(SERVICIO, CLAVE_SESION).unwrap().as_deref(),
        Some(SINTETICA)
    );

    // Escribir otra vez sustituye; no deja dos valores.
    llavero
        .escribir(SERVICIO, CLAVE_SESION, "otra-sesion-sintetica")
        .unwrap();
    assert_eq!(
        llavero.leer(SERVICIO, CLAVE_SESION).unwrap().as_deref(),
        Some("otra-sesion-sintetica")
    );

    llavero.borrar(SERVICIO, CLAVE_SESION).unwrap();
    assert_eq!(llavero.leer(SERVICIO, CLAVE_SESION).unwrap(), None);
}

#[test]
fn leer_lo_que_no_esta_no_es_un_fallo() {
    let _turno = almacen_de_mentira();

    let leido = LlaveroSistema::nuevo().leer(SERVICIO, "no-existe").unwrap();

    assert_eq!(leido, None, "no tener credencial es no haber entrado nunca");
}

#[test]
fn borrar_lo_que_no_esta_no_es_un_fallo() {
    let _turno = almacen_de_mentira();
    let llavero = LlaveroSistema::nuevo();

    llavero.borrar(SERVICIO, "no-existe").unwrap();
    llavero.borrar(SERVICIO, "no-existe").unwrap();
}

#[test]
fn sin_acceso_al_almacen_se_dice_no_disponible_y_no_fallo() {
    let _turno = almacen_de_mentira();
    let llavero = LlaveroSistema::nuevo();

    sonda().set_error(cerrado_con_llave());
    let error = llavero.leer(SERVICIO, CLAVE_SESION).unwrap_err();
    assert!(
        matches!(error, LlaveroError::NoDisponible { .. }),
        "un llavero bloqueado tiene que llegar como «no disponible»: {error:?}"
    );
    assert!(
        !error.to_string().contains("cerrado"),
        "el mensaje de keyring no se filtra al usuario: {error}"
    );

    sonda().set_error(cerrado_con_llave());
    assert!(matches!(
        llavero.escribir(SERVICIO, CLAVE_SESION, SINTETICA),
        Err(LlaveroError::NoDisponible { .. })
    ));

    sonda().set_error(cerrado_con_llave());
    assert!(matches!(
        llavero.borrar(SERVICIO, CLAVE_SESION),
        Err(LlaveroError::NoDisponible { .. })
    ));
}

#[test]
fn cualquier_otro_error_del_llavero_es_un_fallo_sin_detalles() {
    let _turno = almacen_de_mentira();
    let llavero = LlaveroSistema::nuevo();

    sonda().set_error(keyring::Error::PlatformFailure(Box::new(
        std::io::Error::other("el disco dijo que no"),
    )));
    let error = llavero.leer(SERVICIO, CLAVE_SESION).unwrap_err();

    assert_eq!(error, LlaveroError::Fallo);
    assert!(
        !error.to_string().contains("disco"),
        "un fallo del almacén se cuenta sin el error de la crate: {error}"
    );
    assert!(!error.to_string().contains(SINTETICA));
}

#[test]
fn tras_un_error_el_llavero_vuelve_a_funcionar() {
    let _turno = almacen_de_mentira();
    let llavero = LlaveroSistema::nuevo();

    sonda().set_error(cerrado_con_llave());
    assert!(llavero.leer(SERVICIO, CLAVE_SESION).is_err());

    llavero.escribir(SERVICIO, CLAVE_SESION, SINTETICA).unwrap();
    assert_eq!(
        llavero.leer(SERVICIO, CLAVE_SESION).unwrap().as_deref(),
        Some(SINTETICA),
        "el error inyectado se consume una vez, como en el mock del crate"
    );
}

#[test]
fn la_plataforma_es_la_del_backend_de_este_sistema() {
    let _turno = almacen_de_mentira();
    let llavero = LlaveroSistema::nuevo();

    assert_eq!(llavero.backend(), Backend::de_sistema());
    assert_eq!(llavero.plataforma(), Backend::de_sistema().nombre());
    assert_ne!(llavero.plataforma(), "", "toda plataforma tiene nombre");
}

#[test]
fn cada_backend_tiene_su_clave_estable_y_su_nombre() {
    let esperado = [
        (Backend::Keychain, "keychain", "Keychain (macOS)"),
        (
            Backend::AdministradorDeCredenciales,
            "credential_manager",
            "Administrador de credenciales (Windows)",
        ),
        (
            Backend::SecretService,
            "secret_service",
            "Secret Service / KWallet (Linux)",
        ),
        (Backend::Keyutils, "keyutils", "keyutils (Linux)"),
        (Backend::AlmacenDeMentira, "mock", "almacén de mentira"),
        (Backend::Desconocido, "unknown", "llavero del sistema"),
    ];

    for (backend, clave, nombre) in esperado {
        assert_eq!(backend.clave(), clave);
        assert_eq!(backend.nombre(), nombre);
    }
}

#[test]
fn la_sonda_ve_el_almacen_de_mentira_que_se_inyectó() {
    let _turno = almacen_de_mentira();

    // La prueba de que el almacén es de mentira tiene que vivir donde el constructor por defecto
    // es de mentira: si la sonda no lo viera, no serviría para detectar una caída silenciosa.
    assert_eq!(
        LlaveroSistema::backend_compilado(),
        Backend::AlmacenDeMentira
    );
    assert!(LlaveroSistema::es_de_mentira());
}

#[test]
fn cuando_el_almacen_es_el_de_mentira_el_mensaje_lo_dice() {
    let _turno = almacen_de_mentira();
    let llavero = LlaveroSistema::nuevo();

    sonda().set_error(cerrado_con_llave());
    let error = llavero.leer(SERVICIO, CLAVE_SESION).unwrap_err();

    match error {
        LlaveroError::NoDisponible { plataforma, motivo } => {
            assert_eq!(
                plataforma,
                Backend::AlmacenDeMentira.nombre(),
                "con el almacén de mentira no se nombra un llavero del sistema que no existe"
            );
            assert!(
                motivo.contains("sin backend de llavero"),
                "el motivo tiene que decir que la compilación no trae backend: {motivo}"
            );
            assert!(
                motivo.contains("no se guarda nada"),
                "y que ahí no se guarda nada, para que nadie busque un llavero que desbloquear: {motivo}"
            );
            assert!(
                !motivo.contains("desbloquea"),
                "mandar a desbloquear un llavero inexistente sería peor que no decir nada: {motivo}"
            );
        }
        LlaveroError::Fallo => panic!("tenía que ser «no disponible» y fue un fallo del almacén"),
    }

    let texto = error.to_string();
    assert!(
        !texto.contains(Backend::de_sistema().nombre()),
        "el mensaje no finge el llavero de esta plataforma: {texto}"
    );
}

// --- la política ---------------------------------------------------------------------------------

#[test]
fn por_defecto_la_politica_es_el_llavero_o_nada() {
    assert_eq!(politica_desde(None), Politica::SoloLlavero);
    assert_eq!(politica_desde(Some("required")), Politica::SoloLlavero);
    assert_eq!(politica_desde(Some("Obligatorio")), Politica::SoloLlavero);
}

#[test]
fn un_valor_que_no_se_entiende_deja_la_politica_estricta() {
    for valor in ["", "  ", "si", "true", "opcional!", "archivo privado", "?"] {
        assert_eq!(
            politica_desde(Some(valor)),
            Politica::SoloLlavero,
            "«{valor}» no es una forma conocida de pedir el archivo: se falla cerrado"
        );
    }
}

#[test]
fn solo_lo_que_lo_pide_explicitamente_cae_al_archivo() {
    for valor in [
        "optional",
        "optional ",
        "  OpTiOnAl  ",
        "opcional",
        "file",
        "archivo",
        "false",
        "FALSE",
        "0",
    ] {
        assert_eq!(
            politica_desde(Some(valor)),
            Politica::Consistente,
            "«{valor}» dice explícitamente que se puede usar el archivo"
        );
    }
}

#[test]
fn pedir_ningun_llavero_apaga_el_del_sistema_y_deja_el_archivo() {
    for valor in ["ninguno", "none", "  Ninguno  ", "NONE"] {
        assert!(
            pide_sin_llavero(Some(valor)),
            "«{valor}» apaga el llavero del sistema"
        );
        assert_eq!(
            politica_desde(Some(valor)),
            Politica::Consistente,
            "«{valor}» deja el archivo privado, que es lo único que queda"
        );
    }
    for valor in [
        None,
        Some("required"),
        Some("optional"),
        Some("?"),
        Some(""),
    ] {
        assert!(
            !pide_sin_llavero(valor),
            "solo las formas explícitas apagan el llavero del sistema: {valor:?}"
        );
    }
}

#[test]
fn la_politica_del_entorno_lee_la_variable_y_delega() {
    let valor = std::env::var(VARIABLE_LLAVERO).ok();

    assert_eq!(politica_desde_entorno(), politica_desde(valor.as_deref()));
}

// --- el almacén enchufado al llavero del sistema -------------------------------------------------

#[test]
fn con_la_politica_de_serie_se_guarda_en_el_llavero_y_no_en_el_archivo() {
    let _turno = almacen_de_mentira();
    sin_credencial_de_entorno();
    let casa = carpeta("llavero-del-sistema");
    let archivo = casa.join("credenciales.json");
    let almacen = Almacen::nuevo(
        Arc::new(LlaveroSistema::nuevo()),
        Politica::SoloLlavero,
        Some(archivo.clone()),
        reloj_generico(),
    );

    almacen.guardar(CLAVE_SESION, SINTETICA).unwrap();

    assert_eq!(
        almacen
            .leer(CLAVE_SESION)
            .unwrap()
            .expect("hay sesión")
            .exponer(),
        SINTETICA
    );
    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Llavero);
    assert!(
        !archivo.exists(),
        "la política de serie no escribe la sesión en un archivo en claro"
    );

    almacen.borrar(CLAVE_SESION).unwrap();
    assert_eq!(almacen.leer(CLAVE_SESION).unwrap(), None);
}

// --- los permisos, en Unix ----------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn en_unix_la_carpeta_es_0700_y_el_archivo_0600() {
    use std::os::unix::fs::PermissionsExt as _;

    let casa = carpeta("permisos");
    preparar_directorio(&casa).expect("la carpeta se puede preparar");

    assert_eq!(
        modo_de(&casa)
            .expect("hay modo")
            .expect("en Unix siempre hay modo"),
        MODO_DIRECTORIO
    );
    assert!(es_privado(&casa).expect("se puede consultar"));

    let archivo = casa.join("credenciales.json");
    std::fs::write(&archivo, "{}").expect("se puede escribir el archivo");
    proteger_archivo(&archivo).expect("el archivo se puede proteger");

    assert_eq!(modo_de(&archivo).expect("hay modo"), Some(MODO_ARCHIVO));
    assert!(es_privado(&archivo).expect("se puede consultar"));

    // Un archivo que el grupo y los demás pueden leer no es privado, y hay que verlo.
    std::fs::set_permissions(&archivo, std::fs::Permissions::from_mode(0o644))
        .expect("se puede aflojar el modo");

    assert!(
        !es_privado(&archivo).expect("se puede consultar"),
        "0644 deja leer a otros: no es privado"
    );
}

// --- los permisos, en Windows -------------------------------------------------------------------

/// La rama de Windows, ejercida de verdad: `icacls` cierra la herencia y el modo POSIX no existe.
///
/// Aquí no hay bits que leer, así que lo que se comprueba es lo que sí se puede prometer: que
/// `preparar_directorio` y `proteger_archivo` cierran la herencia de la carpeta temporal sin
/// fallar, que `es_privado` deja de ver grupos amplios, y que `modo_de` dice que no hay número.
#[cfg(windows)]
#[test]
fn en_windows_se_cierra_la_herencia_y_el_modo_no_existe() {
    let casa = carpeta("permisos-windows");

    preparar_directorio(&casa).expect("la carpeta se puede preparar");
    assert_eq!(
        modo_de(&casa).expect("se puede consultar"),
        None,
        "Windows no tiene bits POSIX: no hay modo que devolver, y eso no es un error"
    );
    assert!(
        es_privado(&casa).expect("se puede consultar"),
        "tras cerrar la herencia la carpeta no debe nombrar grupos amplios"
    );

    let archivo = casa.join("credenciales.json");
    std::fs::write(&archivo, "{}").expect("se puede escribir el archivo");
    proteger_archivo(&archivo).expect("el archivo se puede proteger");

    assert_eq!(modo_de(&archivo).expect("se puede consultar"), None);
    assert!(es_privado(&archivo).expect("se puede consultar"));
    assert!(
        std::fs::metadata(&archivo)
            .expect("el archivo sigue ahí")
            .is_file(),
        "cerrar la herencia no puede tocar el contenido"
    );
}

/// Una ruta que no está se cuenta como error del sistema de archivos, nunca como pánico.
///
/// Las cuatro funciones devuelven `Err` con el error del sistema de archivos, el mismo que dan las
/// de Unix, y ninguna se cae.
#[cfg(windows)]
#[test]
fn si_la_ruta_no_esta_el_error_es_un_io_error_y_no_un_panico() {
    let casa = carpeta("permisos-windows-sin-ruta");
    let fantasma = casa.join("no-existe").join("tampoco.json");

    let error = proteger_archivo(&fantasma).expect_err("una ruta que no existe no se protege");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);

    let error = preparar_directorio(&fantasma).expect_err("ni se prepara como carpeta");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);

    let error = es_privado(&fantasma).expect_err("ni se puede decir si es privada");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);

    let error = modo_de(&fantasma).expect_err("ni hay modo que mirar");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

/// Un `icacls` que sale con error se convierte en `io::Error`, nunca en un pánico.
///
/// No hay manera de forzar un `icacls` fallido sin romper la ACL de la máquina, así que se le pone
/// delante lo único que sí se puede: el archivo abierto con la compartición mínima, que deja a
/// `icacls` sin permiso para cambiar la ACL. Se comprueba lo que vale en los dos desenlaces —si
/// falla, el fallo es un `io::Error` con mensaje; si esta máquina aun así lo consigue, la ruta
/// sigue siendo consultable— y, sobre todo, que la función no se cae en ninguno de los dos.
#[cfg(windows)]
#[test]
fn un_icacls_que_falla_es_un_io_error_y_no_un_panico() {
    use std::os::windows::fs::OpenOptionsExt as _;

    /// `FILE_SHARE_READ`: deja leer los atributos —lo que hace `fs::metadata`— y no cambiar la ACL.
    const SOLO_LECTURA_COMPARTIDA: u32 = 0x1;

    let casa = carpeta("permisos-windows-bloqueado");
    let archivo = casa.join("bloqueado.json");
    std::fs::write(&archivo, "{}").expect("se puede escribir el archivo");
    let cerrado = std::fs::OpenOptions::new()
        .write(true)
        .share_mode(SOLO_LECTURA_COMPARTIDA)
        .open(&archivo)
        .expect("se puede abrir con la compartición mínima");

    let resultado = std::panic::catch_unwind(|| proteger_archivo(&archivo));
    drop(cerrado);

    match resultado {
        Ok(Err(error)) => assert!(
            error.to_string().contains("icacls") || error.kind() != std::io::ErrorKind::Other,
            "un fallo del almacén se cuenta como error del sistema: {error}"
        ),
        Ok(Ok(())) => assert!(
            es_privado(&archivo).expect("la ruta sigue siendo consultable"),
            "si `icacls` pudo cambiar la ACL, la ruta queda cerrada"
        ),
        Err(acontecimiento) => {
            panic!("un fallo de `icacls` no puede ser un pánico: {acontecimiento:?}")
        }
    }
}

/// Un fallo de «no hay acceso al almacén», como el que da un llavero bloqueado.
fn cerrado_con_llave() -> keyring::Error {
    keyring::Error::NoStorageAccess(Box::new(std::io::Error::other("cerrado con llave")))
}
