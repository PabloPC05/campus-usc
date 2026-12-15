//! Las reglas del envío de prueba, una por prueba: lo que se acepta, lo que se rechaza y lo que no
//! se puede repetir. Ninguna prueba habla con nadie: el único ejecutor que se usa aquí apunta una
//! huella en memoria o dice que no, y la conexión de Graph de las pruebas cuenta pedidos sin mandarlos.

use std::sync::{Arc, Mutex};

use campus_mail::http::{ConexionHttp, HttpError, PedidoHttp, RespuestaHttp, TokenAcceso};
use campus_mail::motor::{ACCION_ENVIAR, ACCION_GUARDAR_BORRADOR, AprobacionHumana};
use campus_transporte::envio::{
    AgendaPropia, AprobacionDeEnvio, DireccionPropia, EjecutorBloqueado, EjecutorEnvio,
    EjecutorSintetico, ErrorEnvio, EstadoEnvio, MensajeDePrueba, ModoEnvio, PlanEnvio,
    VistoDeDespacho, despachar, planificar,
};
use campus_transporte::graph_tls::{EjecutorEnvioGraph, RastreoCabeceras, pedido_de_envio};
use serde_json::json;

/// Las direcciones de .test del piloto: dos verificadas y una que nadie verificó.
fn agenda() -> AgendaPropia {
    AgendaPropia::nueva([
        DireccionPropia::nueva("alumno@usc.test", true, "alta manual").expect("dirección válida"),
        DireccionPropia::nueva("segunda@usc.test", true, "alta manual").expect("dirección válida"),
        DireccionPropia::nueva("sin-verificar@usc.test", false, "pendiente")
            .expect("dirección válida"),
    ])
}

fn mensaje() -> MensajeDePrueba {
    MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "alumno@usc.test",
        "[TEST] prueba de envío",
        // Numerado a propósito: el registro de despachos es del proceso, así que dos pruebas con el
        // mismo contenido compartirían huella y la segunda se rechazaría con `Repetido`.
        format!(
            "esto es un cuerpo de prueba {:?}",
            std::thread::current().id()
        ),
    )
}

fn plan() -> PlanEnvio {
    planificar(&agenda(), ModoEnvio::Prueba, mensaje()).expect("el mensaje de prueba es válido")
}

/// Un ejecutor que falla, para comprobar que un fallo se propaga y no se reintenta.
struct EjecutorQueFalla;

impl EjecutorEnvio for EjecutorQueFalla {
    fn enviar(
        &self,
        _plan: &PlanEnvio,
        _visto: &VistoDeDespacho,
    ) -> Result<EstadoEnvio, ErrorEnvio> {
        Err(ErrorEnvio::Bloqueado {
            motivo: "no hay cliente SMTP en el árbol de dependencias".to_owned(),
        })
    }
}

/// Una conexión de Graph que no habla con nadie: apunta el pedido y contesta `202`.
///
/// Es la forma de mirar lo que el ejecutor manda sin red y sin servidor, y de contar cuántos pedidos
/// llegaron: un segundo despacho del mismo plan tiene que dejar la cuenta en uno. Comparte el
/// apunte con quien la construyó porque el ejecutor se la queda.
#[derive(Clone)]
struct ConexionContada {
    pedidos: Arc<Mutex<Vec<PedidoHttp>>>,
}

impl ConexionContada {
    fn nueva() -> Self {
        Self {
            pedidos: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn pedidos(&self) -> Vec<PedidoHttp> {
        let pedidos = self
            .pedidos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pedidos.clone()
    }
}

impl ConexionHttp for ConexionContada {
    fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError> {
        let mut pedidos = self
            .pedidos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pedidos.push(pedido.clone());
        Ok(RespuestaHttp::nueva(202, ""))
    }
}

/// Una aprobación nueva y fresca de ese plan: la que se puede emitir las veces que haga falta.
fn aprobado(plan: &PlanEnvio) -> AprobacionDeEnvio {
    AprobacionDeEnvio::emitir(plan, AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("la aprobación es de esta acción")
}

#[test]
fn plan_valido_con_direccion_propia_verificada() {
    let plan = planificar(&agenda(), ModoEnvio::Prueba, mensaje()).expect("debería planificarse");
    assert_eq!(plan.mensaje().de(), "alumno@usc.test");
    assert_eq!(plan.mensaje().para(), "alumno@usc.test");
    assert_eq!(plan.mensaje().asunto(), "[TEST] prueba de envío");
    assert_eq!(plan.mensaje().cuerpo(), mensaje().cuerpo());
    // Cuarenta hexadecimales en minúscula: es SHA-1, el mismo que usa el motor para los hilos.
    assert_eq!(plan.huella().len(), 40);
    assert!(
        plan.huella()
            .chars()
            .all(|caracter| caracter.is_ascii_hexdigit() && !caracter.is_ascii_uppercase())
    );
}

#[test]
fn el_plan_dice_lo_que_no_es() {
    let plan = plan();
    let dato = plan.como_json();
    assert_eq!(dato["huella"], plan.huella());
    assert_eq!(dato["real"], false);
    assert_eq!(dato["modo"], "prueba");
    assert_eq!(dato["para"], "alumno@usc.test");
    // Ni copia ni adjuntos: no es que estén vacíos, es que no existen campos donde ponerlos.
    assert!(dato.get("cc").is_none(), "el plan no tiene CC: {dato}");
    assert!(dato.get("bcc").is_none(), "el plan no tiene BCC: {dato}");
    assert!(
        dato.get("adjuntos").is_none(),
        "el plan no tiene adjuntos: {dato}"
    );
}

#[test]
fn se_rechaza_un_destinatario_ajeno() {
    let mensaje = MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "tercero@example.test",
        "[TEST] prueba de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, mensaje).expect_err("un tercero no es tuyo"),
        ErrorEnvio::DestinatarioNoPropio
    );
}

#[test]
fn se_rechaza_un_destinatario_sin_verificar() {
    let mensaje = MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "sin-verificar@usc.test",
        "[TEST] prueba de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, mensaje).expect_err("sin verificar no vale"),
        ErrorEnvio::DestinatarioSinVerificar
    );
}

#[test]
fn se_rechaza_un_remitente_ajeno() {
    let mensaje = MensajeDePrueba::nuevo(
        "otro@example.test",
        "alumno@usc.test",
        "[TEST] prueba de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, mensaje)
            .expect_err("el remitente tiene que ser tuyo"),
        ErrorEnvio::RemitenteNoPropio
    );
}

#[test]
fn se_rechaza_un_remitente_sin_verificar() {
    // El enum cerrado no tiene una variante para «remitente sin verificar», así que comparte la del
    // destinatario; lo que importa es que no se planifica, y el texto del error lo dice.
    let mensaje = MensajeDePrueba::nuevo(
        "sin-verificar@usc.test",
        "alumno@usc.test",
        "[TEST] prueba de envío",
        "cuerpo",
    );
    let fallo =
        planificar(&agenda(), ModoEnvio::Prueba, mensaje).expect_err("sin verificar no vale");
    assert_eq!(fallo, ErrorEnvio::DestinatarioSinVerificar);
    assert!(fallo.to_string().contains("no está verificada"), "{fallo}");
}

#[test]
fn un_campo_con_lista_no_se_parte() {
    // Con coma, que es lo que usaría quien intente dos destinatarios en un campo.
    let dos = MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "alumno@usc.test, segunda@usc.test",
        "[TEST] prueba de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, dos).expect_err("una lista se rechaza entera"),
        ErrorEnvio::VariosDestinatarios
    );
    // Con espacio, que es lo mismo disfrazado.
    let con_espacio = MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "alumno@usc.test segunda@usc.test",
        "[TEST] prueba de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, con_espacio).expect_err("una lista se rechaza"),
        ErrorEnvio::VariosDestinatarios
    );
    // Y no se ha partido nada: la agenda sigue teniendo tres direcciones y la lista no ha entrado.
    assert_eq!(agenda().cuantas(), 3);
}

#[test]
fn el_intento_de_copia_por_cabecera_se_rechaza() {
    // La copia no tiene campo, así que la única vía que queda es escribir la cabecera a mano dentro
    // de una dirección. Ahí sí se puede detectar, y se detecta.
    let inyectada = MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "alumno@usc.test\r\nCc: tercero@example.test",
        "[TEST] prueba de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, inyectada).expect_err("no hay copia"),
        ErrorEnvio::CopiaProhibida
    );
    // Y tampoco se da de alta como dirección propia.
    assert_eq!(
        DireccionPropia::nueva("alumno@usc.test\nBcc: otro@usc.test", true, "alta manual")
            .expect_err("no hay copia"),
        ErrorEnvio::CopiaProhibida
    );
}

#[test]
fn se_rechaza_un_asunto_sin_la_marca() {
    let mensaje = MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "alumno@usc.test",
        "prueba de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, mensaje).expect_err("falta [TEST]"),
        ErrorEnvio::FaltaMarcaDePrueba
    );
    // La marca tiene que ir al principio, no en medio.
    let en_medio = MensajeDePrueba::nuevo(
        "alumno@usc.test",
        "alumno@usc.test",
        "prueba [TEST] de envío",
        "cuerpo",
    );
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, en_medio).expect_err("la marca va al principio"),
        ErrorEnvio::FaltaMarcaDePrueba
    );
}

#[test]
fn se_rechaza_un_cuerpo_vacio() {
    for cuerpo in ["", "   ", "\n\t "] {
        let mensaje = MensajeDePrueba::nuevo(
            "alumno@usc.test",
            "alumno@usc.test",
            "[TEST] prueba de envío",
            cuerpo,
        );
        assert_eq!(
            planificar(&agenda(), ModoEnvio::Prueba, mensaje)
                .expect_err("sin cuerpo no hay prueba"),
            ErrorEnvio::FaltaMarcaDePrueba,
            "cuerpo vacío: {cuerpo:?}"
        );
    }
}

#[test]
fn el_tope_se_mide_en_el_byte_exacto() {
    const TOPE: usize = 65_536;
    let direccion = "alumno@usc.test";
    let asunto = "[TEST] tope";
    let fijos = direccion.len() * 2 + asunto.len();

    // Un byte por debajo del tope: cabe. Es la mitad que hace que la prueba signifique algo.
    let justo = MensajeDePrueba::nuevo(direccion, direccion, asunto, "a".repeat(TOPE - fijos));
    planificar(&agenda(), ModoEnvio::Prueba, justo).expect("justo en el tope, cabe");

    // Un byte por encima: no cabe, y se dice cuál es el tope.
    let pasado = MensajeDePrueba::nuevo(direccion, direccion, asunto, "a".repeat(TOPE - fijos + 1));
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, pasado).expect_err("un byte de más no cabe"),
        ErrorEnvio::DemasiadoGrande { limite: TOPE }
    );
}

#[test]
fn produccion_no_se_planifica() {
    let fallo = planificar(&agenda(), ModoEnvio::Produccion, mensaje())
        .expect_err("producción no está autorizada");
    assert_eq!(fallo, ErrorEnvio::ProduccionNoAutorizada);
    // El motivo va escrito en el texto: falta consentimiento y falta aplicación registrada.
    let texto = fallo.to_string();
    assert!(texto.contains("consentimiento"), "{texto}");
    assert!(texto.contains("aplicación registrada"), "{texto}");
    assert_eq!(fallo.como_texto(), "produccion_no_autorizada");
    // Y no es que el modo no exista: existe y se nombra; lo que no hay es permiso.
    assert_eq!(ModoEnvio::Produccion.como_texto(), "produccion");
}

#[test]
fn la_huella_cambia_al_cambiar_una_letra() {
    let uno = planificar(
        &agenda(),
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo(
            "alumno@usc.test",
            "alumno@usc.test",
            "[TEST] prueba",
            "cuerpo de prueba",
        ),
    )
    .expect("válido");
    let otro = planificar(
        &agenda(),
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo(
            "alumno@usc.test",
            "alumno@usc.test",
            "[TEST] prueba",
            "cuerpo de pruebo",
        ),
    )
    .expect("válido");
    assert_ne!(uno.huella(), otro.huella());
    // El mismo contenido, otra vez, da la misma huella: es determinista.
    let repetido = planificar(&agenda(), ModoEnvio::Prueba, uno.mensaje().clone()).expect("válido");
    assert_eq!(uno.huella(), repetido.huella());
}

#[test]
fn la_huella_no_confunde_campos_por_concatenacion() {
    // Los mismos bytes repartidos entre asunto y cuerpo: si la huella fuese la de la concatenación,
    // estas dos serían la misma aprobación para dos mensajes distintos.
    let uno = planificar(
        &agenda(),
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo("alumno@usc.test", "alumno@usc.test", "[TEST] ab", "c"),
    )
    .expect("válido");
    let otro = planificar(
        &agenda(),
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo("alumno@usc.test", "alumno@usc.test", "[TEST] a", "bc"),
    )
    .expect("válido");
    assert_ne!(uno.huella(), otro.huella());
}

#[test]
fn admitida_exige_estar_y_estar_verificada() {
    let agenda = agenda();
    assert_eq!(
        agenda
            .admitida("alumno@usc.test")
            .expect("propia y verificada")
            .origen(),
        "alta manual"
    );
    // El dominio no distingue mayúsculas de minúsculas.
    assert!(agenda.admitida("ALUMNO@USC.TEST").is_ok());
    assert_eq!(
        agenda
            .admitida("tercero@example.test")
            .expect_err("no está"),
        ErrorEnvio::DestinatarioNoPropio
    );
    assert_eq!(
        agenda
            .admitida("sin-verificar@usc.test")
            .expect_err("no está verificada"),
        ErrorEnvio::DestinatarioSinVerificar
    );
}

#[test]
fn la_agenda_vacia_no_admite_nada() {
    let vacia = AgendaPropia::vacia();
    assert_eq!(vacia.cuantas(), 0);
    assert_eq!(
        vacia.admitida("alumno@usc.test").expect_err("vacía"),
        ErrorEnvio::DestinatarioNoPropio
    );
    assert_eq!(
        planificar(&vacia, ModoEnvio::Prueba, mensaje()).expect_err("vacía"),
        ErrorEnvio::DestinatarioNoPropio
    );
}

#[test]
fn una_direccion_propia_mal_escrita_no_se_da_de_alta() {
    for rota in [
        "",
        "alumno",
        "alumno@",
        "@usc.test",
        "alumno@usc",
        "alumno@@usc.test",
    ] {
        assert_eq!(
            DireccionPropia::nueva(rota, true, "alta manual").expect_err("no es una dirección"),
            ErrorEnvio::DestinatarioNoPropio,
            "cadena: {rota:?}"
        );
    }
    // Espacios alrededor: se rechaza en vez de recortar, porque recortar es adivinar.
    assert_eq!(
        DireccionPropia::nueva(" alumno@usc.test", true, "alta manual").expect_err("no se recorta"),
        ErrorEnvio::VariosDestinatarios
    );
}

#[test]
fn aprobacion_de_otra_accion_se_rechaza() {
    let humana = AprobacionHumana::emitir(ACCION_GUARDAR_BORRADOR);
    assert_eq!(
        AprobacionDeEnvio::emitir(&plan(), humana).expect_err("un borrador no envía"),
        ErrorEnvio::AprobacionDeOtraAccion
    );
}

#[test]
fn aprobacion_de_otro_plan_se_rechaza() {
    let aprobado = planificar(
        &agenda(),
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo(
            "alumno@usc.test",
            "alumno@usc.test",
            "[TEST] otro contenido",
            "cuerpo aprobado",
        ),
    )
    .expect("válido");
    let aprobacion = AprobacionDeEnvio::emitir(&aprobado, AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("misma acción");
    let sintetico = EjecutorSintetico::nuevo();
    // Mismo remitente, mismo destinatario, otro cuerpo: la aprobación no sirve.
    let enviar = planificar(
        &agenda(),
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo(
            "alumno@usc.test",
            "alumno@usc.test",
            "[TEST] otro contenido",
            "cuerpo distinto",
        ),
    )
    .expect("válido");
    assert_ne!(aprobacion.huella(), enviar.huella());
    assert_eq!(
        despachar(enviar, aprobacion, &sintetico).expect_err("otra huella no vale"),
        ErrorEnvio::AprobacionNoCoincide
    );
    assert!(sintetico.enviados().is_empty(), "no llegó nada al ejecutor");
}

#[test]
fn una_aprobacion_gastada_no_despacha() {
    // La aprobación humana se gasta al despachar. Aquí se gasta antes para poder escribir el caso:
    // un permiso ya usado no autoriza un envío, y el ejecutor no se entera.
    let humana = AprobacionHumana::emitir(ACCION_ENVIAR);
    humana.consumir(ACCION_ENVIAR).expect("se gasta una vez");
    let aprobacion = AprobacionDeEnvio::emitir(&plan(), humana).expect("la acción sí coincide");
    let sintetico = EjecutorSintetico::nuevo();
    assert_eq!(
        despachar(plan(), aprobacion, &sintetico).expect_err("permiso gastado"),
        ErrorEnvio::AprobacionNoCoincide
    );
    assert!(sintetico.enviados().is_empty(), "no llegó nada al ejecutor");
}

#[test]
fn el_mismo_plan_con_dos_aprobaciones_nuevas_se_rechaza() {
    // Lo que impide el segundo envío no es el tipo del permiso: `AprobacionHumana::emitir` y
    // `AprobacionDeEnvio::emitir` son públicos, así que dos aprobaciones nuevas y frescas del mismo
    // plan se pueden escribir. Lo corta el ejecutor, que apunta las huellas que ya despachó. Esa
    // memoria es del proceso y no sobrevive a un reinicio: lo que esta prueba fija es el proceso.
    let sintetico = EjecutorSintetico::nuevo();
    let primera = aprobado(&plan());
    let resultado = despachar(plan(), primera, &sintetico).expect("el primer despacho se completa");
    let huella = resultado.huella().to_owned();
    assert_eq!(sintetico.enviados(), vec![huella.clone()]);

    let segunda = aprobado(&plan());
    let fallo =
        despachar(plan(), segunda, &sintetico).expect_err("el mismo plan no se despacha dos veces");
    assert_eq!(fallo, ErrorEnvio::Repetido);
    assert_eq!(fallo.como_texto(), "repetido");
    assert!(fallo.to_string().contains("ya se despachó"), "{fallo}");
    // Una sola huella apuntada: el segundo despacho no llegó a contar como envío.
    assert_eq!(sintetico.enviados(), vec![huella]);
    // Y volver a planificar el mismo mensaje da la misma huella, que es por lo que el ejecutor la
    // reconoce como repetida.
    assert_eq!(plan().huella(), resultado.huella());
}

#[test]
fn el_unico_camino_al_ejecutor_es_despachar() {
    // La mitad importante de esto es de compilación, no de ejecución: `EjecutorEnvio::enviar` pide un
    // `VistoDeDespacho`, que tiene el constructor privado del crate. Ninguna de estas dos líneas
    // compila desde fuera, y por eso la aprobación no se puede saltar llamando al ejecutor:
    //
    //     sintetico.enviar(&plan());                    // falta el testigo
    //     let visto = VistoDeDespacho { _testigo: () }; // campo privado
    //
    // Lo que sí se puede afirmar ejecutando es la otra mitad: el camino que existe llega al ejecutor.
    let sintetico = EjecutorSintetico::nuevo();
    let resultado = despachar(plan(), aprobado(&plan()), &sintetico).expect("el camino existe");
    assert_eq!(resultado.estado(), &EstadoEnvio::Simulado);
    assert_eq!(sintetico.enviados(), vec![resultado.huella().to_owned()]);
}

#[test]
fn el_pedido_de_envio_lleva_el_remitente_del_plan() {
    // Sin `from`, Graph manda desde el buzón del token y el remitente aprobado —el que la huella
    // cubre— se queda en casa. El JSON tiene que decir de qué dirección sale.
    let plan = plan();
    let pedido = pedido_de_envio(&plan, &TokenAcceso::nuevo("token-de-prueba"))
        .expect("el pedido se compone");
    let cuerpo = pedido.cuerpo.clone().expect("lleva cuerpo");
    let dato: serde_json::Value = serde_json::from_str(&cuerpo).expect("es JSON");
    assert_eq!(
        dato["message"]["from"]["emailAddress"]["address"],
        json!(plan.mensaje().de()),
        "el remitente del plan viaja en el pedido: {cuerpo}"
    );
    // Y es el del plan, no otro: el destinatario va aparte y no se confunden.
    assert_eq!(
        dato["message"]["toRecipients"][0]["emailAddress"]["address"],
        json!(plan.mensaje().para())
    );
}

#[test]
fn un_remitente_que_no_es_el_buzon_del_token_no_sale() {
    // La ruta es `/me/sendMail`: el servidor solo deja enviar desde el buzón del token y contesta
    // `403` a un `from` distinto. El ejecutor lo dice antes de gastar el pedido, así que un plan que
    // sale de otra dirección propia —verificada, pero no la de esta cuenta— no pasa de aquí.
    let conexion = ConexionContada::nueva();
    let ejecutor = EjecutorEnvioGraph::nuevo(
        conexion.clone(),
        TokenAcceso::nuevo("token-de-prueba"),
        "alumno@usc.test",
    );
    let desde_segunda = planificar(
        &agenda(),
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo(
            "segunda@usc.test",
            "alumno@usc.test",
            "[TEST] desde otra dirección",
            "cuerpo",
        ),
    )
    .expect("segunda@usc.test está verificada, así que se planifica");
    let aprobacion = aprobado(&desde_segunda);
    let fallo = despachar(desde_segunda, aprobacion, &ejecutor)
        .expect_err("el remitente no es el buzón del token");
    assert_eq!(fallo, ErrorEnvio::RemitenteDeOtroBuzon);
    assert_eq!(fallo.como_texto(), "remitente_de_otro_buzon");
    assert!(fallo.to_string().contains("buzón"), "{fallo}");
    // Y no se ha mandado nada: la puerta está antes del pedido, no después de la respuesta.
    assert!(
        conexion.pedidos().is_empty(),
        "no se ha gastado ni un pedido: {:?}",
        conexion.pedidos()
    );
}

#[test]
fn el_ejecutor_de_graph_no_manda_dos_veces_el_mismo_plan() {
    let conexion = ConexionContada::nueva();
    let ejecutor = EjecutorEnvioGraph::nuevo(
        conexion.clone(),
        TokenAcceso::nuevo("token-de-prueba"),
        "alumno@usc.test",
    );
    let resultado = despachar(plan(), aprobado(&plan()), &ejecutor).expect("el primer envío sale");
    assert_eq!(resultado.estado(), &EstadoEnvio::Enviado);

    let fallo = despachar(plan(), aprobado(&plan()), &ejecutor)
        .expect_err("el mismo plan no se manda dos veces");
    assert_eq!(fallo, ErrorEnvio::Repetido);
    // Un pedido, no dos: el segundo despacho no llegó al cable.
    assert_eq!(
        conexion.pedidos().len(),
        1,
        "se ha mandado un pedido y solo uno"
    );
}

#[test]
fn el_modo_vive_en_el_plan_y_no_en_su_json() {
    // Antes el camino de envío comparaba con `plan.como_json()["modo"]`, que el propio plan fabricaba
    // con una constante: no podía fallar. El modo es ahora un campo del plan.
    //
    // Lo que esta prueba **no** puede demostrar es que el rechazo de producción salte desde aquí,
    // porque `planificar` no deja construir un plan de producción: la propiedad la garantiza el
    // planificador, y el control del ejecutor es el cinturón para el día que exista otro camino.
    let plan = plan();
    assert_eq!(plan.modo(), ModoEnvio::Prueba);
    assert_eq!(plan.como_json()["modo"], json!("prueba"));
    assert!(pedido_de_envio(&plan, &TokenAcceso::nuevo("token-de-prueba")).is_ok());
}

#[test]
fn la_busqueda_del_terminador_no_vuelve_a_empezar() {
    // Una respuesta sin terminador, entregada trozo a trozo como la entrega el canal. Si cada vuelta
    // empezara en el byte cero, se explorarían los prefijos enteros: la mitad de n por cada uno de
    // los n/trozo pasos, o sea el coste cuadrático que se ha quitado. No se mide el reloj: se cuenta
    // lo explorado.
    let trozo = campus_transporte::tls::TROZO_MAXIMO;
    let total = 4 * 1024 * 1024;
    let datos = vec![b'x'; total];
    let mut rastreo = RastreoCabeceras::nuevo();
    let mut leidos = 0;
    while leidos < total {
        let fin = (leidos + trozo).min(total);
        let vista = datos.get(..fin).expect("el búfer es todo lo leído");
        assert!(
            rastreo.buscar(vista).is_none(),
            "en {fin} bytes no hay terminador"
        );
        leidos = fin;
    }
    let vueltas = total.div_ceil(trozo);
    // Cada vuelta vuelve a mirar tres bytes como mucho —el solape donde cabe un terminador partido—,
    // así que lo explorado es lo leído más tres por vuelta, no la suma de lo leído en cada vuelta.
    let margen = 3 * vueltas;
    assert!(
        rastreo.explorado() <= leidos + margen,
        "se han explorado {} bytes para {} leídos: eso es volver a empezar",
        rastreo.explorado(),
        leidos
    );
}

#[test]
fn un_terminador_partido_entre_dos_trozos_se_encuentra() {
    // El solape no puede pasarse de corto: un terminador que empieza en el último byte del trozo
    // anterior tiene que verse en cuanto llega el resto.
    let mut rastreo = RastreoCabeceras::nuevo();
    assert_eq!(rastreo.buscar(b"HTTP/1.1 202\r\nA: b\r\n\r"), None);
    assert_eq!(
        rastreo.buscar(b"HTTP/1.1 202\r\nA: b\r\n\r\ncuerpo"),
        Some(18),
        "el terminador está donde está, partido o no"
    );
}

#[test]
fn el_sintetico_apunta_y_devuelve_simulado() {
    let sintetico = EjecutorSintetico::nuevo();
    let plan = plan();
    let huella = plan.huella().to_owned();
    let aprobacion = AprobacionDeEnvio::emitir(&plan, AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("misma acción");
    let resultado = despachar(plan, aprobacion, &sintetico).expect("despacho correcto");
    assert_eq!(resultado.estado(), &EstadoEnvio::Simulado);
    assert_eq!(resultado.estado().como_texto(), "simulado");
    assert_eq!(resultado.huella(), huella);
    assert_eq!(resultado.destinatario(), "alumno@usc.test");
    assert_eq!(sintetico.enviados(), vec![huella.clone()]);
    // Simulado quiere decir que no salió nada, y el JSON no puede decir otra cosa.
    let dato = resultado.como_json();
    assert_eq!(dato["estado"], "simulado");
    assert_eq!(dato["real"], false);
    assert_eq!(dato["huella"], huella);
    assert!(
        dato.get("motivo").is_none(),
        "sin bloqueo no hay motivo: {dato}"
    );
}

#[test]
fn el_bloqueado_devuelve_bloqueado_con_su_motivo() {
    // Es el ejecutor de hoy: no hay consentimiento del tenant ni aplicación registrada.
    let bloqueado = EjecutorBloqueado::nuevo("falta el consentimiento del tenant");
    let plan = plan();
    let huella = plan.huella().to_owned();
    let aprobacion = AprobacionDeEnvio::emitir(&plan, AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("misma acción");
    let resultado = despachar(plan, aprobacion, &bloqueado).expect("el despacho no falla: bloquea");
    match resultado.estado() {
        EstadoEnvio::Bloqueado { motivo } => {
            assert_eq!(motivo, "falta el consentimiento del tenant");
        }
        otro => panic!("se esperaba bloqueado, no {otro:?}"),
    }
    assert_eq!(resultado.estado().como_texto(), "bloqueado");
    assert_eq!(resultado.huella(), huella);
    let dato = resultado.como_json();
    assert_eq!(dato["estado"], "bloqueado");
    assert_eq!(dato["real"], false);
    assert_eq!(dato["motivo"], "falta el consentimiento del tenant");
}

#[test]
fn un_ejecutor_que_falla_propaga_el_error() {
    let plan = plan();
    let aprobacion = AprobacionDeEnvio::emitir(&plan, AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("misma acción");
    let fallo = despachar(plan, aprobacion, &EjecutorQueFalla).expect_err("el ejecutor falla");
    assert_eq!(fallo.como_texto(), "bloqueado");
    assert!(fallo.to_string().contains("no hay cliente SMTP"), "{fallo}");
}

#[test]
fn los_textos_de_estado_y_de_error_son_estables() {
    assert_eq!(EstadoEnvio::Simulado.como_texto(), "simulado");
    assert_eq!(
        EstadoEnvio::Bloqueado {
            motivo: "sin permiso".to_owned()
        }
        .como_texto(),
        "bloqueado"
    );
    assert_eq!(EstadoEnvio::Enviado.como_texto(), "enviado");
    assert_eq!(ModoEnvio::Prueba.como_texto(), "prueba");

    let todos = [
        (ErrorEnvio::DestinatarioNoPropio, "destinatario_no_propio"),
        (
            ErrorEnvio::DestinatarioSinVerificar,
            "destinatario_sin_verificar",
        ),
        (ErrorEnvio::RemitenteNoPropio, "remitente_no_propio"),
        (ErrorEnvio::VariosDestinatarios, "varios_destinatarios"),
        (ErrorEnvio::CopiaProhibida, "copia_prohibida"),
        (ErrorEnvio::FaltaMarcaDePrueba, "falta_marca_de_prueba"),
        (
            ErrorEnvio::DemasiadoGrande { limite: 65_536 },
            "demasiado_grande",
        ),
        (ErrorEnvio::AprobacionNoCoincide, "aprobacion_no_coincide"),
        (
            ErrorEnvio::AprobacionDeOtraAccion,
            "aprobacion_de_otra_accion",
        ),
        (ErrorEnvio::Repetido, "repetido"),
        (ErrorEnvio::RemitenteDeOtroBuzon, "remitente_de_otro_buzon"),
        (
            ErrorEnvio::ProduccionNoAutorizada,
            "produccion_no_autorizada",
        ),
        (
            ErrorEnvio::Bloqueado {
                motivo: "sin permiso".to_owned(),
            },
            "bloqueado",
        ),
    ];
    for (fallo, codigo) in todos {
        assert_eq!(fallo.como_texto(), codigo);
        // Todo rechazo se puede enseñar, y ninguno dice «unwrap» ni se queda vacío.
        assert!(!fallo.to_string().trim().is_empty(), "{codigo}");
    }
}

#[test]
fn dos_ejecutores_no_mandan_el_mismo_plan_dos_veces() {
    // El registro de despachos es del proceso, no del ejecutor: construir otro ejecutor no devuelve
    // la memoria. Es el caso que la revisión encontró abierto cuando la memoria era por instancia.
    let plan = plan();
    let primero = EjecutorSintetico::nuevo();
    let segundo = EjecutorSintetico::nuevo();
    let salida = despachar(plan.clone(), aprobado(&plan), &primero).expect("el primero sale");
    assert_eq!(salida.estado(), &EstadoEnvio::Simulado);
    let fallo = despachar(plan.clone(), aprobado(&plan), &segundo)
        .expect_err("un segundo ejecutor no puede mandar el mismo plan");
    assert_eq!(fallo, ErrorEnvio::Repetido);
    assert!(
        segundo.enviados().is_empty(),
        "el segundo ejecutor no llegó a apuntar nada"
    );
}
