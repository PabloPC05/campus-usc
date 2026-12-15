//! La costura completa del acceso oficial contra un Campus de mentira que habla HTTP de verdad.
//!
//! Aquí no hay dobles de método: hay un servidor de mentira en `127.0.0.1:0` que contesta a
//! `GET /login`, a `POST /login` y a `GET /home`, y las tres piezas del flujo —abrir, recoger,
//! validar— hablan con él por `std::net`. Lo único inventado son los datos: el usuario `alumno`,
//! la contraseña `clave-de-juguete`, la cuenta `4242` y las cookies `ficticia-…`.
//!
//! Cada prueba es un invariante, y todas fallan cerrado: cuando algo no está (el sitio, la
//! contraseña, la sesión, el llavero) no se guarda nada y el estado no dice «conectada».

mod soporte_idp;

use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use campus_auth::almacen::{
    Almacen, CLAVE_SESION, ErrorAlmacen, Llavero, LlaveroMemoria, Origen, Politica,
};
use campus_auth::contrato::{EstadoCorreo, conexiones};
use campus_auth::flujo::{
    AbrirOficial, AccesoInteractivo, Espera, EsperaNula, MOTIVO_CUENTA_DISTINTA,
    MOTIVO_TIEMPO_AGOTADO, RecogerSesion, ValidarSesion,
};
use campus_auth::generacion::Generaciones;
use campus_auth::reloj::{Reloj, RelojFijo};
use campus_auth::sesion::{
    Ambito, CLAVE_SESKEY, Consentimiento, ErrorSesion, Estado, Gestor, Metodo,
};
use serde_json::Value;
use soporte_idp::{
    ARCHIVO_PERFIL, CLAVE, CLAVE_MALA, ETIQUETA, INSTANTE, IdpSintetico, ModoIdp,
    NavegadorDeMentira, PREFIJO_COOKIE, RecogidaDeMentira, SESSKEY, TEXTO_CLAVE_MAL, USERID,
    USUARIO, ValidadorDeMentira, cabecera, carpeta, cookie_del_perfil, cuerpo_de,
    enviar_formulario, estado_de, obtener, sesskey_del_perfil, sin_credencial_de_entorno,
};

/// Una cuenta que no es la de juguete: la que tendría otra persona en el mismo equipo.
const OTRA_CUENTA: i64 = 7777;

/// Un límite pequeño para las pruebas en las que no debe aparecer ninguna sesión.
const LIMITE_CORTO: f64 = 0.5;

// --- el montaje de una prueba --------------------------------------------------------------

/// Todo lo que una prueba necesita: el sitio de mentira, las piezas, el almacén y sus contadores.
struct Montaje {
    idp: IdpSintetico,
    casa: PathBuf,
    perfil: PathBuf,
    navegador: Arc<NavegadorDeMentira>,
    recogida: Arc<RecogidaDeMentira>,
    validador: Arc<ValidadorDeMentira>,
    llavero: Arc<LlaveroMemoria>,
    reloj: Arc<RelojFijo>,
    gestor: Gestor,
}

impl Montaje {
    /// Un equipo corriente: el sitio funciona, el llavero de memoria funciona y hay ruta de archivo
    /// privado (que con `SoloLlavero` no se usa para la credencial, solo para los metadatos).
    fn nuevo(etiqueta: &str) -> Self {
        Self::con(
            etiqueta,
            IdpSintetico::nuevo(),
            Arc::new(LlaveroMemoria::nuevo()),
            true,
        )
    }

    /// El mismo equipo, con un sitio que se comporta como pida la prueba.
    fn con_modo(etiqueta: &str, modo: ModoIdp) -> Self {
        Self::con(
            etiqueta,
            IdpSintetico::con_modo(modo),
            Arc::new(LlaveroMemoria::nuevo()),
            true,
        )
    }

    /// Un equipo con un sitio puesto desde fuera: el que declara otra cuenta.
    fn del_sitio(etiqueta: &str, idp: IdpSintetico) -> Self {
        Self::con(etiqueta, idp, Arc::new(LlaveroMemoria::nuevo()), true)
    }

    /// Un equipo sin llavero del sistema: la política es «el llavero o nada».
    fn sin_llavero(etiqueta: &str, con_archivo: bool) -> Self {
        Self::con(
            etiqueta,
            IdpSintetico::nuevo(),
            Arc::new(LlaveroMemoria::no_disponible()),
            con_archivo,
        )
    }

    fn con(
        etiqueta: &str,
        idp: IdpSintetico,
        llavero: Arc<LlaveroMemoria>,
        con_archivo: bool,
    ) -> Self {
        sin_credencial_de_entorno();
        let casa = carpeta(etiqueta);
        let perfil = casa.join("perfil-dedicado");
        std::fs::create_dir_all(&perfil).expect("la prueba prepara el perfil dedicado del intento");
        let reloj = Arc::new(RelojFijo::en(INSTANTE));
        let del_llavero: Arc<dyn Llavero> = Arc::clone(&llavero) as Arc<dyn Llavero>;
        let como_reloj: Arc<dyn Reloj> = Arc::clone(&reloj) as Arc<dyn Reloj>;
        let archivo = con_archivo.then(|| casa.join("credenciales.json"));
        let almacen = Arc::new(Almacen::nuevo(
            del_llavero,
            Politica::SoloLlavero,
            archivo,
            Arc::clone(&como_reloj),
        ));
        let generaciones = Arc::new(Generaciones::en(casa.join("session-state.json")));
        let navegador = Arc::new(NavegadorDeMentira::nuevo(idp.direccion(), perfil.clone()));
        // La recogida y el validador dicen lo mismo que el sitio: si el sitio declara otra cuenta,
        // todo el arnés declara otra cuenta, y una prueba no mide dos cosas a la vez.
        let cuenta = idp.userid();
        let recogida = Arc::new(RecogidaDeMentira::nuevo());
        recogida.fijar_userid(cuenta);
        let validador = Arc::new(ValidadorDeMentira::nuevo(
            idp.direccion(),
            perfil.clone(),
            cuenta,
        ));
        Self {
            gestor: Gestor::nuevo(almacen, generaciones, como_reloj),
            idp,
            casa,
            perfil,
            navegador,
            recogida,
            validador,
            llavero,
            reloj,
        }
    }

    /// El acceso oficial con el navegador del montaje.
    fn acceso(&self) -> AccesoInteractivo {
        self.acceso_con(&self.navegador, 1.0)
    }

    /// El acceso oficial con otro navegador (uno que no entra, o que no se abre) y este límite.
    fn acceso_con(&self, navegador: &Arc<NavegadorDeMentira>, limite: f64) -> AccesoInteractivo {
        let abrir = Arc::clone(navegador) as Arc<dyn AbrirOficial>;
        let recoger = Arc::clone(&self.recogida) as Arc<dyn RecogerSesion>;
        let validador = Arc::clone(&self.validador) as Arc<dyn ValidarSesion>;
        let reloj = Arc::clone(&self.reloj) as Arc<dyn Reloj>;
        let espera: Arc<dyn Espera> = Arc::new(EsperaNula);
        AccesoInteractivo::nuevo(abrir, recoger)
            .con_validador(validador)
            .con_espera(espera)
            .con_reloj(reloj)
            .con_limite(limite)
    }

    /// La cookie que hay en el llavero de memoria, si hay alguna.
    fn sesion_guardada(&self) -> Option<String> {
        self.llavero.valor(CLAVE_SESION)
    }

    /// El `sesskey` que hay en el llavero de memoria, si hay alguno.
    fn sesskey_guardado(&self) -> Option<String> {
        self.llavero.valor(CLAVE_SESKEY)
    }

    /// Dónde iría la copia en claro: esta instalación no debe escribirla nunca.
    fn ruta_credenciales(&self) -> PathBuf {
        self.casa.join("credenciales.json")
    }

    /// Dónde van los metadatos de la sesión (cuenta, método, vencimiento).
    fn ruta_metadatos(&self) -> PathBuf {
        self.casa.join("sesion.json")
    }

    /// Afirma que no se guardó nada: ni credencial, ni `sesskey`, ni copia en claro.
    fn exigir_nada_guardado(&self) {
        assert_eq!(
            self.sesion_guardada(),
            None,
            "no puede quedar una cookie guardada"
        );
        assert_eq!(
            self.sesskey_guardado(),
            None,
            "no puede quedar un sesskey guardado"
        );
        assert_eq!(
            self.gestor.almacen().donde(CLAVE_SESION),
            Origen::Ninguno,
            "el almacén tiene que decir que no hay nada"
        );
        assert!(
            !self.ruta_credenciales().exists(),
            "no se escribe ninguna copia en claro"
        );
    }
}

/// El consentimiento del Campus de una persona inventada delante del equipo.
fn consentimiento_campus() -> Consentimiento {
    Consentimiento::local("alumno-de-mentira", INSTANTE, Ambito::Campus)
        .expect("un consentimiento con persona es válido")
}

/// El consentimiento del correo: sirve para el correo y nunca para el Campus.
fn consentimiento_correo() -> Consentimiento {
    Consentimiento::local("alumno-de-mentira", INSTANTE, Ambito::Correo)
        .expect("un consentimiento con persona es válido")
}

/// Una dirección del bucle local que ya no escucha a nadie.
fn puerto_cerrado() -> SocketAddr {
    let escucha = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("hay puerto efímero");
    let direccion = escucha.local_addr().expect("hay dirección local");
    drop(escucha);
    direccion
}

/// La fila del correo del contrato: la que no puede cambiar porque el Campus se conecte.
fn fila_correo(montaje: &Montaje) -> Value {
    let filas = conexiones(&montaje.gestor, EstadoCorreo::NoDisponible);
    filas
        .as_array()
        .and_then(|filas| {
            filas
                .iter()
                .find(|fila| fila.get("id").and_then(Value::as_str) == Some("email"))
        })
        .cloned()
        .expect("el contrato siempre tiene una fila para el correo")
}

// --- 1. el camino completo ----------------------------------------------------------------

#[test]
fn el_camino_completo_guarda_la_sesion_en_el_llavero_y_nada_mas() {
    let montaje = Montaje::nuevo("idp-completo");

    let sesion = montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("con consentimiento y sitio, la sesión se guarda");

    assert_eq!(sesion.metodo(), Some(Metodo::VentanaOficial));
    assert_eq!(sesion.cuenta().map(|cuenta| cuenta.user_id), Some(USERID));
    assert_eq!(
        sesion.cuenta().map(|cuenta| cuenta.etiqueta.clone()),
        Some(ETIQUETA.to_owned())
    );
    assert_eq!(sesion.expira_en(), None, "el sitio no dijo vencimiento");
    assert_eq!(
        sesion.con_contexto_secreto(|sesskey| sesskey.map(|valor| valor.exponer().to_owned())),
        Some(SESSKEY.to_owned()),
        "el sesskey del sitio viaja con la sesión"
    );
    assert_eq!(montaje.gestor.estado(), Estado::Conectada);

    let guardada = montaje
        .sesion_guardada()
        .expect("la credencial vive en el llavero de memoria");
    assert!(
        guardada.starts_with("MoodleSession=ficticia-"),
        "la cookie guardada es la que emitió el sitio: {guardada}"
    );
    assert_eq!(montaje.sesskey_guardado().as_deref(), Some(SESSKEY));
    assert_eq!(
        montaje.gestor.almacen().donde(CLAVE_SESION),
        Origen::Llavero
    );
    assert!(
        !montaje.ruta_credenciales().exists(),
        "con llavero no se escribe ningún archivo en claro"
    );

    // Una apertura, un formulario, una recogida y una validación: nada se repite.
    assert_eq!(montaje.navegador.aperturas(), 1, "se abre una sola vez");
    assert_eq!(montaje.recogida.recogidas(), 1);
    assert_eq!(montaje.validador.validaciones(), 1);
    assert!(
        montaje.idp.peticiones() >= 3,
        "el navegador pidió /login y /login, y el validador /home: {}",
        montaje.idp.peticiones()
    );

    // La apertura solo conoce el perfil dedicado y una URL del bucle local.
    let apertura = montaje
        .navegador
        .ultima_apertura()
        .expect("hubo una apertura");
    assert_eq!(apertura.perfil, montaje.perfil);
    assert!(
        apertura.url.starts_with("http://127.0.0.1:"),
        "la URL es la del sitio de mentira: {}",
        apertura.url
    );

    // Ni la cookie ni el `sesskey` se imprimen: el `Debug` los redacta.
    let texto = format!("{sesion:?}");
    assert!(texto.contains("<redactado>"), "{texto}");
    assert!(!texto.contains(SESSKEY), "{texto}");
    assert!(!texto.contains("ficticia-"), "{texto}");
}

// --- 2. el consentimiento -----------------------------------------------------------------

#[test]
fn sin_consentimiento_no_se_llama_y_el_del_correo_no_sirve_en_ningun_orden() {
    // El tipo: no hay `Default` ni consentimiento sin persona, así que sin consentimiento no se
    // puede ni llamar a `autorizar`.
    assert!(
        Consentimiento::local("   ", INSTANTE, Ambito::Campus).is_none(),
        "sin persona delante no hay autorización local explícita"
    );

    let montaje = Montaje::nuevo("idp-consentimiento");
    let correo = consentimiento_correo();

    let error = montaje
        .gestor
        .autorizar(&montaje.acceso(), &correo)
        .expect_err("el consentimiento del correo no abre el Campus");
    assert_eq!(error, ErrorSesion::AmbitoAjeno);
    assert_eq!(error.codigo(), "wrong_scope");
    assert_eq!(montaje.navegador.aperturas(), 0, "no se abrió nada");
    assert_eq!(montaje.recogida.recogidas(), 0, "no se recogió nada");
    assert_eq!(montaje.validador.validaciones(), 0, "no se validó nada");
    assert_eq!(montaje.idp.peticiones(), 0, "ni se habló con el sitio");
    montaje.exigir_nada_guardado();
    assert_eq!(montaje.gestor.estado(), Estado::SinSesion);

    // El otro orden tampoco: entrar con el Campus y luego presentar el del correo no renueva nada.
    montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("el consentimiento del Campus sí sirve");
    let guardada = montaje.sesion_guardada().expect("hay cookie guardada");
    let aperturas = montaje.navegador.aperturas();

    let error = montaje
        .gestor
        .renovar(&montaje.acceso(), &correo)
        .expect_err("el consentimiento del correo no renueva el Campus");
    assert_eq!(error, ErrorSesion::AmbitoAjeno);
    assert_eq!(
        montaje.navegador.aperturas(),
        aperturas,
        "el consentimiento ajeno no abre nada"
    );
    assert_eq!(
        montaje.sesion_guardada(),
        Some(guardada),
        "la sesión del Campus se queda como estaba"
    );
    assert_eq!(montaje.gestor.estado(), Estado::Conectada);
}

// --- 3. fallo cerrado: el sitio no está ---------------------------------------------------

#[test]
fn si_el_idp_no_esta_no_se_guarda_nada_y_el_estado_sigue_sin_sesion() {
    // (a) Este equipo no puede abrir nada: no se intenta siquiera.
    let montaje = Montaje::nuevo("idp-sin-ventana");
    let cerrado = Arc::new(NavegadorDeMentira::sin_ventana(
        montaje.idp.direccion(),
        montaje.perfil.clone(),
        "no_browser",
    ));
    let error = montaje
        .gestor
        .autorizar(
            &montaje.acceso_con(&cerrado, LIMITE_CORTO),
            &consentimiento_campus(),
        )
        .expect_err("sin navegador no hay sesión");
    match error {
        ErrorSesion::FlujoNoDisponible { motivo, .. } => assert_eq!(motivo, "no_browser"),
        otro => panic!("se esperaba FlujoNoDisponible y llegó {otro:?}"),
    }
    assert_eq!(cerrado.aperturas(), 0, "no se abre nada si no se puede");
    assert_eq!(montaje.gestor.estado(), Estado::SinSesion);
    montaje.exigir_nada_guardado();

    // (b) Hay navegador pero no hay sitio: el puerto está cerrado.
    let montaje = Montaje::nuevo("idp-puerto-cerrado");
    let navegador = Arc::new(NavegadorDeMentira::nuevo(
        puerto_cerrado(),
        montaje.perfil.clone(),
    ));
    let error = montaje
        .gestor
        .autorizar(
            &montaje.acceso_con(&navegador, LIMITE_CORTO),
            &consentimiento_campus(),
        )
        .expect_err("sin sitio no hay sesión");
    match error {
        ErrorSesion::AccesoFallido { detalle } => assert_eq!(detalle, MOTIVO_TIEMPO_AGOTADO),
        otro => panic!("se esperaba AccesoFallido y llegó {otro:?}"),
    }
    assert_eq!(navegador.aperturas(), 1, "se abrió la ventana una vez");
    assert!(
        !montaje.perfil.join(ARCHIVO_PERFIL).exists(),
        "sin sitio no hay nada en el perfil dedicado"
    );
    assert_eq!(montaje.gestor.estado(), Estado::SinSesion);
    montaje.exigir_nada_guardado();
}

// --- 4. fallo cerrado: credenciales mal ---------------------------------------------------

#[test]
fn con_credenciales_mal_no_hay_cookie_y_el_tiempo_se_agota() {
    let montaje = Montaje::nuevo("idp-clave-mala");
    let confundido = Arc::new(
        NavegadorDeMentira::nuevo(montaje.idp.direccion(), montaje.perfil.clone())
            .con_clave(CLAVE_MALA),
    );

    let error = montaje
        .gestor
        .autorizar(
            &montaje.acceso_con(&confundido, LIMITE_CORTO),
            &consentimiento_campus(),
        )
        .expect_err("con la contraseña mal no hay sesión");

    match error {
        ErrorSesion::AccesoFallido { detalle } => assert_eq!(detalle, MOTIVO_TIEMPO_AGOTADO),
        otro => panic!("se esperaba AccesoFallido y llegó {otro:?}"),
    }
    assert!(
        !montaje.perfil.join(ARCHIVO_PERFIL).exists(),
        "sin cookie no se escribe nada en el perfil dedicado"
    );
    assert!(
        montaje.recogida.recogidas() >= 1,
        "el flujo miró el perfil al menos una vez"
    );
    assert_eq!(
        montaje.validador.validaciones(),
        0,
        "sin sesión no hay nada que validar"
    );
    assert_eq!(montaje.gestor.estado(), Estado::SinSesion);
    montaje.exigir_nada_guardado();

    // La recogida, llamada a mano sobre el intento, dice «todavía no hay nada»: `Ok(None)`.
    let apertura = confundido
        .ultima_apertura()
        .expect("la ventana se abrió una vez");
    let recogido = montaje
        .recogida
        .recoger(&apertura, INSTANTE)
        .expect("mirar un perfil sin sesión no es un fallo");
    assert!(recogido.is_none(), "no hay sesión que recoger");

    // Y el sitio, a mano, contesta lo que tiene que contestar: 200, el motivo y ninguna cookie.
    let respuesta = enviar_formulario(
        montaje.idp.direccion(),
        "/login",
        &[("usuario", USUARIO), ("clave", CLAVE_MALA)],
    )
    .expect("el sitio de mentira contesta");
    assert_eq!(estado_de(&respuesta), 200);
    assert!(
        cuerpo_de(&respuesta).contains(TEXTO_CLAVE_MAL),
        "{respuesta}"
    );
    assert!(
        cabecera(&respuesta, "set-cookie").is_none(),
        "una contraseña mal no emite cookie: {respuesta}"
    );

    // Control: con la contraseña de juguete el mismo sitio sí emite cookie. Si no, la prueba de
    // arriba sería trivialmente cierta porque el formulario nunca funciona.
    let buena = enviar_formulario(
        montaje.idp.direccion(),
        "/login",
        &[("usuario", USUARIO), ("clave", CLAVE)],
    )
    .expect("el sitio de mentira contesta");
    assert_eq!(estado_de(&buena), 200);
    assert!(
        cabecera(&buena, "set-cookie").is_some_and(|cookie| cookie.contains(PREFIJO_COOKIE)),
        "con la contraseña buena el sitio emite su cookie: {buena}"
    );
}

// --- 5. fallo cerrado: el validador -------------------------------------------------------

#[test]
fn si_el_sitio_redirige_al_login_el_validador_rechaza_y_no_hay_sesion() {
    let montaje = Montaje::con_modo("idp-sesion-que-no-vale", ModoIdp::SesionQueNoVale);

    let error = montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect_err("una sesión que el sitio no acepta no se guarda");

    match error {
        ErrorSesion::AccesoFallido { detalle } => {
            assert!(
                detalle.contains("/home"),
                "el motivo dice dónde falló: {detalle}"
            );
            assert!(detalle.contains("302"), "y qué contestó: {detalle}");
        }
        otro => panic!("se esperaba AccesoFallido y llegó {otro:?}"),
    }
    assert_eq!(
        montaje.validador.validaciones(),
        1,
        "se preguntó una vez y no se insistió"
    );
    assert_ne!(
        montaje.gestor.estado(),
        Estado::Conectada,
        "el estado no puede decir conectada"
    );
    assert_eq!(montaje.gestor.estado(), Estado::SinSesion);
    montaje.exigir_nada_guardado();

    // El sitio emitió cookie y aun así no la acepta: eso es lo que vio el validador.
    let cookie = cookie_del_perfil(&montaje.perfil).expect("el sitio emitió una cookie");
    let respuesta = obtener(montaje.idp.direccion(), "/home", Some(&cookie))
        .expect("el sitio de mentira contesta");
    assert_eq!(estado_de(&respuesta), 302);
    assert_eq!(
        cabecera(&respuesta, "location").as_deref(),
        Some("/login"),
        "la sesión no vale y el sitio manda al formulario"
    );
}

// --- 6. sin resurrección ------------------------------------------------------------------

#[test]
fn revocar_borra_las_dos_claves_y_la_respuesta_capturada_se_descarta() {
    let montaje = Montaje::nuevo("idp-revocar");
    montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("la primera entrada guarda la sesión");
    let capturada = montaje
        .gestor
        .sesion()
        .expect("hay sesión guardada")
        .generacion()
        .clone();

    // Una respuesta que ya estaba en vuelo: la sesión se cierra en medio y la respuesta se tira.
    let descartada: Result<(), ErrorSesion> = montaje.gestor.con_sesion(|_| {
        montaje
            .gestor
            .revocar()
            .expect("se puede cerrar mientras hay una respuesta en vuelo");
    });
    assert_eq!(
        descartada,
        Err(ErrorSesion::GeneracionCambiada),
        "la respuesta de una sesión cerrada no vale"
    );
    assert!(
        montaje.gestor.generaciones().cambio_desde(&capturada),
        "la generación cambió con el cierre"
    );

    // Y a partir de aquí, nada vuelve: ni la cookie, ni el `sesskey`, ni el estado.
    assert_eq!(montaje.gestor.sesion().err(), Some(ErrorSesion::Revocada));
    assert_eq!(
        montaje.gestor.con_sesion(|_| ()).err(),
        Some(ErrorSesion::Revocada)
    );
    assert_eq!(montaje.gestor.estado(), Estado::Revocada);
    assert_eq!(
        montaje.sesion_guardada(),
        None,
        "la cookie ya no está en el llavero"
    );
    assert_eq!(
        montaje.sesskey_guardado(),
        None,
        "el sesskey tampoco: era de esa misma sesión"
    );
    assert!(
        !montaje.ruta_metadatos().exists(),
        "lo viejo no se hereda: los metadatos también se borran"
    );
    montaje.exigir_nada_guardado();
}

// --- 7. caducidad -------------------------------------------------------------------------

#[test]
fn una_sesion_caducada_no_se_usa_y_renovarla_no_es_volver_a_entrar() {
    let montaje = Montaje::nuevo("idp-caducidad");
    montaje.recogida.fijar_expira_en(Some(INSTANTE - 60.0));

    montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("la sesión se guarda aunque nazca caducada");

    assert_eq!(montaje.gestor.estado(), Estado::Caducada);
    assert_eq!(montaje.gestor.sesion().err(), Some(ErrorSesion::Caducada));

    let generacion = montaje.gestor.generaciones().actual();
    let aperturas = montaje.navegador.aperturas();
    let error = montaje
        .gestor
        .renovar(&montaje.acceso(), &consentimiento_campus())
        .expect_err("renovar algo caducado no es una entrada nueva");

    assert_eq!(error, ErrorSesion::Caducada);
    assert_eq!(
        montaje.navegador.aperturas(),
        aperturas,
        "no se abre nada para renovar lo caducado"
    );
    assert_eq!(
        montaje.gestor.generaciones().actual(),
        generacion,
        "no hay generación nueva: no ha habido entrada"
    );
    assert_eq!(montaje.gestor.estado(), Estado::Caducada);
    assert!(
        montaje.sesion_guardada().is_some(),
        "lo guardado sigue ahí: caducada no es revocada"
    );
}

// --- 8. separación de cuenta --------------------------------------------------------------

#[test]
fn la_sesion_de_otra_cuenta_no_renueva_y_el_correo_no_se_entera() {
    // El sitio de esta prueba declara la cuenta 7777: la primera entrada es de esa cuenta.
    let montaje = Montaje::del_sitio("idp-cuenta-ajena", IdpSintetico::con_userid(OTRA_CUENTA));
    let correo_antes = fila_correo(&montaje);

    montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("la primera entrada es de la otra cuenta");
    assert_eq!(
        montaje
            .gestor
            .metadatos()
            .cuenta
            .map(|cuenta| cuenta.user_id),
        Some(OTRA_CUENTA)
    );
    let guardada = montaje.sesion_guardada().expect("hay cookie guardada");

    // Ahora la recogida devuelve la cuenta 4242, que no es la que la renovación espera.
    montaje.recogida.fijar_userid(USERID);
    let error = montaje
        .gestor
        .renovar(&montaje.acceso(), &consentimiento_campus())
        .expect_err("la sesión de otra cuenta no sustituye a la esperada");

    match error {
        ErrorSesion::AccesoFallido { detalle } => assert_eq!(detalle, MOTIVO_CUENTA_DISTINTA),
        otro => panic!("se esperaba AccesoFallido y llegó {otro:?}"),
    }
    assert_eq!(
        montaje.sesion_guardada(),
        Some(guardada),
        "no se guarda la sesión de otra cuenta"
    );
    assert_eq!(
        montaje
            .gestor
            .metadatos()
            .cuenta
            .map(|cuenta| cuenta.user_id),
        Some(OTRA_CUENTA),
        "la cuenta anotada tampoco cambia"
    );
    assert_eq!(montaje.gestor.estado(), Estado::Conectada);
    assert!(
        montaje.sesskey_guardado().is_some(),
        "el sesskey de la sesión que sigue valiendo no se toca"
    );

    // Y la fila del correo es otra conexión: no cambia porque el Campus se conecte.
    assert_eq!(
        fila_correo(&montaje),
        correo_antes,
        "el correo tiene su propio dueño y su propio estado"
    );
}

// --- 9. la política estricta sin llavero --------------------------------------------------

#[test]
fn sin_llavero_se_falla_cerrado_y_no_queda_ningun_archivo_en_claro() {
    // (a) Con ruta de archivo privado: los metadatos se pueden escribir, y el llavero dice que no.
    let montaje = Montaje::sin_llavero("idp-sin-llavero", true);
    let error = montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect_err("sin llavero y con la política estricta no se guarda nada");

    assert!(
        matches!(
            &error,
            ErrorSesion::Almacen(ErrorAlmacen::LlaveroNoDisponible(_))
        ),
        "se esperaba el error del llavero y llegó {error:?}"
    );
    assert_eq!(error.codigo(), "keyring_unavailable");
    assert_eq!(error.accion(), "check_os_keyring");
    assert_eq!(montaje.gestor.estado(), Estado::SinSesion);
    montaje.exigir_nada_guardado();
    assert!(
        !montaje.casa.join("credenciales-estado.json").exists(),
        "ni marcas de cuándo se guardó algo que no se guardó"
    );
    assert!(
        !montaje.ruta_metadatos().exists(),
        "ni metadatos huérfanos de una sesión que no llegó a existir"
    );

    // (b) Sin ruta de archivo: no se puede ni anotar de quién es la sesión, así que tampoco entra.
    let montaje = Montaje::sin_llavero("idp-sin-llavero-sin-ruta", false);
    let error = montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect_err("sin poder anotar los metadatos no hay sesión");
    assert_eq!(error, ErrorSesion::MetadatosNoEscribibles);
    assert_eq!(error.codigo(), "state_unwritable");
    assert_eq!(montaje.gestor.estado(), Estado::SinSesion);
    montaje.exigir_nada_guardado();
    assert!(
        !montaje.ruta_metadatos().exists(),
        "no queda ni el archivo de metadatos a medias"
    );
}

// --- 10. hermetismo -----------------------------------------------------------------------

#[test]
fn el_arnes_no_deja_hilos_ni_puertos_vivos_al_terminar() {
    let montaje = Montaje::nuevo("idp-hermetismo");
    let direccion = montaje.idp.direccion();
    assert!(
        direccion.ip().is_loopback(),
        "solo bucle local: {direccion}"
    );
    assert_ne!(direccion.port(), 0, "el sistema eligió un puerto efímero");
    assert!(
        montaje.idp.esta_en_bucle_local(),
        "el sitio de mentira nunca escucha fuera de 127.0.0.1"
    );

    montaje
        .gestor
        .autorizar(&montaje.acceso(), &consentimiento_campus())
        .expect("el camino completo funciona en este montaje");
    assert!(
        montaje.idp.peticiones() >= 3,
        "se habló con el sitio: {} peticiones",
        montaje.idp.peticiones()
    );
    let apertura = montaje
        .navegador
        .ultima_apertura()
        .expect("hubo una apertura");
    assert!(
        apertura.url.starts_with("http://127.0.0.1:"),
        "la única dirección usada es el bucle local: {}",
        apertura.url
    );

    // El `Drop` cierra el listener y une el hilo: el puerto deja de contestar de inmediato.
    drop(montaje.idp);
    let intento = TcpStream::connect_timeout(&direccion, Duration::from_millis(200));
    assert!(
        intento.is_err(),
        "el sitio de mentira sigue escuchando después de cerrarse"
    );
    assert!(
        cookie_del_perfil(&montaje.perfil).is_some(),
        "lo único que queda es el perfil temporal de la prueba, ya cerrado el sitio"
    );
    assert_eq!(
        sesskey_del_perfil(&montaje.perfil).as_deref(),
        Some(SESSKEY),
        "y el sesskey ficticio, que no es de nadie"
    );
}
