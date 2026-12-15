//! El acceso oficial interactivo, con dobles: sin red, sin navegador y sin llavero del sistema.
//!
//! Las cuatro piezas que tocarían el mundo real —abrir la ventana, recoger la sesión del perfil
//! dedicado, validarla contra el sitio y esperar— están inyectadas y son de mentira. La cuenta, la
//! cookie y el `sesskey` son cadenas inventadas: ninguna prueba habla con la USC, ni abre un
//! navegador, ni lee un perfil, ni usa una credencial que no se haya escrito aquí.

mod comun;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use campus_auth::almacen::{
    Almacen, CLAVE_SESION, Llavero, LlaveroMemoria, Politica, ruta_cerrojo,
};
use campus_auth::cerrojo::Cerrojo;
use campus_auth::flujo::{
    AbrirOficial, AccesoInteractivo, Apertura, Espera, EsperaNula, MOTIVO_CUENTA_DISTINTA,
    MOTIVO_SIN_MECANISMO, MOTIVO_TIEMPO_AGOTADO, Mecanismo, ProveedorBloqueado, RecogerSesion,
    ValidarSesion,
};
use campus_auth::generacion::Generaciones;
use campus_auth::reloj::{Reloj, RelojFijo};
use campus_auth::sesion::{
    Ambito, CLAVE_SESKEY, Consentimiento, Cuenta, Disponibilidad, ErrorAcceso, ErrorSesion, Estado,
    FlujoOficial, Gestor, MOTIVO_ESTADO_OCUPADO, Metodo, NOMBRE_METADATOS, Peticion,
    SesionObtenida,
};
use comun::{carpeta, cuenta_sintetica, reloj, sin_credencial_de_entorno};

/// La cookie inventada de estas pruebas.
const SINTETICA: &str = "sesion-sintetica-de-prueba";

/// El `sesskey` inventado de estas pruebas.
const SESSKEY: &str = "sesskey-sintetico-de-prueba";

/// La cuenta que no es la esperada: no existe en la USC.
const AJENA: i64 = 9999;

/// Un equipo que puede abrir la ventana oficial, y cuenta cuántas veces se le pide.
struct AbrirFalso {
    disponible: bool,
    motivo: String,
    aperturas: AtomicUsize,
}

impl AbrirFalso {
    fn si() -> Self {
        Self {
            disponible: true,
            motivo: String::new(),
            aperturas: AtomicUsize::new(0),
        }
    }

    fn no(motivo: &str) -> Self {
        Self {
            disponible: false,
            motivo: motivo.to_owned(),
            aperturas: AtomicUsize::new(0),
        }
    }

    fn aperturas(&self) -> usize {
        self.aperturas.load(Ordering::SeqCst)
    }
}

impl AbrirOficial for AbrirFalso {
    fn disponibilidad(&self) -> Disponibilidad {
        if self.disponible {
            Disponibilidad::si()
        } else {
            Disponibilidad::no_con(&self.motivo, "hay sesión gráfica, pero no se puede abrir")
        }
    }

    fn abrir(&self, _peticion: &Peticion) -> Result<Apertura, ErrorAcceso> {
        self.aperturas.fetch_add(1, Ordering::SeqCst);
        Ok(Apertura {
            intento: "intento-sintetico".to_owned(),
            // Una ruta que no existe y no se crea: el perfil es de mentira, como todo lo demás.
            perfil: PathBuf::from("perfil-dedicado-sintetico"),
            url: "https://campus.example.invalid/login/index.php".to_owned(),
            abierta_en: 1_765_000_000.0,
        })
    }
}

/// Un paso del guion de recogidas.
#[derive(Clone)]
enum Paso {
    /// Todavía no hay sesión.
    Nada,
    /// Aparece esta sesión.
    Sesion {
        secreto: String,
        cuenta: Cuenta,
        sesskey: Option<String>,
        expira_en: Option<f64>,
    },
    /// El intento se acaba por su cuenta, con este motivo.
    Cancela(String),
}

impl Paso {
    /// Una sesión de la cuenta sintética, con su `sesskey`, sin vencimiento.
    fn completa() -> Self {
        Self::Sesion {
            secreto: SINTETICA.to_owned(),
            cuenta: cuenta_sintetica(),
            sesskey: Some(SESSKEY.to_owned()),
            expira_en: None,
        }
    }
}

/// Un recogedor con guion: devuelve lo que toque en cada llamada y, agotado el guion, `Nada`.
struct RecogerFalso {
    guion: Vec<Paso>,
    llamadas: AtomicUsize,
    ahora_vistos: Mutex<Vec<f64>>,
}

impl RecogerFalso {
    fn con(guion: Vec<Paso>) -> Self {
        Self {
            guion,
            llamadas: AtomicUsize::new(0),
            ahora_vistos: Mutex::new(Vec::new()),
        }
    }

    fn llamadas(&self) -> usize {
        self.llamadas.load(Ordering::SeqCst)
    }

    fn ahora_vistos(&self) -> Vec<f64> {
        self.ahora_vistos
            .lock()
            .expect("el registro de instantes no está envenenado")
            .clone()
    }
}

impl RecogerSesion for RecogerFalso {
    fn recoger(
        &self,
        _apertura: &Apertura,
        ahora: f64,
    ) -> Result<Option<SesionObtenida>, ErrorAcceso> {
        let indice = self.llamadas.fetch_add(1, Ordering::SeqCst);
        self.ahora_vistos
            .lock()
            .expect("el registro de instantes no está envenenado")
            .push(ahora);
        match self.guion.get(indice).cloned().unwrap_or(Paso::Nada) {
            Paso::Nada => Ok(None),
            Paso::Sesion {
                secreto,
                cuenta,
                sesskey,
                expira_en,
            } => {
                let sesion =
                    SesionObtenida::nueva(secreto, cuenta, Metodo::VentanaOficial, expira_en);
                Ok(sesion.map(|sesion| match sesskey {
                    Some(sesskey) => sesion.con_contexto(sesskey),
                    None => sesion,
                }))
            }
            Paso::Cancela(motivo) => Err(ErrorAcceso::Rechazado(motivo)),
        }
    }
}

/// Un validador que acepta o rechaza, y cuenta cuántas sesiones miró.
struct ValidadorFalso {
    acepta: bool,
    validados: AtomicUsize,
}

impl ValidadorFalso {
    fn que(acepta: bool) -> Self {
        Self {
            acepta,
            validados: AtomicUsize::new(0),
        }
    }

    fn validados(&self) -> usize {
        self.validados.load(Ordering::SeqCst)
    }
}

impl ValidarSesion for ValidadorFalso {
    fn validar(&self, _sesion: &SesionObtenida) -> Result<(), ErrorAcceso> {
        self.validados.fetch_add(1, Ordering::SeqCst);
        if self.acepta {
            Ok(())
        } else {
            Err(ErrorAcceso::Rechazado(
                "el sitio dice que esa sesión no vale".to_owned(),
            ))
        }
    }
}

/// Un validador que hace lo que hace el de verdad: mirar la cookie de la sesión y decidir con ella.
///
/// Es el caso que motivó [`SesionObtenida::con_secreto`]: para comprobar contra el sitio que la
/// sesión vale hay que tener el valor, y aquí se tiene solo dentro del cierre. El valor que se apunta
/// es para que la prueba pueda demostrar que el cierre lo entrega de verdad, y se queda en la prueba.
struct ValidadorConCookie {
    esperada: String,
    vistas: Mutex<Vec<String>>,
}

impl ValidadorConCookie {
    fn que_espera(esperada: &str) -> Self {
        Self {
            esperada: esperada.to_owned(),
            vistas: Mutex::new(Vec::new()),
        }
    }

    fn vistas(&self) -> Vec<String> {
        self.vistas
            .lock()
            .expect("el registro de cookies vistas no está envenenado")
            .clone()
    }
}

impl ValidarSesion for ValidadorConCookie {
    fn validar(&self, sesion: &SesionObtenida) -> Result<(), ErrorAcceso> {
        let vista = sesion.con_secreto(|valor| valor.exponer().to_owned());
        self.vistas
            .lock()
            .expect("el registro de cookies vistas no está envenenado")
            .push(vista);
        if sesion.con_secreto(|valor| valor.exponer() == self.esperada) {
            Ok(())
        } else {
            Err(ErrorAcceso::Rechazado(
                "el sitio no reconoce esa cookie".to_owned(),
            ))
        }
    }
}

/// Una sonda que dice en tiempo de compilación si un tipo implementa `Clone`.
///
/// Funciona por prioridad de resolución: la constante inherente solo existe cuando se cumple
/// `T: Clone` y, si existe, tapa a la del trait, que dice que no. Así esta prueba se pone en rojo
/// sola el día que alguien derive `Clone` sobre la sesión, que es justo lo que no puede pasar.
#[allow(dead_code)]
struct Sonda<T>(std::marker::PhantomData<T>);

impl<T: Clone> Sonda<T> {
    const ES_CLONE: bool = true;
}

/// El caso «no es clonable» de la sonda.
trait SondaSinClone {
    const ES_CLONE: bool = false;
}

impl<T> SondaSinClone for Sonda<T> {}

/// La comprobación de que la sesión obtenida no es clonable, hecha en tiempo de compilación.
///
/// Va aquí y no solo en una prueba porque así no depende de que alguien ejecute la suite: el día que
/// `SesionObtenida` derive `Clone`, esta constante deja de compilar y el fallo aparece al construir,
/// que es cuando se puede arreglar. La primera línea es la que demuestra que la sonda distingue de
/// verdad y no contesta que no a todo.
const _: () = {
    assert!(
        Sonda::<String>::ES_CLONE,
        "la sonda tiene que reconocer un tipo que sí es clonable"
    );
    assert!(
        !Sonda::<SesionObtenida>::ES_CLONE,
        "SesionObtenida no puede implementar Clone: el secreto no se copia"
    );
};

/// Una espera que mueve el reloj inyectado: dormir es adelantar el reloj, sin dormir de verdad.
struct EsperaConReloj {
    reloj: Arc<RelojFijo>,
}

impl Espera for EsperaConReloj {
    fn dormir(&self, segundos: f64) {
        self.reloj.avanzar(segundos);
    }
}

/// El montaje de una prueba: las piezas, el límite y el acceso compuesto a partir de ellas.
struct Montaje {
    abrir: Arc<AbrirFalso>,
    recoger: Arc<RecogerFalso>,
    reloj: Arc<RelojFijo>,
    validador: Option<Arc<ValidadorFalso>>,
    limite: f64,
}

impl Montaje {
    /// Un equipo con ventana, el guion de recogidas y un segundo de espera.
    fn nuevo(guion: Vec<Paso>) -> Self {
        Self {
            abrir: Arc::new(AbrirFalso::si()),
            recoger: Arc::new(RecogerFalso::con(guion)),
            reloj: reloj(),
            validador: None,
            limite: 1.0,
        }
    }

    /// Un equipo que no puede abrir la ventana oficial.
    fn sin_ventana(motivo: &str) -> Self {
        Self {
            abrir: Arc::new(AbrirFalso::no(motivo)),
            ..Self::nuevo(vec![Paso::completa()])
        }
    }

    /// El mismo montaje, con un validador que acepta o rechaza.
    fn con_validador(mut self, acepta: bool) -> Self {
        self.validador = Some(Arc::new(ValidadorFalso::que(acepta)));
        self
    }

    fn acceso(&self) -> AccesoInteractivo {
        let abrir = Arc::clone(&self.abrir) as Arc<dyn AbrirOficial>;
        let recoger = Arc::clone(&self.recoger) as Arc<dyn RecogerSesion>;
        let reloj = Arc::clone(&self.reloj) as Arc<dyn Reloj>;
        let espera: Arc<dyn Espera> = Arc::new(EsperaConReloj {
            reloj: Arc::clone(&self.reloj),
        });
        let mut acceso = AccesoInteractivo::nuevo(abrir, recoger)
            .con_espera(espera)
            .con_reloj(reloj)
            .con_limite(self.limite);
        if let Some(validador) = self.validador.as_ref() {
            let validador = Arc::clone(validador) as Arc<dyn ValidarSesion>;
            acceso = acceso.con_validador(validador);
        }
        acceso
    }

    fn validador(&self) -> &Arc<ValidadorFalso> {
        self.validador
            .as_ref()
            .expect("este montaje tiene validador")
    }
}

/// El consentimiento del Campus de una persona inventada.
fn consentimiento_campus() -> Consentimiento {
    Consentimiento::local("prueba", 1_765_000_000.0, Ambito::Campus)
        .expect("un consentimiento con persona es válido")
}

/// El consentimiento del correo: sirve para el correo y no para el Campus.
fn consentimiento_correo() -> Consentimiento {
    Consentimiento::local("prueba", 1_765_000_000.0, Ambito::Correo)
        .expect("un consentimiento con persona es válido")
}

#[test]
fn la_sesion_que_aparece_al_tercer_intento_se_devuelve() {
    let montaje = Montaje::nuevo(vec![Paso::Nada, Paso::Nada, Paso::completa()]);

    let sesion = montaje
        .acceso()
        .obtener(&Peticion::entrada())
        .expect("al tercer intento la sesión aparece");

    assert_eq!(sesion.cuenta(), Some(&cuenta_sintetica()));
    assert_eq!(sesion.metodo(), Metodo::VentanaOficial);
    assert_eq!(sesion.expira_en(), None, "no se inventa el vencimiento");
    assert_eq!(montaje.recoger.llamadas(), 3);
    assert_eq!(
        montaje.abrir.aperturas(),
        1,
        "la ventana se abre una sola vez"
    );
}

#[test]
fn si_la_sesion_nunca_aparece_se_agota_el_tiempo_y_se_abre_una_sola_vez() {
    let montaje = Montaje::nuevo(vec![Paso::Nada]);
    let acceso = montaje.acceso();

    let error = acceso
        .obtener(&Peticion::entrada())
        .expect_err("sin sesión no hay nada que devolver");

    assert_eq!(
        error,
        ErrorAcceso::Rechazado(MOTIVO_TIEMPO_AGOTADO.to_owned())
    );
    assert_eq!(montaje.abrir.aperturas(), 1, "una apertura por intento");
    // Un segundo de límite con pasos de un cuarto: cinco miradas y cuatro esperas.
    assert_eq!(montaje.recoger.llamadas(), 5);
}

#[test]
fn el_tiempo_agotado_no_depende_de_que_la_espera_mueva_el_reloj() {
    // Ni la espera duerme ni el reloj avanza: el bucle tiene que terminar igual.
    let abrir: Arc<dyn AbrirOficial> = Arc::new(AbrirFalso::si());
    let recoger_falso = Arc::new(RecogerFalso::con(vec![Paso::Nada]));
    let recoger: Arc<dyn RecogerSesion> = Arc::clone(&recoger_falso) as Arc<dyn RecogerSesion>;
    let reloj_parado: Arc<dyn Reloj> = reloj();
    let espera: Arc<dyn Espera> = Arc::new(EsperaNula);
    let acceso = AccesoInteractivo::nuevo(abrir, recoger)
        .con_espera(espera)
        .con_reloj(reloj_parado)
        .con_limite(1.0);

    let error = acceso
        .obtener(&Peticion::entrada())
        .expect_err("sin sesión no hay nada que devolver");

    assert_eq!(
        error,
        ErrorAcceso::Rechazado(MOTIVO_TIEMPO_AGOTADO.to_owned())
    );
    assert_eq!(recoger_falso.llamadas(), 5);
}

#[test]
fn el_ahora_que_recibe_recoger_sale_del_reloj_inyectado() {
    let montaje = Montaje::nuevo(vec![Paso::Nada, Paso::completa()]);

    montaje
        .acceso()
        .obtener(&Peticion::entrada())
        .expect("la sesión aparece al segundo intento");

    let vistos = montaje.recoger.ahora_vistos();
    assert_eq!(vistos.len(), 2);
    assert!(
        (vistos[0] - 1_765_000_000.0).abs() < 0.001,
        "el primer instante es el del reloj inyectado"
    );
    assert!(
        vistos[1] > vistos[0],
        "el segundo instante ya cuenta la espera"
    );
}

#[test]
fn una_cancelacion_se_propaga_tal_cual() {
    let montaje = Montaje::nuevo(vec![
        Paso::Nada,
        Paso::Cancela("la persona cerró la ventana".to_owned()),
    ]);

    let error = montaje
        .acceso()
        .obtener(&Peticion::entrada())
        .expect_err("cancelar no devuelve sesión");

    assert_eq!(
        error,
        ErrorAcceso::Rechazado("la persona cerró la ventana".to_owned())
    );
    assert_eq!(montaje.abrir.aperturas(), 1);
}

#[test]
fn la_sesion_de_otra_cuenta_no_se_devuelve() {
    let montaje = Montaje::nuevo(vec![Paso::Sesion {
        secreto: SINTETICA.to_owned(),
        cuenta: Cuenta::nueva(AJENA, "Otra cuenta").expect("la cuenta ajena es válida"),
        sesskey: Some(SESSKEY.to_owned()),
        expira_en: None,
    }]);
    let esperada = cuenta_sintetica();

    let error = montaje
        .acceso()
        .obtener(&Peticion::renovacion(esperada))
        .expect_err("una sesión de otra cuenta no sustituye a la esperada");

    assert_eq!(
        error,
        ErrorAcceso::Rechazado(MOTIVO_CUENTA_DISTINTA.to_owned())
    );
    assert_eq!(
        montaje.recoger.llamadas(),
        1,
        "no se insiste con una sesión ajena"
    );
}

#[test]
fn el_validador_que_rechaza_no_deja_sesion() {
    let montaje = Montaje::nuevo(vec![Paso::completa()]).con_validador(false);

    let error = montaje
        .acceso()
        .obtener(&Peticion::entrada())
        .expect_err("si el sitio no la acepta, no hay sesión");

    assert_eq!(
        error,
        ErrorAcceso::Rechazado("el sitio dice que esa sesión no vale".to_owned())
    );
    assert_eq!(montaje.validador().validados(), 1);
}

#[test]
fn el_validador_que_acepta_deja_pasar_la_sesion() {
    let montaje = Montaje::nuevo(vec![Paso::completa()]).con_validador(true);

    let sesion = montaje
        .acceso()
        .obtener(&Peticion::entrada())
        .expect("con el validador conforme, la sesión vale");

    assert_eq!(sesion.cuenta(), Some(&cuenta_sintetica()));
    assert_eq!(montaje.validador().validados(), 1);
}

#[test]
fn el_validador_lee_la_cookie_por_el_cierre() {
    let abrir = Arc::new(AbrirFalso::si());
    let recoger = Arc::new(RecogerFalso::con(vec![Paso::completa()]));
    let validador = Arc::new(ValidadorConCookie::que_espera(SINTETICA));
    let abrir_trait = Arc::clone(&abrir) as Arc<dyn AbrirOficial>;
    let recoger_trait = Arc::clone(&recoger) as Arc<dyn RecogerSesion>;
    let validador_trait = Arc::clone(&validador) as Arc<dyn ValidarSesion>;
    let acceso =
        AccesoInteractivo::nuevo(abrir_trait, recoger_trait).con_validador(validador_trait);

    let sesion = acceso
        .obtener(&Peticion::entrada())
        .expect("la cookie recogida es la que el sitio espera");

    assert_eq!(
        validador.vistas(),
        vec![SINTETICA.to_owned()],
        "el cierre entrega la cookie de la sesión, no otra cosa"
    );
    assert_eq!(sesion.cuenta(), Some(&cuenta_sintetica()));
}

#[test]
fn el_validador_que_no_reconoce_la_cookie_no_deja_sesion() {
    // El validador espera otra cookie: si el cierre mintiera y diera una constante, esta prueba
    // pasaría por el camino equivocado y la de arriba también. Entre las dos, el valor es el real.
    let abrir = Arc::new(AbrirFalso::si());
    let recoger = Arc::new(RecogerFalso::con(vec![Paso::completa()]));
    let validador = Arc::new(ValidadorConCookie::que_espera("otra-cookie-cualquiera"));
    let abrir_trait = Arc::clone(&abrir) as Arc<dyn AbrirOficial>;
    let recoger_trait = Arc::clone(&recoger) as Arc<dyn RecogerSesion>;
    let validador_trait = Arc::clone(&validador) as Arc<dyn ValidarSesion>;
    let acceso =
        AccesoInteractivo::nuevo(abrir_trait, recoger_trait).con_validador(validador_trait);

    let error = acceso
        .obtener(&Peticion::entrada())
        .expect_err("si el sitio no reconoce la cookie, no hay sesión");

    assert_eq!(
        error,
        ErrorAcceso::Rechazado("el sitio no reconoce esa cookie".to_owned())
    );
    assert_eq!(
        validador.vistas(),
        vec![SINTETICA.to_owned()],
        "leyó la cookie de la sesión"
    );
    assert!(
        !error.to_string().contains(SINTETICA),
        "el motivo del rechazo no lleva la cookie"
    );
}

#[test]
fn la_cookie_de_la_sesion_obtenida_no_se_imprime() {
    let montaje = Montaje::nuevo(vec![Paso::completa()]);
    let sesion = montaje
        .acceso()
        .obtener(&Peticion::entrada())
        .expect("la sesión aparece");

    let en_debug = format!("{sesion:?}");
    assert!(!en_debug.contains(SINTETICA), "{en_debug}");

    let el_secreto = sesion.con_secreto(|valor| format!("{valor:?}"));
    assert!(!el_secreto.contains(SINTETICA), "{el_secreto}");
    assert!(el_secreto.contains("<redactado>"), "{el_secreto}");

    let formateada = sesion.con_secreto(|valor| format!("cookie: {valor:?}"));
    assert!(!formateada.contains(SINTETICA), "{formateada}");
}

#[test]
fn la_sesion_obtenida_sigue_sin_ser_clonable() {
    // El peso de esta comprobación está en la constante de arriba: si alguien deriva `Clone`, no se
    // compila. Esta prueba deja el hecho en la lista de pruebas, leyendo el valor de la sonda.
    let una_cadena_es_clonable = Sonda::<String>::ES_CLONE;
    let la_sesion_es_clonable = Sonda::<SesionObtenida>::ES_CLONE;

    assert!(una_cadena_es_clonable, "la sonda no contesta que no a todo");
    assert!(
        !la_sesion_es_clonable,
        "SesionObtenida no puede implementar Clone: el secreto no se copia"
    );
}

#[test]
fn sin_ventana_no_se_abre_nada() {
    let montaje = Montaje::sin_ventana("no_screen");

    let error = montaje
        .acceso()
        .obtener(&Peticion::entrada())
        .expect_err("sin ventana no hay sesión");

    match error {
        ErrorAcceso::NoDisponible(texto) => {
            assert!(texto.contains("no_screen"), "el motivo viaja: {texto}");
        }
        otro @ ErrorAcceso::Rechazado(_) => {
            panic!("se esperaba NoDisponible y llegó {otro:?}")
        }
    }
    assert_eq!(montaje.abrir.aperturas(), 0, "no se abre nada");
    assert_eq!(montaje.recoger.llamadas(), 0);
}

#[test]
fn el_proveedor_bloqueado_dice_que_no_y_no_abre_nada() {
    let bloqueado = ProveedorBloqueado::nuevo();

    let disponibilidad = bloqueado.disponibilidad();
    assert!(!disponibilidad.disponible);
    assert_eq!(disponibilidad.motivo, MOTIVO_SIN_MECANISMO);
    assert_ne!(disponibilidad.detalle, "", "el detalle explica qué falta");

    let error = bloqueado
        .obtener(&Peticion::entrada())
        .expect_err("el proveedor bloqueado no da sesión");
    match error {
        ErrorAcceso::NoDisponible(texto) => {
            assert!(texto.contains(MOTIVO_SIN_MECANISMO), "{texto}");
        }
        otro @ ErrorAcceso::Rechazado(_) => {
            panic!("se esperaba NoDisponible y llegó {otro:?}")
        }
    }
}

#[test]
fn el_servicio_de_fichas_no_existe_hoy_y_no_se_simula() {
    assert!(Mecanismo::VentanaOficial.disponible_hoy());
    assert!(!Mecanismo::ServicioDeFichas.disponible_hoy());
    assert_eq!(Mecanismo::VentanaOficial.como_texto(), "ventana_oficial");
}

/// Un gestor con llavero de memoria, carpeta temporal y reloj fijo.
struct Escenario {
    gestor: Gestor,
    llavero: Arc<LlaveroMemoria>,
    casa: PathBuf,
    reloj: Arc<RelojFijo>,
}

fn escenario(etiqueta: &str) -> Escenario {
    sin_credencial_de_entorno();
    let casa = carpeta(etiqueta);
    let el_reloj = reloj();
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    let del_llavero: Arc<dyn Llavero> = Arc::clone(&llavero) as Arc<dyn Llavero>;
    let como_reloj: Arc<dyn Reloj> = Arc::clone(&el_reloj) as Arc<dyn Reloj>;
    let almacen = Arc::new(Almacen::nuevo(
        del_llavero,
        Politica::Consistente,
        Some(casa.join("credenciales.json")),
        Arc::clone(&como_reloj),
    ));
    let generaciones = Arc::new(Generaciones::en(casa.join("session-state.json")));
    Escenario {
        gestor: Gestor::nuevo(almacen, generaciones, como_reloj),
        llavero,
        casa,
        reloj: el_reloj,
    }
}

impl Escenario {
    fn sesion_guardada(&self) -> Option<String> {
        self.llavero.valor(CLAVE_SESION)
    }

    fn sesskey_guardado(&self) -> Option<String> {
        self.llavero.valor(CLAVE_SESKEY)
    }

    /// El archivo donde vive de quién es la sesión, que es también el del cerrojo del estado.
    fn metadatos(&self) -> PathBuf {
        self.casa.join(NOMBRE_METADATOS)
    }

    /// Otra instancia de [`Gestor`] sobre los mismos ficheros y el mismo llavero, que es lo que ve
    /// otro proceso del mismo equipo. Cada una con sus [`Generaciones`]: lo que comparten es el
    /// disco, que es de donde se lee la generación.
    fn otro_gestor(&self) -> Gestor {
        let del_llavero: Arc<dyn Llavero> = Arc::clone(&self.llavero) as Arc<dyn Llavero>;
        let como_reloj: Arc<dyn Reloj> = Arc::clone(&self.reloj) as Arc<dyn Reloj>;
        let almacen = Arc::new(Almacen::nuevo(
            del_llavero,
            Politica::Consistente,
            Some(self.casa.join("credenciales.json")),
            Arc::clone(&como_reloj),
        ));
        let generaciones = Arc::new(Generaciones::en(self.casa.join("session-state.json")));
        Gestor::nuevo(almacen, generaciones, como_reloj)
    }
}

/// Un flujo que entra y, mientras entra, otra instancia del gestor cierra la sesión.
///
/// Es el caso del hallazgo: la persona tarda en escribir su contraseña, alguien ejecuta `campus
/// salir` en otra terminal, y el login termina después. La sesión cerrada no puede volver.
struct FlujoQueCierraDesdeFuera {
    ajena: Gestor,
    secreto: String,
    sesskey: String,
    olvidar: bool,
}

impl FlujoOficial for FlujoQueCierraDesdeFuera {
    fn disponibilidad(&self) -> Disponibilidad {
        Disponibilidad::si()
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        if self.olvidar {
            self.ajena.olvidar().expect("la otra instancia olvida");
        } else {
            self.ajena.revocar().expect("la otra instancia revoca");
        }
        Ok(SesionObtenida::nueva(
            self.secreto.clone(),
            cuenta_sintetica(),
            Metodo::VentanaOficial,
            None,
        )
        .expect("la sesión de mentira no está vacía")
        .con_contexto(self.sesskey.clone()))
    }
}

#[test]
fn el_consentimiento_del_correo_no_abre_nada() {
    let Escenario { gestor, .. } = escenario("flujo-correo");
    let montaje = Montaje::nuevo(vec![Paso::completa()]);
    let acceso = montaje.acceso();

    let error = gestor
        .autorizar(&acceso, &consentimiento_correo())
        .expect_err("el consentimiento del correo no vale para el Campus");

    assert_eq!(error, ErrorSesion::AmbitoAjeno);
    assert_eq!(
        montaje.abrir.aperturas(),
        0,
        "ni siquiera se abre la ventana"
    );
}

#[test]
fn el_consentimiento_del_campus_guarda_la_sesion_y_su_sesskey() {
    let escenario = escenario("flujo-campus");
    let montaje = Montaje::nuevo(vec![Paso::Nada, Paso::completa()]);
    let acceso = montaje.acceso();

    let sesion = escenario
        .gestor
        .autorizar(&acceso, &consentimiento_campus())
        .expect("con consentimiento del Campus hay sesión");

    assert_eq!(escenario.gestor.estado(), Estado::Conectada);
    assert_eq!(escenario.sesion_guardada().as_deref(), Some(SINTETICA));
    assert_eq!(escenario.sesskey_guardado().as_deref(), Some(SESSKEY));
    assert_eq!(
        sesion.con_contexto_secreto(|sesskey| sesskey.map(|valor| valor.exponer().to_owned())),
        Some(SESSKEY.to_owned())
    );
    assert_eq!(
        sesion.con_secreto(|valor| valor.exponer().to_owned()),
        SINTETICA
    );
}

#[test]
fn una_sesion_sin_contexto_borra_el_sesskey_que_hubiera() {
    let escenario = escenario("flujo-sin-sesskey");
    let con_sesskey = Montaje::nuevo(vec![Paso::completa()]);
    escenario
        .gestor
        .autorizar(&con_sesskey.acceso(), &consentimiento_campus())
        .expect("la primera entrada trae sesskey");
    assert_eq!(escenario.sesskey_guardado().as_deref(), Some(SESSKEY));

    let sin_sesskey = Montaje::nuevo(vec![Paso::Sesion {
        secreto: "otra-sesion-sintetica".to_owned(),
        cuenta: cuenta_sintetica(),
        sesskey: None,
        expira_en: None,
    }]);
    escenario
        .gestor
        .autorizar(&sin_sesskey.acceso(), &consentimiento_campus())
        .expect("la segunda entrada no trae sesskey");

    assert_eq!(
        escenario.sesskey_guardado(),
        None,
        "el sesskey viejo no sobrevive a una sesión sin contexto"
    );
}

#[test]
fn olvidar_borra_las_dos_claves() {
    let escenario = escenario("flujo-olvidar");
    let montaje = Montaje::nuevo(vec![Paso::completa()]);
    escenario
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("la entrada guarda la sesión");

    escenario.gestor.olvidar().expect("se puede olvidar");

    assert_eq!(escenario.sesion_guardada(), None);
    assert_eq!(escenario.sesskey_guardado(), None);
}

#[test]
fn revocar_borra_las_dos_claves() {
    let escenario = escenario("flujo-revocar");
    let montaje = Montaje::nuevo(vec![Paso::completa()]);
    escenario
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("la entrada guarda la sesión");

    escenario.gestor.revocar().expect("se puede revocar");

    assert_eq!(escenario.sesion_guardada(), None);
    assert_eq!(escenario.sesskey_guardado(), None);
    assert_eq!(escenario.gestor.estado(), Estado::Revocada);
}

#[test]
fn la_renovacion_con_la_cuenta_esperada_guarda_la_nueva_sesion() {
    let escenario = escenario("flujo-renovar");
    let primera = Montaje::nuevo(vec![Paso::completa()]);
    escenario
        .gestor
        .autorizar(&primera.acceso(), &consentimiento_campus())
        .expect("la primera entrada guarda la sesión");

    let segunda = Montaje::nuevo(vec![Paso::Sesion {
        secreto: "sesion-renovada-sintetica".to_owned(),
        cuenta: cuenta_sintetica(),
        sesskey: Some("sesskey-renovado-sintetico".to_owned()),
        expira_en: Some(1_765_003_600.0),
    }]);
    let sesion = escenario
        .gestor
        .renovar(&segunda.acceso(), &consentimiento_campus())
        .expect("renovar la misma cuenta vale");

    assert_eq!(
        escenario.sesion_guardada().as_deref(),
        Some("sesion-renovada-sintetica")
    );
    assert_eq!(
        escenario.sesskey_guardado().as_deref(),
        Some("sesskey-renovado-sintetico")
    );
    assert_eq!(sesion.expira_en(), Some(1_765_003_600.0));
    assert_eq!(escenario.gestor.estado(), Estado::Conectada);
}

#[test]
fn la_renovacion_con_otra_cuenta_no_toca_la_sesion_guardada() {
    let escenario = escenario("flujo-renovar-ajena");
    let primera = Montaje::nuevo(vec![Paso::completa()]);
    escenario
        .gestor
        .autorizar(&primera.acceso(), &consentimiento_campus())
        .expect("la primera entrada guarda la sesión");

    let ajena = Montaje::nuevo(vec![Paso::Sesion {
        secreto: "sesion-de-otra-cuenta".to_owned(),
        cuenta: Cuenta::nueva(AJENA, "Otra cuenta").expect("la cuenta ajena es válida"),
        sesskey: Some("sesskey-de-otra-cuenta".to_owned()),
        expira_en: None,
    }]);
    let error = escenario
        .gestor
        .renovar(&ajena.acceso(), &consentimiento_campus())
        .expect_err("la sesión de otra cuenta no renueva la mía");

    match error {
        ErrorSesion::AccesoFallido { detalle } => {
            assert_eq!(detalle, MOTIVO_CUENTA_DISTINTA);
        }
        otro => panic!("se esperaba AccesoFallido y llegó {otro:?}"),
    }
    assert_eq!(
        escenario.sesion_guardada().as_deref(),
        Some(SINTETICA),
        "lo guardado sigue siendo lo mío"
    );
    assert_eq!(escenario.sesskey_guardado().as_deref(), Some(SESSKEY));
    assert_eq!(escenario.gestor.estado(), Estado::Conectada);
}

#[test]
fn el_debug_no_imprime_ni_la_cookie_ni_el_sesskey() {
    let escenario = escenario("flujo-debug");
    // Dos pasos: la sesión se obtiene una vez a mano y otra dentro del gestor, y cada `obtener`
    // consume un paso del guion. Con uno solo, la segunda llamada se quedaría esperando.
    let montaje = Montaje::nuevo(vec![Paso::completa(), Paso::completa()]);
    let acceso = montaje.acceso();

    let obtenida = acceso
        .obtener(&Peticion::entrada())
        .expect("la sesión aparece");
    let obtenida_texto = format!("{obtenida:?}");
    assert!(!obtenida_texto.contains(SINTETICA), "{obtenida_texto}");
    assert!(!obtenida_texto.contains(SESSKEY), "{obtenida_texto}");
    assert!(obtenida_texto.contains("<redactado>"), "{obtenida_texto}");

    escenario
        .gestor
        .autorizar(&acceso, &consentimiento_campus())
        .expect("la sesión se guarda");

    let autorizada = escenario.gestor.sesion().expect("hay sesión guardada");
    let autorizada_texto = format!("{autorizada:?}");
    assert!(!autorizada_texto.contains(SINTETICA), "{autorizada_texto}");
    assert!(!autorizada_texto.contains(SESSKEY), "{autorizada_texto}");
    assert!(
        autorizada_texto.contains("<redactado>"),
        "{autorizada_texto}"
    );
}

#[test]
fn una_sesion_revocada_desde_fuera_no_resucita_al_terminar_el_login() {
    let escenario = escenario("flujo-sin-resurreccion-revocar");
    // Primero hay una sesión, como la habría antes de volver a entrar.
    let primera = Montaje::nuevo(vec![Paso::completa()]);
    escenario
        .gestor
        .autorizar(&primera.acceso(), &consentimiento_campus())
        .expect("la primera entrada guarda la sesión");
    assert_eq!(escenario.gestor.estado(), Estado::Conectada);

    // El login tarda; mientras tanto, otra instancia sobre los mismos ficheros revoca.
    let lento = FlujoQueCierraDesdeFuera {
        ajena: escenario.otro_gestor(),
        secreto: "sesion-que-llega-tarde".to_owned(),
        sesskey: "sesskey-que-llega-tarde".to_owned(),
        olvidar: false,
    };
    let error = escenario
        .gestor
        .autorizar(&lento, &consentimiento_campus())
        .expect_err("una sesión cerrada no puede resucitar");

    assert_eq!(error, ErrorSesion::GeneracionCambiada);
    assert_eq!(
        escenario.sesion_guardada(),
        None,
        "la cookie del login tardío no vuelve al llavero"
    );
    assert_eq!(escenario.sesskey_guardado(), None, "ni su sesskey");
    assert!(
        !escenario.metadatos().exists(),
        "ni los metadatos: nada se escribió después del cierre"
    );
    // Y una tercera instancia, la que vería un proceso nuevo, no ve sesión que usar: revocada.
    assert_eq!(escenario.otro_gestor().estado(), Estado::Revocada);
}

#[test]
fn una_sesion_olvidada_desde_fuera_no_resucita_al_terminar_el_login() {
    let escenario = escenario("flujo-sin-resurreccion-olvidar");
    let primera = Montaje::nuevo(vec![Paso::completa()]);
    escenario
        .gestor
        .autorizar(&primera.acceso(), &consentimiento_campus())
        .expect("la primera entrada guarda la sesión");

    let lento = FlujoQueCierraDesdeFuera {
        ajena: escenario.otro_gestor(),
        secreto: "sesion-que-llega-tarde".to_owned(),
        sesskey: "sesskey-que-llega-tarde".to_owned(),
        olvidar: true,
    };
    let error = escenario
        .gestor
        .autorizar(&lento, &consentimiento_campus())
        .expect_err("una sesión olvidada no puede resucitar");

    assert_eq!(error, ErrorSesion::GeneracionCambiada);
    assert_eq!(escenario.sesion_guardada(), None);
    assert_eq!(escenario.sesskey_guardado(), None);
    assert!(!escenario.metadatos().exists());
    // Olvidar no dice «revocada»: no hay sesión y punto.
    assert_eq!(escenario.otro_gestor().estado(), Estado::SinSesion);
}

#[test]
fn con_el_estado_reservado_no_se_entra_ni_se_cierra() {
    let escenario = escenario("flujo-cerrojo-ocupado");
    let cerrojo = Cerrojo::nueva(ruta_cerrojo(&escenario.metadatos()));
    let reservado = cerrojo.tomar();
    assert!(
        reservado.obtenido(),
        "la prueba necesita tener el cerrojo de verdad"
    );

    // Entrar: falla cerrado, con el motivo estable, y no escribe nada.
    let montaje = Montaje::nuevo(vec![Paso::completa(), Paso::completa()]);
    let acceso = montaje.acceso();
    let error = escenario
        .gestor
        .autorizar(&acceso, &consentimiento_campus())
        .expect_err("con el estado reservado no se puede entrar");
    match &error {
        ErrorSesion::AccesoFallido { detalle } => assert_eq!(detalle, MOTIVO_ESTADO_OCUPADO),
        otro => panic!("se esperaba AccesoFallido y llegó {otro:?}"),
    }
    assert_eq!(
        escenario.sesion_guardada(),
        None,
        "no se escribió la cookie"
    );
    assert_eq!(escenario.sesskey_guardado(), None, "ni el sesskey");
    assert!(!escenario.metadatos().exists(), "ni los metadatos");

    // Cerrar: también falla cerrado.
    let error = escenario
        .gestor
        .olvidar()
        .expect_err("con el estado reservado no se puede cerrar");
    match &error {
        ErrorSesion::AccesoFallido { detalle } => assert_eq!(detalle, MOTIVO_ESTADO_OCUPADO),
        otro => panic!("se esperaba AccesoFallido y llegó {otro:?}"),
    }

    // Se suelta el cerrojo y las dos cosas vuelven a funcionar.
    drop(reservado);
    escenario
        .gestor
        .autorizar(&acceso, &consentimiento_campus())
        .expect("con el cerrojo libre se entra");
    assert_eq!(escenario.gestor.estado(), Estado::Conectada);

    escenario
        .gestor
        .olvidar()
        .expect("con el cerrojo libre se cierra");
    assert_eq!(escenario.sesion_guardada(), None, "y borra de verdad");
    assert_eq!(escenario.sesskey_guardado(), None);
    assert!(!escenario.metadatos().exists());
}

#[test]
fn el_camino_normal_entra_cierra_y_vuelve_a_entrar() {
    let escenario = escenario("flujo-normal");
    // Un paso por entrada: dos entradas, dos pasos.
    let acceso = Montaje::nuevo(vec![Paso::completa(), Paso::completa()]).acceso();

    escenario
        .gestor
        .autorizar(&acceso, &consentimiento_campus())
        .expect("entra");
    assert_eq!(escenario.gestor.estado(), Estado::Conectada);
    assert_eq!(escenario.sesion_guardada().as_deref(), Some(SINTETICA));

    escenario.gestor.revocar().expect("cierra");
    assert_eq!(escenario.gestor.estado(), Estado::Revocada);
    assert_eq!(escenario.sesion_guardada(), None);

    escenario
        .gestor
        .autorizar(&acceso, &consentimiento_campus())
        .expect("vuelve a entrar");
    assert_eq!(escenario.gestor.estado(), Estado::Conectada);
    assert_eq!(escenario.sesskey_guardado().as_deref(), Some(SESSKEY));

    let visto = escenario
        .gestor
        .con_sesion(|sesion| sesion.con_secreto(|valor| valor.exponer().to_owned()))
        .expect("la sesión recién entrada sirve");
    assert_eq!(visto, SINTETICA);
}
