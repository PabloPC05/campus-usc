//! Las reglas del envío de prueba, una por prueba: lo que se acepta, lo que se rechaza y lo que no
//! se puede repetir. Ninguna prueba habla con nadie: el único ejecutor que se usa aquí apunta una
//! huella en memoria o dice que no.

use campus_mail::motor::{ACCION_ENVIAR, ACCION_GUARDAR_BORRADOR, AprobacionHumana};
use campus_transporte::envio::{
    AgendaPropia, AprobacionDeEnvio, DireccionPropia, EjecutorBloqueado, EjecutorEnvio,
    EjecutorSintetico, ErrorEnvio, EstadoEnvio, MensajeDePrueba, ModoEnvio, PlanEnvio, despachar,
    planificar,
};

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
        "esto es un cuerpo de prueba",
    )
}

fn plan() -> PlanEnvio {
    planificar(&agenda(), ModoEnvio::Prueba, mensaje()).expect("el mensaje de prueba es válido")
}

/// Un ejecutor que falla, para comprobar que un fallo se propaga y no se reintenta.
struct EjecutorQueFalla;

impl EjecutorEnvio for EjecutorQueFalla {
    fn enviar(&self, _plan: &PlanEnvio) -> Result<EstadoEnvio, ErrorEnvio> {
        Err(ErrorEnvio::Bloqueado {
            motivo: "no hay cliente SMTP en el árbol de dependencias".to_owned(),
        })
    }
}

#[test]
fn plan_valido_con_direccion_propia_verificada() {
    let plan = planificar(&agenda(), ModoEnvio::Prueba, mensaje()).expect("debería planificarse");
    assert_eq!(plan.mensaje().de(), "alumno@usc.test");
    assert_eq!(plan.mensaje().para(), "alumno@usc.test");
    assert_eq!(plan.mensaje().asunto(), "[TEST] prueba de envío");
    assert_eq!(plan.mensaje().cuerpo(), "esto es un cuerpo de prueba");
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
fn el_mismo_plan_se_despacha_una_sola_vez() {
    // El segundo despacho no se puede ni escribir: `despachar` se lleva la aprobación por valor y
    // `AprobacionDeEnvio` no es `Clone`. Lo que esta prueba fija es lo demás: que un envío llega una
    // vez, y que volver a planificar el mismo mensaje da la misma huella (o sea, que si se pudiera
    // escribir, coincidiría).
    let sintetico = EjecutorSintetico::nuevo();
    let aprobacion = AprobacionDeEnvio::emitir(&plan(), AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("misma acción");
    let resultado = despachar(plan(), aprobacion, &sintetico).expect("despacho correcto");
    assert_eq!(sintetico.enviados(), vec![resultado.huella().to_owned()]);
    assert_eq!(
        planificar(&agenda(), ModoEnvio::Prueba, mensaje())
            .expect("válido")
            .huella(),
        resultado.huella()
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
